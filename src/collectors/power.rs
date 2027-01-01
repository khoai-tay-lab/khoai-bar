use std::fs;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedObjectPath;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapshot {
    pub percentage: f64,
    pub charging: bool,
}

pub fn spawn() -> Receiver<Option<Snapshot>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut connection = None;
        let mut upower_snapshot = None;
        let mut next_upower = Instant::now();
        let mut published = None;
        let mut first = true;
        loop {
            let sysfs_snapshot = poll_sysfs();
            if sysfs_snapshot.is_none() && Instant::now() >= next_upower {
                if connection.is_none() {
                    connection = Connection::system().ok();
                }
                upower_snapshot = match connection.as_ref().map(poll) {
                    Some(Ok(snapshot)) => snapshot,
                    Some(Err(_)) => {
                        connection = None;
                        None
                    }
                    None => None,
                };
                next_upower = Instant::now() + Duration::from_secs(5);
            }
            let snapshot = sysfs_snapshot.or(upower_snapshot);
            if first || snapshot != published {
                if sender.send(snapshot).is_err() {
                    break;
                }
                published = snapshot;
                first = false;
            }
            thread::sleep(Duration::from_millis(750));
        }
    });
    receiver
}

fn poll_sysfs() -> Option<Snapshot> {
    poll_sysfs_at(Path::new("/sys/class/power_supply"))
}

fn poll_sysfs_at(root: &Path) -> Option<Snapshot> {
    let supplies = fs::read_dir(root).ok()?;
    let mut battery = None;
    let mut charger_present = false;
    let mut charger_online = false;
    for entry in supplies.flatten() {
        let path = entry.path();
        let Ok(kind) = fs::read_to_string(path.join("type")) else {
            continue;
        };
        if kind.trim() == "Battery" {
            let Some(percentage) = fs::read_to_string(path.join("capacity"))
                .ok()
                .and_then(|value| value.trim().parse::<f64>().ok())
                .filter(|value| value.is_finite())
            else {
                continue;
            };
            let percentage = percentage.clamp(0.0, 100.0);
            let status = fs::read_to_string(path.join("status")).unwrap_or_default();
            battery = Some((percentage, status));
        } else if let Ok(online) = fs::read_to_string(path.join("online")) {
            charger_present = true;
            charger_online |= online.trim() == "1";
        }
    }
    battery.map(|(percentage, status)| Snapshot {
        percentage,
        charging: if charger_present {
            charger_online
        } else {
            matches!(status.trim(), "Charging" | "Full")
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charger_online_overrides_lagging_battery_status() {
        let root = std::env::temp_dir().join(format!(
            "khoai-bar-power-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("BAT0")).unwrap();
        fs::create_dir_all(root.join("AC")).unwrap();
        fs::write(root.join("BAT0/type"), "Battery").unwrap();
        fs::write(root.join("BAT0/capacity"), "64").unwrap();
        fs::write(root.join("BAT0/status"), "Discharging").unwrap();
        fs::write(root.join("AC/type"), "Mains").unwrap();
        fs::write(root.join("AC/online"), "1").unwrap();
        assert!(poll_sysfs_at(&root).unwrap().charging);
        fs::write(root.join("BAT0/status"), "Charging").unwrap();
        fs::write(root.join("AC/online"), "0").unwrap();
        assert!(!poll_sysfs_at(&root).unwrap().charging);
        fs::remove_dir_all(root).unwrap();
    }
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
