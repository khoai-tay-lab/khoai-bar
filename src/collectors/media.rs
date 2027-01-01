use std::collections::HashMap;
use std::io::Read;
use std::process::{Command as ProcessCommand, Stdio};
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
    pub art_url: Option<String>,
    pub volume_percent: Option<u8>,
    pub volume_target: Option<VolumeTarget>,
    pub can_play_pause: bool,
    pub can_previous: bool,
    pub can_next: bool,
    pub position_us: Option<i64>,
    pub length_us: Option<i64>,
    pub track_id: Option<zbus::zvariant::OwnedObjectPath>,
    pub can_seek: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VolumeTarget {
    Pactl {
        index: String,
        wpctl_id: Option<String>,
    },
    Wpctl {
        id: String,
    },
    Mpris {
        player: String,
    },
}

#[derive(Clone, Debug)]
pub enum Command {
    PlayPause {
        player: String,
    },
    Next {
        player: String,
    },
    Previous {
        player: String,
    },
    SetVolume {
        target: VolumeTarget,
        percent: u8,
    },
    SetPosition {
        player: String,
        track_id: zbus::zvariant::OwnedObjectPath,
        position_us: i64,
    },
}

pub fn spawn() -> (Receiver<Vec<Snapshot>>, Sender<Command>) {
    let (snapshot_tx, snapshot_rx) = mpsc::channel();
    let (command_tx, command_rx) = mpsc::channel();
    thread::spawn(move || {
        let mut connection = None;
        let mut inputs = Vec::new();
        let mut last_audio_probe = None;
        loop {
            if connection.is_none() {
                connection = Connection::session().ok();
            }
            let current = match connection
                .as_ref()
                .map(|bus| poll(bus, &mut inputs, &mut last_audio_probe))
            {
                Some(Ok(snapshots)) => snapshots,
                Some(Err(_)) => {
                    connection = None;
                    inputs.clear();
                    last_audio_probe = None;
                    Vec::new()
                }
                None => Vec::new(),
            };
            if snapshot_tx.send(current).is_err() {
                break;
            }
            match command_rx.recv_timeout(Duration::from_secs(1)) {
                Ok(command) => {
                    let _ = control(connection.as_ref(), command);
                    last_audio_probe = None;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    });
    (snapshot_rx, command_tx)
}

#[derive(Clone, Debug)]
struct AudioInput {
    target: VolumeTarget,
    pid: Option<u32>,
    app: String,
    binary: String,
    percent: Option<u8>,
}

fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let output = ProcessCommand::new(program)
        .args(args)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn property<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (found, value) = line.split_once('=')?;
    (found.trim().trim_start_matches('*').trim() == key).then(|| value.trim().trim_matches('"'))
}

fn parse_percent(text: &str) -> Option<u8> {
    text.split('/').find_map(|part| {
        let digits = part.trim().strip_suffix('%')?.trim();
        digits
            .parse::<f32>()
            .ok()
            .map(|value| value.round().clamp(0.0, 150.0) as u8)
    })
}

fn parse_pactl_inputs(text: &str) -> Vec<AudioInput> {
    let mut inputs = Vec::new();
    let mut current: Option<AudioInput> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(index) = line.strip_prefix("Sink Input #") {
            if let Some(input) = current.take() {
                inputs.push(input);
            }
            current = Some(AudioInput {
                target: VolumeTarget::Pactl {
                    index: index.to_owned(),
                    wpctl_id: None,
                },
                pid: None,
                app: String::new(),
                binary: String::new(),
                percent: None,
            });
        }
        if let Some(input) = current.as_mut() {
            if let Some(value) = property(line, "application.process.id") {
                input.pid = value.parse().ok();
            } else if let Some(value) = property(line, "application.name") {
                input.app = value.to_owned();
            } else if let Some(value) = property(line, "application.process.binary") {
                input.binary = value.to_owned();
            } else if let Some(value) = property(line, "object.id") {
                if let VolumeTarget::Pactl { wpctl_id, .. } = &mut input.target {
                    *wpctl_id = Some(value.to_owned());
                }
            } else if let Some(value) = line.strip_prefix("Volume:") {
                input.percent = parse_percent(value);
            }
        }
    }
    if let Some(input) = current {
        inputs.push(input);
    }
    inputs
}

fn wpctl_streams(text: &str) -> Vec<(String, String)> {
    let mut in_audio = false;
    let mut in_streams = false;
    let mut rows = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "Audio" {
            in_audio = true;
            in_streams = false;
            continue;
        }
        if trimmed == "Video" || trimmed == "Settings" {
            in_audio = false;
            in_streams = false;
        }
        if !in_audio {
            continue;
        }
        if trimmed.ends_with("Streams:") {
            in_streams = true;
            continue;
        }
        if !in_streams {
            continue;
        }
        if trimmed.ends_with(':') {
            break;
        }
        let Some(column) = line.find(|c: char| c.is_ascii_digit()) else {
            continue;
        };
        let Some((id, label)) = line[column..].split_once('.') else {
            continue;
        };
        if id.parse::<u32>().is_ok() {
            rows.push((column + id.len(), id.to_owned(), label.trim().to_owned()));
        }
    }
    let Some(min_column) = rows.iter().map(|row| row.0).min() else {
        return Vec::new();
    };
    rows.into_iter()
        .filter(|row| row.0 == min_column)
        .map(|(_, id, label)| (id, label))
        .collect()
}

fn wpctl_inputs() -> Vec<AudioInput> {
    let Some(status) = command_output("wpctl", &["status"]) else {
        return Vec::new();
    };
    wpctl_streams(&status)
        .into_iter()
        .filter_map(|(id, _label)| {
            let inspect = command_output("wpctl", &["inspect", &id])?;
            let properties: HashMap<_, _> = inspect
                .lines()
                .filter_map(|line| {
                    let (key, value) =
                        line.trim().trim_start_matches('*').trim().split_once('=')?;
                    Some((
                        key.trim().to_owned(),
                        value.trim().trim_matches('"').to_owned(),
                    ))
                })
                .collect();
            let class = properties.get("media.class")?;
            if class != "Stream/Output/Audio" {
                return None;
            }
            let volume = command_output("wpctl", &["get-volume", &id])
                .and_then(|text| {
                    text.trim()
                        .strip_prefix("Volume:")
                        .and_then(|value| value.split_whitespace().next())
                        .and_then(|value| value.parse::<f32>().ok())
                })
                .map(|value| (value * 100.0).round().clamp(0.0, 150.0) as u8);
            Some(AudioInput {
                target: VolumeTarget::Wpctl { id },
                pid: properties
                    .get("application.process.id")
                    .and_then(|value| value.parse().ok()),
                app: properties
                    .get("application.name")
                    .cloned()
                    .unwrap_or_default(),
                binary: properties
                    .get("application.process.binary")
                    .cloned()
                    .unwrap_or_default(),
                percent: volume,
            })
        })
        .collect()
}

fn normalized(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn matches_name(suffix: &str, input: &AudioInput) -> bool {
    let suffix = normalized(suffix.split('.').next().unwrap_or(suffix));
    if suffix.len() < 3 {
        return false;
    }
    [&input.app, &input.binary].iter().any(|candidate| {
        let candidate = normalized(candidate);
        candidate.len() >= 3 && (candidate.contains(&suffix) || suffix.contains(&candidate))
    })
}

fn same_input(a: &AudioInput, b: &AudioInput) -> bool {
    if let (
        VolumeTarget::Pactl {
            wpctl_id: Some(id), ..
        },
        VolumeTarget::Wpctl { id: other },
    ) = (&a.target, &b.target)
    {
        if id == other {
            return true;
        }
    }
    a.pid.is_some()
        && a.pid == b.pid
        && ((!a.app.is_empty() && normalized(&a.app) == normalized(&b.app))
            || (!a.binary.is_empty() && normalized(&a.binary) == normalized(&b.binary)))
}

fn audio_inputs() -> Vec<AudioInput> {
    let mut inputs = command_output("pactl", &["list", "sink-inputs"])
        .map(|text| parse_pactl_inputs(&text))
        .unwrap_or_default();
    for input in wpctl_inputs() {
        if !inputs.iter().any(|existing| same_input(existing, &input)) {
            inputs.push(input);
        }
    }
    inputs
}

fn player_pid(bus: &Connection, name: &str) -> Option<u32> {
    let dbus = Proxy::new(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .ok()?;
    dbus.call("GetConnectionUnixProcessID", &(name)).ok()
}

fn matched_input<'a>(
    name: &str,
    pid: Option<u32>,
    inputs: &'a [AudioInput],
    used: &[bool],
) -> Option<(usize, &'a AudioInput)> {
    let suffix = name.strip_prefix("org.mpris.MediaPlayer2.").unwrap_or(name);
    inputs
        .iter()
        .enumerate()
        .filter(|(i, _)| !used[*i])
        .filter_map(|(i, input)| {
            let score = if pid.is_some() && pid == input.pid {
                2
            } else if matches_name(suffix, input) {
                1
            } else {
                0
            };
            (score > 0).then_some((score, i, input))
        })
        .max_by_key(|(score, _, _)| *score)
        .map(|(_, i, input)| (i, input))
}

fn poll(
    bus: &Connection,
    inputs: &mut Vec<AudioInput>,
    last_audio_probe: &mut Option<std::time::Instant>,
) -> zbus::Result<Vec<Snapshot>> {
    let dbus = Proxy::new(
        bus,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )?;
    let mut names: Vec<String> = dbus.call("ListNames", &())?;
    names.retain(|name| name.starts_with("org.mpris.MediaPlayer2."));
    names.sort();
    if names.is_empty() {
        inputs.clear();
        *last_audio_probe = None;
        return Ok(Vec::new());
    }
    if last_audio_probe.is_none_or(|last| last.elapsed() >= Duration::from_secs(5)) {
        *inputs = audio_inputs();
        *last_audio_probe = Some(std::time::Instant::now());
    }
    let mut used = vec![false; inputs.len()];
    let mut snapshots = Vec::new();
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
        let art_url = metadata
            .get("mpris:artUrl")
            .and_then(|value| <&str>::try_from(value).ok())
            .map(str::to_owned);
        let mpris_volume = proxy
            .get_property::<f64>("Volume")
            .ok()
            .map(|v| (v * 100.0).round().clamp(0.0, 150.0) as u8);
        let matched = matched_input(&name, player_pid(bus, &name), &inputs, &used);
        let (volume_percent, volume_target) = if let Some((index, input)) = matched {
            used[index] = true;
            (input.percent, Some(input.target.clone()))
        } else {
            (
                mpris_volume,
                mpris_volume.map(|_| VolumeTarget::Mpris {
                    player: name.clone(),
                }),
            )
        };
        snapshots.push(Snapshot {
            player: name.clone(),
            title,
            artist,
            status,
            art_url,
            volume_percent,
            volume_target,
            can_play_pause: proxy.get_property("CanControl").unwrap_or(true),
            can_previous: proxy.get_property("CanGoPrevious").unwrap_or(false),
            can_next: proxy.get_property("CanGoNext").unwrap_or(false),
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
        });
    }
    snapshots.sort_by_key(|item| item.status != PlaybackStatus::Playing);
    Ok(snapshots)
}

fn run_status(program: &str, args: &[&str]) -> bool {
    ProcessCommand::new(program)
        .args(args)
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn control(bus: Option<&Connection>, command: Command) -> zbus::Result<()> {
    if let Command::SetVolume {
        ref target,
        percent,
    } = command
    {
        let percent = percent.min(150);
        match target {
            VolumeTarget::Pactl { index, wpctl_id } => {
                if !run_status(
                    "pactl",
                    &["set-sink-input-volume", &index, &format!("{percent}%")],
                ) {
                    if !wpctl_id.as_ref().is_some_and(|id| {
                        run_status(
                            "wpctl",
                            &["set-volume", id, &format!("{:.2}", percent as f32 / 100.0)],
                        )
                    }) {
                        eprintln!("khoai-bar: source volume command failed");
                    }
                }
            }
            VolumeTarget::Wpctl { id } => {
                if !run_status(
                    "wpctl",
                    &["set-volume", &id, &format!("{:.2}", percent as f32 / 100.0)],
                ) {
                    eprintln!("khoai-bar: source volume command failed");
                }
            }
            VolumeTarget::Mpris { player } => {
                if let Some(bus) = bus {
                    let proxy = Proxy::new(bus, player.as_str(), PATH, PLAYER)?;
                    proxy.set_property("Volume", &(f64::from(percent) / 100.0))?;
                }
            }
        }
        return Ok(());
    }
    let Some(bus) = bus else {
        return Ok(());
    };
    let player = match &command {
        Command::PlayPause { player }
        | Command::Next { player }
        | Command::Previous { player }
        | Command::SetPosition { player, .. } => player,
        Command::SetVolume { .. } => unreachable!(),
    }
    .clone();
    let proxy = Proxy::new(bus, player.as_str(), PATH, PLAYER)?;
    match command {
        Command::PlayPause { .. } => proxy.call("PlayPause", &()),
        Command::Next { .. } => proxy.call("Next", &()),
        Command::Previous { .. } => proxy.call("Previous", &()),
        Command::SetPosition {
            track_id,
            position_us,
            ..
        } => {
            if proxy.get_property::<bool>("CanSeek").unwrap_or(false) {
                proxy.call("SetPosition", &(track_id, position_us.max(0)))
            } else {
                Ok(())
            }
        }
        Command::SetVolume { .. } => unreachable!(),
    }
}

pub struct ArtImage {
    pub url: String,
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

pub fn spawn_art() -> (Sender<String>, Receiver<Option<ArtImage>>) {
    let (request_tx, request_rx) = mpsc::channel::<String>();
    let (result_tx, result_rx) = mpsc::channel();
    thread::spawn(move || {
        let mut cache: HashMap<String, Option<(Vec<u8>, [usize; 2])>> = HashMap::new();
        while let Ok(url) = request_rx.recv() {
            let entry = cache.entry(url.clone()).or_insert_with(|| load_art(&url));
            let result = entry.as_ref().map(|(rgba, size)| ArtImage {
                url,
                size: *size,
                rgba: rgba.clone(),
            });
            if result_tx.send(result).is_err() {
                break;
            }
        }
    });
    (request_tx, result_rx)
}

fn decode_file_url(url: &str) -> Option<String> {
    let path = url.strip_prefix("file://")?;
    let path = path.strip_prefix("localhost").unwrap_or(path);
    let mut bytes = Vec::new();
    let mut chars = path.as_bytes().iter().copied();
    while let Some(byte) = chars.next() {
        if byte == b'%' {
            let hi = (chars.next()? as char).to_digit(16)?;
            let lo = (chars.next()? as char).to_digit(16)?;
            bytes.push((hi * 16 + lo) as u8);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

fn load_art(url: &str) -> Option<(Vec<u8>, [usize; 2])> {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    let bytes = if let Some(path) = decode_file_url(url) {
        let file = std::fs::File::open(path).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        bytes
    } else if url.starts_with("https://") || url.starts_with("http://") {
        let output = ProcessCommand::new("curl")
            .args([
                "--fail",
                "--location",
                "--silent",
                "--show-error",
                "--max-time",
                "6",
                "--max-filesize",
                "8000000",
                url,
            ])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        output.stdout
    } else {
        return None;
    };
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let image = image::load_from_memory(&bytes).ok()?;
    let image = image.thumbnail(1024, 1024).to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some((image.into_raw(), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_inputs_match_mpris_by_pid_or_binary_and_keep_exact_volume_target() {
        let output = r#"Sink Input #42
    Volume: front-left: 65536 / 100% / 0.00 dB
    Properties:
        application.process.id = "1234"
        application.name = "Firefox"
        application.process.binary = "firefox"
        media.name = "Playback"
        object.id = "88"
Sink Input #43
    Volume: front-left: 32768 / 50% / -6.00 dB
    Properties:
        application.name = "Video Player"
        application.process.binary = "mpv"
"#;
        let inputs = parse_pactl_inputs(output);
        assert_eq!(inputs.len(), 2);
        assert_eq!(inputs[0].percent, Some(100));
        assert_eq!(inputs[1].percent, Some(50));
        assert_eq!(
            inputs[0].target,
            VolumeTarget::Pactl {
                index: "42".into(),
                wpctl_id: Some("88".into())
            }
        );
        assert_eq!(
            matched_input(
                "org.mpris.MediaPlayer2.firefox.instance1",
                None,
                &inputs,
                &[false, false]
            )
            .map(|(index, _)| index),
            Some(0)
        );
        assert_eq!(
            matched_input(
                "org.mpris.MediaPlayer2.unrelated",
                Some(1234),
                &inputs,
                &[false, false]
            )
            .map(|(index, _)| index),
            Some(0)
        );
        assert_eq!(
            matched_input("org.mpris.MediaPlayer2.mpv", None, &inputs, &[false, false])
                .map(|(index, _)| index),
            Some(1)
        );
    }

    #[test]
    fn wireplumber_streams_skip_links_and_sink_devices() {
        let output = "Audio\n ├─ Sinks:\n │      53. Speakers [vol: 1.00]\n └─ Streams:\n        95. Firefox\n            108. output_FL > Speakers:playback_FL [active]\n       102. Chrome\n             96. output_FL > Speakers:playback_FL [active]\nVideo\n └─ Streams:\n       210. Camera\n";
        assert_eq!(
            wpctl_streams(output),
            vec![
                ("95".into(), "Firefox".into()),
                ("102".into(), "Chrome".into())
            ]
        );
    }
}
