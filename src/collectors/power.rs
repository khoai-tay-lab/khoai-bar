use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

#[derive(Clone, Copy, Debug)]
pub struct Snapshot {
    pub percentage: f64,
    pub charging: bool,
}

pub fn spawn() -> Receiver<Option<Snapshot>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut connection = None;
        loop {
            if connection.is_none() {
                connection = Connection::system().ok();
            }
            let snapshot = match connection.as_ref().map(poll) {
                Some(Ok(snapshot)) => snapshot,
                Some(Err(_)) => {
                    connection = None;
                    None
                }
                None => None,
            };
            if sender.send(snapshot).is_err() {
                break;
            }
            thread::sleep(Duration::from_secs(5));
        }
    });
    receiver
}

fn poll(bus: &Connection) -> zbus::Result<Option<Snapshot>> {
    let upower = Proxy::new(
        bus,
        "org.freedesktop.UPower",
        "/org/freedesktop/UPower",
        "org.freedesktop.UPower",
    )?;
    let path: OwnedObjectPath = upower.call("GetDisplayDevice", &())?;
    let device = Proxy::new(
        bus,
        "org.freedesktop.UPower",
        path.as_str(),
        "org.freedesktop.UPower.Device",
    )?;
    let present: bool = device.get_property("IsPresent")?;
    let kind: u32 = device.get_property("Type")?;
    if !present || kind != 2 {
        return Ok(None);
    }
    let percentage: f64 = device.get_property("Percentage")?;
    let state: u32 = device.get_property("State")?;
    Ok(Some(Snapshot {
        percentage: percentage.clamp(0.0, 100.0),
        charging: matches!(state, 1 | 4 | 5),
    }))
}
