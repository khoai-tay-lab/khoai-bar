use std::fs;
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
    pub brightness: Option<u8>,
    pub keyboard: Option<KeyboardStatus>,
    pub power_mode: Option<String>,
    pub power_modes: Vec<String>,
    pub night_light: Option<bool>,
    pub dark_style: Option<bool>,
    pub airplane: Option<bool>,
    pub auto_rotate: Option<bool>,
    pub networks: Vec<WifiNetwork>,
    pub devices: Vec<BluetoothDevice>,
}

#[derive(Clone, Default)]
pub struct KeyboardStatus {
    pub device: String,
    pub level: u8,
    pub max: u8,
}

#[derive(Clone, Default)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u8,
    pub security: String,
    pub active: bool,
}

#[derive(Clone, Default)]
pub struct BluetoothDevice {
    pub address: String,
    pub name: String,
    pub connected: bool,
}

pub enum Request {
    SetOpen(bool),
    SetWifi(bool),
    SetVolume(u8),
    ToggleBluetooth(bool),
    ToggleMute,
    AdjustVolume(i8),
    SetBrightness(u8),
    SetKeyboard { device: String, level: u8 },
    SetPowerMode(String),
    SetNightLight(bool),
    SetDarkStyle(bool),
    SetAirplane(bool),
    SetAutoRotate(bool),
    ConnectWifi(String),
    ScanWifi,
    ToggleDevice { address: String, connected: bool },
    LaunchScreenshot,
    LaunchSettings,
    LockSession,
    PowerMenu,
}

pub fn spawn() -> (Receiver<Snapshot>, Sender<Request>) {
    let (snapshot_sender, snapshot_receiver) = mpsc::channel();
    let (request_sender, request_receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut open = false;
        loop {
            if snapshot_sender.send(collect(open)).is_err() {
                break;
            }
            let interval = if open { 5 } else { 10 };
            match request_receiver.recv_timeout(Duration::from_secs(interval)) {
                Ok(Request::SetOpen(next)) => open = next,
                Ok(request) => handle(request),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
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

fn collect(open: bool) -> Snapshot {
    Snapshot {
        wifi: wifi(),
        bluetooth: bluetooth(),
        volume: volume(),
        brightness: open.then(brightness).flatten(),
        keyboard: open.then(keyboard).flatten(),
        power_mode: open
            .then(|| output("powerprofilesctl", &["get"]).map(|s| s.trim().to_owned()))
            .flatten(),
        power_modes: if open { power_modes() } else { Vec::new() },
        night_light: open
            .then(|| {
                gsetting_bool(
                    "org.gnome.settings-daemon.plugins.color",
                    "night-light-enabled",
                )
            })
            .flatten(),
        dark_style: open
            .then(|| {
                output(
                    "gsettings",
                    &["get", "org.gnome.desktop.interface", "color-scheme"],
                )
                .map(|s| s.contains("prefer-dark"))
            })
            .flatten(),
        airplane: open
            .then(|| output("nmcli", &["radio", "all"]).map(|s| s.trim() == "disabled"))
            .flatten(),
        auto_rotate: open
            .then(|| {
                gsetting_bool(
                    "org.gnome.settings-daemon.peripherals.touchscreen",
                    "orientation-lock",
                )
                .map(|v| !v)
            })
            .flatten(),
        networks: if open { networks() } else { Vec::new() },
        devices: if open { devices() } else { Vec::new() },
    }
}

fn gsetting_bool(schema: &str, key: &str) -> Option<bool> {
    match output("gsettings", &["get", schema, key])?.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn power_modes() -> Vec<String> {
    let Some(text) = output("powerprofilesctl", &["list"]) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let mode = line
                .trim()
                .trim_start_matches('*')
                .trim()
                .split(':')
                .next()?;
            ["performance", "balanced", "power-saver"]
                .contains(&mode)
                .then(|| mode.to_owned())
        })
        .collect()
}

fn brightness() -> Option<u8> {
    let text = output("brightnessctl", &["-c", "backlight", "-m"])?;
    text.trim()
        .split(',')
        .nth(3)?
        .trim_end_matches('%')
        .parse()
        .ok()
}

fn keyboard() -> Option<KeyboardStatus> {
    let entry = fs::read_dir("/sys/class/leds")
        .ok()?
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains("kbd_backlight")
        })?;
    let device = entry.file_name().to_string_lossy().into_owned();
    let max = fs::read_to_string(entry.path().join("max_brightness"))
        .ok()?
        .trim()
        .parse::<u8>()
        .ok()?;
    let level = fs::read_to_string(entry.path().join("brightness"))
        .ok()?
        .trim()
        .parse::<u8>()
        .ok()?;
    Some(KeyboardStatus { device, level, max })
}

fn split_nmcli(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            fields.last_mut().unwrap().push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == ':' {
            fields.push(String::new());
        } else {
            fields.last_mut().unwrap().push(ch);
        }
    }
    fields
}

fn networks() -> Vec<WifiNetwork> {
    let Some(text) = output(
        "nmcli",
        &[
            "-t",
            "-f",
            "SSID,SIGNAL,SECURITY,ACTIVE",
            "dev",
            "wifi",
            "list",
            "--rescan",
            "no",
        ],
    ) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for line in text.lines() {
        let fields = split_nmcli(line);
        if fields.len() < 4
            || fields[0].is_empty()
            || rows.iter().any(|r: &WifiNetwork| r.ssid == fields[0])
        {
            continue;
        }
        rows.push(WifiNetwork {
            ssid: fields[0].clone(),
            signal: fields[1].parse::<u8>().unwrap_or(0).min(100),
            security: fields[2].clone(),
            active: fields[3] == "yes",
        });
    }
    rows.sort_by_key(|r| (!r.active, std::cmp::Reverse(r.signal)));
    rows.truncate(12);
    rows
}

fn devices() -> Vec<BluetoothDevice> {
    let Some(text) = output("bluetoothctl", &["devices", "Paired"])
        .or_else(|| output("bluetoothctl", &["devices"]))
    else {
        return Vec::new();
    };
    let connected_list = output("bluetoothctl", &["devices", "Connected"]).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("Device ")?;
            let (address, name) = rest.split_once(' ')?;
            let connected = connected_list
                .lines()
                .any(|line| line.starts_with(&format!("Device {address} ")));
            Some(BluetoothDevice {
                address: address.into(),
                name: name.into(),
                connected,
            })
        })
        .take(12)
        .collect()
}

fn launch(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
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
        Request::SetOpen(_) => {}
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
        Request::SetBrightness(level) => {
            let value = format!("{}%", level.min(100));
            let _ = output("brightnessctl", &["-c", "backlight", "set", &value]);
        }
        Request::SetKeyboard { device, level } => {
            let value = level.to_string();
            let _ = output("brightnessctl", &["-d", &device, "set", &value]);
        }
        Request::SetPowerMode(mode) => {
            if ["performance", "balanced", "power-saver"].contains(&mode.as_str()) {
                let _ = output("powerprofilesctl", &["set", &mode]);
            }
        }
        Request::SetNightLight(on) => {
            let _ = output(
                "gsettings",
                &[
                    "set",
                    "org.gnome.settings-daemon.plugins.color",
                    "night-light-enabled",
                    if on { "true" } else { "false" },
                ],
            );
        }
        Request::SetDarkStyle(on) => {
            let _ = output(
                "gsettings",
                &[
                    "set",
                    "org.gnome.desktop.interface",
                    "color-scheme",
                    if on { "prefer-dark" } else { "default" },
                ],
            );
        }
        Request::SetAirplane(on) => {
            let _ = output("nmcli", &["radio", "all", if on { "off" } else { "on" }]);
        }
        Request::SetAutoRotate(on) => {
            let _ = output(
                "gsettings",
                &[
                    "set",
                    "org.gnome.settings-daemon.peripherals.touchscreen",
                    "orientation-lock",
                    if on { "false" } else { "true" },
                ],
            );
        }
        Request::ConnectWifi(ssid) => {
            let _ = output("nmcli", &["dev", "wifi", "connect", &ssid]);
        }
        Request::ScanWifi => {
            let _ = output("nmcli", &["dev", "wifi", "rescan"]);
        }
        Request::ToggleDevice { address, connected } => {
            let _ = output(
                "bluetoothctl",
                &[if connected { "disconnect" } else { "connect" }, &address],
            );
        }
        Request::LaunchScreenshot => {
            let _ = launch("gnome-screenshot", &["-i"]);
        }
        Request::LaunchSettings => {
            let _ = launch("gnome-control-center", &[]);
        }
        Request::LockSession => {
            if !launch("loginctl", &["lock-session"]) {
                let _ = launch("gnome-screensaver-command", &["-l"]);
            }
        }
        Request::PowerMenu => {
            let _ = launch("gnome-session-quit", &["--power-off"]);
        }
    }
}
