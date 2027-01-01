use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedValue;

const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub player: String,
    pub title: String,
    pub artist: String,
    pub status: PlaybackStatus,
    pub position_us: Option<i64>,
    pub length_us: Option<i64>,
    pub track_id: Option<zbus::zvariant::OwnedObjectPath>,
    pub can_seek: bool,
}

#[derive(Clone)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
    SetPosition {
        player: String,
        track_id: zbus::zvariant::OwnedObjectPath,
        position_us: i64,
    },
}

pub fn play_pause(sender: &Sender<Command>) {
    let _ = sender.send(Command::PlayPause);
}
pub fn next(sender: &Sender<Command>) {
    let _ = sender.send(Command::Next);
}
pub fn previous(sender: &Sender<Command>) {
    let _ = sender.send(Command::Previous);
}

pub fn spawn() -> (Receiver<Option<Snapshot>>, Sender<Command>) {
    let (snapshot_tx, snapshot_rx) = mpsc::channel();
    let (command_tx, command_rx) = mpsc::channel();
    thread::spawn(move || {
        let mut connection = None;
        loop {
            if connection.is_none() {
                connection = Connection::session().ok();
            }
            let current = match connection.as_ref().map(poll) {
                Some(Ok(snapshot)) => snapshot,
                Some(Err(_)) => {
                    connection = None;
                    None
                }
                None => None,
            };
            if snapshot_tx.send(current.clone()).is_err() {
                break;
            }
            match command_rx.recv_timeout(Duration::from_secs(1)) {
                Ok(command) => {
                    if let (Some(bus), Some(snapshot)) = (&connection, &current) {
                        let _ = control(bus, &snapshot.player, command);
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    });
    (snapshot_rx, command_tx)
}

fn poll(bus: &Connection) -> zbus::Result<Option<Snapshot>> {
    let dbus = Proxy::new(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )?;
    let mut names: Vec<String> = dbus.call("ListNames", &())?;
    names.retain(|name| name.starts_with("org.mpris.MediaPlayer2."));
    names.sort();
    let mut fallback = None;
    for name in names {
        let Ok(proxy) = Proxy::new(bus, name.as_str(), PATH, PLAYER) else {
            continue;
        };
        let status: String = proxy.get_property("PlaybackStatus").unwrap_or_default();
        let status = match status.as_str() {
            "Playing" => PlaybackStatus::Playing,
            "Paused" => PlaybackStatus::Paused,
            _ => PlaybackStatus::Stopped,
        };
        let metadata: HashMap<String, OwnedValue> =
            proxy.get_property("Metadata").unwrap_or_default();
        let title = metadata
            .get("xesam:title")
            .and_then(|value| <&str>::try_from(value).ok())
            .unwrap_or("")
            .to_owned();
        let artist = metadata
            .get("xesam:artist")
            .and_then(|value| value.try_clone().ok())
            .and_then(|value| Vec::<String>::try_from(value).ok())
            .unwrap_or_default()
            .join(", ");
        let snapshot = Snapshot {
            player: name.clone(),
            title,
            artist,
            status,
            position_us: proxy
                .get_property::<i64>("Position")
                .ok()
                .filter(|v| *v >= 0),
            length_us: metadata
                .get("mpris:length")
                .and_then(|v| i64::try_from(v).ok())
                .filter(|v| *v > 0),
            track_id: metadata
                .get("mpris:trackid")
                .and_then(|v| v.try_clone().ok())
                .and_then(|v| zbus::zvariant::OwnedObjectPath::try_from(v).ok()),
            can_seek: proxy.get_property("CanSeek").unwrap_or(false),
        };
        if status == PlaybackStatus::Playing {
            return Ok(Some(snapshot));
        }
        if fallback.is_none() {
            fallback = Some(snapshot);
        }
    }
    Ok(fallback)
}

fn control(bus: &Connection, player: &str, command: Command) -> zbus::Result<()> {
    if let Command::SetPosition {
        player: target,
        track_id,
        position_us,
    } = &command
    {
        let proxy = Proxy::new(bus, target.as_str(), PATH, PLAYER)?;
        if proxy.get_property::<bool>("CanSeek").unwrap_or(false) {
            return proxy.call("SetPosition", &(track_id, position_us.max(&0)));
        }
        return Ok(());
    }
    let proxy = Proxy::new(bus, player, PATH, PLAYER)?;
    let method = match command {
        Command::PlayPause => "PlayPause",
        Command::Next => "Next",
        Command::Previous => "Previous",
        Command::SetPosition { .. } => unreachable!(),
    };
    proxy.call(method, &())
}
