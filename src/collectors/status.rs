use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

#[derive(Clone, Default)]
pub struct WifiStatus {
    pub available: bool,
    pub enabled: bool,
    pub connected: bool,
    pub ssid: String,
    pub signal: u8,
}

#[derive(Clone, Default)]
pub struct BluetoothStatus {
    pub enabled: bool,
    pub device: Option<String>,
}

#[derive(Clone, Default)]
pub struct VolumeStatus {
    pub available: bool,
    pub muted: bool,
    pub percent: u8,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub wifi: WifiStatus,
    pub bluetooth: BluetoothStatus,
    pub volume: VolumeStatus,
}

pub enum Request {
    SetWifi(bool),
    SetVolume(u8),
    ToggleBluetooth(bool),
    ToggleMute,
    AdjustVolume(i8),
}

pub fn spawn() -> (Receiver<Snapshot>, Sender<Request>) {
    let (snapshot_sender, snapshot_receiver) = mpsc::channel();
    let (request_sender, request_receiver) = mpsc::channel();
    thread::spawn(move || loop {
        if snapshot_sender.send(collect()).is_err() {
            break;
        }
        match request_receiver.recv_timeout(Duration::from_secs(3)) {
            Ok(request) => handle(request),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    });
    (snapshot_receiver, request_sender)
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let result = Command::new(program).args(args).output().ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).into_owned())
}

fn collect() -> Snapshot {
    Snapshot {
        wifi: wifi(),
        bluetooth: bluetooth(),
        volume: volume(),
    }
}

fn wifi() -> WifiStatus {
    let radio = output("nmcli", &["radio", "wifi"]);
    let base = WifiStatus {
        available: radio.is_some(),
        enabled: radio.as_deref().is_some_and(|s| s.trim() == "enabled"),
        ..WifiStatus::default()
    };
    let Some(list) = output(
        "nmcli",
        &[
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL",
            "device",
            "wifi",
            "list",
            "--rescan",
            "no",
        ],
    ) else {
        return base;
    };
    for line in list.lines() {
        if let Some(rest) = line.strip_prefix("*:") {
            if let Some((ssid, signal)) = rest.rsplit_once(':') {
                return WifiStatus {
                    connected: true,
                    ssid: ssid.replace("\\:", ":"),
                    signal: signal.parse::<u8>().unwrap_or(0).min(100),
                    ..base
                };
            }
        }
    }
    base
}

fn bluetooth() -> BluetoothStatus {
    let Some(info) = output("bluetoothctl", &["show"]) else {
        return BluetoothStatus::default();
    };
    let enabled = info.lines().any(|line| line.trim() == "Powered: yes");
    let device = if enabled {
        output("bluetoothctl", &["devices", "Connected"]).and_then(|devices| {
            devices.lines().find_map(|line| {
                let (_, rest) = line.strip_prefix("Device ")?.split_once(' ')?;
                Some(rest.to_owned())
            })
        })
    } else {
        None
    };
    BluetoothStatus { enabled, device }
}

fn volume() -> VolumeStatus {
    if let Some(value) = output("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]) {
        if let Some(level) = value
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<f32>().ok())
        {
            return VolumeStatus {
                available: true,
                muted: value.contains("[MUTED]"),
                percent: (level * 100.0).round().clamp(0.0, 150.0) as u8,
            };
        }
    }
    let Some(value) = output("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]) else {
        return VolumeStatus::default();
    };
    let Some(percent) = value
        .split_whitespace()
        .find_map(|word| word.strip_suffix('%').and_then(|n| n.parse::<u8>().ok()))
    else {
        return VolumeStatus::default();
    };
    let muted = output("pactl", &["get-sink-mute", "@DEFAULT_SINK@"])
        .is_some_and(|result| result.trim() == "Mute: yes");
    VolumeStatus {
        available: true,
        muted,
        percent: percent.min(150),
    }
}

fn handle(request: Request) {
    match request {
        Request::SetWifi(enabled) => {
            let _ = output(
                "nmcli",
                &["radio", "wifi", if enabled { "on" } else { "off" }],
            );
        }
        Request::SetVolume(percent) => {
            let amount = format!("{}%", percent.min(150));
            if output(
                "wpctl",
                &["set-volume", "-l", "1.5", "@DEFAULT_AUDIO_SINK@", &amount],
            )
            .is_none()
            {
                let _ = output("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &amount]);
            }
        }
        Request::ToggleBluetooth(enabled) => {
            let _ = output(
                "bluetoothctl",
                &["power", if enabled { "off" } else { "on" }],
            );
        }
        Request::ToggleMute => {
            if output("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]).is_none() {
                let _ = output("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
            }
        }
        Request::AdjustVolume(delta) => {
            let wpctl_amount = format!(
                "{}%{}",
                delta.unsigned_abs(),
                if delta < 0 { "-" } else { "+" }
            );
            let pactl_amount = format!(
                "{}{}%",
                if delta < 0 { "-" } else { "+" },
                delta.unsigned_abs()
            );
            if output(
                "wpctl",
                &[
                    "set-volume",
                    "-l",
                    "1.5",
                    "@DEFAULT_AUDIO_SINK@",
                    &wpctl_amount,
                ],
            )
            .is_none()
            {
                let _ = output(
                    "pactl",
                    &["set-sink-volume", "@DEFAULT_SINK@", &pactl_amount],
                );
            }
        }
    }
}
