use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WifiStatus {
    pub available: bool,
    pub enabled: bool,
    pub connected: bool,
    pub ssid: String,
    pub signal: u8,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BluetoothStatus {
    pub enabled: bool,
    pub device: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct VolumeStatus {
    pub available: bool,
    pub muted: bool,
    pub percent: u8,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub compact_ready: bool,
    pub detailed_ready: bool,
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
    pub wifi_connecting: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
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

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct CachedStatus {
    compact_ready: bool,
    detailed_ready: bool,
    wifi: WifiStatus,
    bluetooth: BluetoothStatus,
    volume: VolumeStatus,
    brightness: Option<u8>,
    keyboard: Option<KeyboardStatus>,
    power_mode: Option<String>,
    power_modes: Vec<String>,
    night_light: Option<bool>,
    dark_style: Option<bool>,
    airplane: Option<bool>,
    auto_rotate: Option<bool>,
}

fn cache_path() -> Option<PathBuf> {
    let root = std::env::var_os("XDG_CACHE_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(root.join("khoai-bar").join("status.toml"))
}

pub fn load_cached_snapshot() -> Snapshot {
    let mut cached = cache_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| toml::from_str::<CachedStatus>(&text).ok())
        .unwrap_or_default();
    cached.wifi.signal = cached.wifi.signal.min(100);
    cached.volume.percent = cached.volume.percent.min(150);
    cached.brightness = cached.brightness.map(|level| level.min(100));
    if let Some(keyboard) = cached.keyboard.as_mut() {
        keyboard.level = keyboard.level.min(keyboard.max);
    }
    if cached
        .power_mode
        .as_deref()
        .is_some_and(|mode| !["performance", "balanced", "power-saver"].contains(&mode))
    {
        cached.power_mode = None;
    }
    Snapshot {
        compact_ready: cached.compact_ready,
        detailed_ready: cached.detailed_ready,
        wifi: cached.wifi,
        bluetooth: cached.bluetooth,
        volume: cached.volume,
        brightness: cached.brightness,
        keyboard: cached.keyboard,
        power_mode: cached.power_mode,
        power_modes: cached.power_modes,
        night_light: cached.night_light,
        dark_style: cached.dark_style,
        airplane: cached.airplane,
        auto_rotate: cached.auto_rotate,
        ..Snapshot::default()
    }
}

fn save_cached_snapshot(snapshot: &Snapshot, last_saved: &mut String) {
    let cached = CachedStatus {
        compact_ready: snapshot.compact_ready,
        detailed_ready: snapshot.detailed_ready,
        wifi: snapshot.wifi.clone(),
        bluetooth: snapshot.bluetooth.clone(),
        volume: snapshot.volume.clone(),
        brightness: snapshot.brightness,
        keyboard: snapshot.keyboard.clone(),
        power_mode: snapshot.power_mode.clone(),
        power_modes: snapshot.power_modes.clone(),
        night_light: snapshot.night_light,
        dark_style: snapshot.dark_style,
        airplane: snapshot.airplane,
        auto_rotate: snapshot.auto_rotate,
    };
    let Ok(text) = toml::to_string(&cached) else {
        return;
    };
    if *last_saved == text {
        return;
    }
    let Some(path) = cache_path() else { return };
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let temporary = path.with_extension("toml.tmp");
    if fs::write(&temporary, &text).is_ok() && fs::rename(&temporary, &path).is_ok() {
        *last_saved = text;
    }
}

fn retain_expanded_status(mut fresh: Snapshot, previous: &Snapshot) -> Snapshot {
    fresh.detailed_ready = previous.detailed_ready;
    fresh.brightness = previous.brightness;
    fresh.keyboard = previous.keyboard.clone();
    fresh.power_mode = previous.power_mode.clone();
    fresh.power_modes = previous.power_modes.clone();
    fresh.night_light = previous.night_light;
    fresh.dark_style = previous.dark_style;
    fresh.auto_rotate = previous.auto_rotate;
    fresh
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn compact_refresh_retains_quick_settings_values() {
        let previous = Snapshot {
            brightness: Some(52),
            power_mode: Some("balanced".into()),
            night_light: Some(true),
            dark_style: Some(true),
            auto_rotate: Some(false),
            ..Snapshot::default()
        };
        let fresh = Snapshot {
            volume: VolumeStatus {
                available: true,
                percent: 64,
                ..VolumeStatus::default()
            },
            ..Snapshot::default()
        };
        let retained = retain_expanded_status(fresh, &previous);
        assert_eq!(retained.volume.percent, 64);
        assert_eq!(retained.brightness, Some(52));
        assert_eq!(retained.power_mode.as_deref(), Some("balanced"));
        assert_eq!(retained.night_light, Some(true));
        assert_eq!(retained.dark_style, Some(true));
        assert_eq!(retained.auto_rotate, Some(false));
    }
}

pub enum Request {
    SetOpen(bool),
    SetWifi(bool),
    SetVolume(u8),
    ToggleBluetooth(bool),
    ToggleMute,
    AdjustVolume(i8),
    SetBrightness(u8),
    CommitBrightness(u8),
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
    LaunchSettingsPanel(&'static str),
    LockSession,
    PowerMenu,
}

pub fn spawn() -> (Receiver<Snapshot>, SyncSender<Request>) {
    let (snapshot_sender, snapshot_receiver) = mpsc::channel();
    let (request_sender, request_receiver) = mpsc::sync_channel(128);
    thread::spawn(move || {
        let (wifi_done_sender, wifi_done_receiver) = mpsc::channel();
        let (wifi_request_sender, wifi_request_receiver) = mpsc::sync_channel::<String>(1);
        thread::spawn(move || {
            while let Ok(ssid) = wifi_request_receiver.recv() {
                if let Err(error) =
                    nmcli_output(&["dev", "wifi", "connect", &ssid], Duration::from_secs(13))
                {
                    eprintln!("khoai-bar: Wi-Fi connection failed: {error}");
                }
                if wifi_done_sender.send(()).is_err() {
                    break;
                }
            }
        });
        let mut open = false;
        let mut connecting = None;
        let mut pending = VecDeque::new();
        let mut snapshot = load_cached_snapshot();
        let mut last_saved = String::new();
        snapshot = retain_expanded_status(collect(open), &snapshot);
        save_cached_snapshot(&snapshot, &mut last_saved);
        if snapshot_sender.send(snapshot.clone()).is_err() {
            return;
        }
        let mut next_poll = Instant::now() + Duration::from_secs(10);
        loop {
            let wifi_done = wifi_done_receiver.try_recv().is_ok();
            if wifi_done {
                connecting = None;
                snapshot.wifi_connecting = None;
                if snapshot_sender.send(snapshot.clone()).is_err() {
                    break;
                }
            }
            let request = if wifi_done {
                Err(mpsc::RecvTimeoutError::Timeout)
            } else {
                pending.pop_front().map(Ok).unwrap_or_else(|| {
                    request_receiver.recv_timeout(
                        next_poll
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(250)),
                    )
                })
            };
            match request {
                Ok(Request::SetOpen(next)) => {
                    open = next;
                    let fresh = collect(open);
                    snapshot = if open {
                        fresh
                    } else {
                        retain_expanded_status(fresh, &snapshot)
                    };
                    next_poll = Instant::now() + Duration::from_secs(if open { 5 } else { 10 });
                }
                Ok(Request::SetBrightness(mut level)) => {
                    while let Ok(request) = request_receiver.try_recv() {
                        match request {
                            Request::SetBrightness(next) => level = next,
                            other => pending.push_back(other),
                        }
                    }
                    let applied = set_brightness(level, false);
                    snapshot.brightness = if applied {
                        Some(level.min(100))
                    } else {
                        brightness()
                    };
                }
                Ok(Request::CommitBrightness(level)) => {
                    let applied = set_brightness(level, true);
                    snapshot.brightness = if applied {
                        Some(level.min(100))
                    } else {
                        brightness()
                    };
                }
                Ok(Request::SetKeyboard { device, mut level }) => {
                    while let Ok(request) = request_receiver.try_recv() {
                        match request {
                            Request::SetKeyboard {
                                device: next_device,
                                level: next_level,
                            } if next_device == device => level = next_level,
                            other => pending.push_back(other),
                        }
                    }
                    if let Err(error) = set_keyboard(&device, level) {
                        eprintln!("khoai-bar: keyboard backlight: {error}");
                    }
                    snapshot.keyboard = keyboard();
                }
                Ok(Request::ConnectWifi(ssid)) => {
                    if connecting.is_none() && wifi_request_sender.try_send(ssid.clone()).is_ok() {
                        connecting = Some(ssid);
                        snapshot.wifi_connecting = connecting.clone();
                        if snapshot_sender.send(snapshot.clone()).is_err() {
                            break;
                        }
                    }
                    continue;
                }
                Ok(Request::ToggleBluetooth(enabled)) => {
                    toggle_bluetooth(enabled);
                    snapshot.bluetooth = bluetooth();
                    if snapshot.bluetooth.enabled == enabled {
                        eprintln!("khoai-bar: Bluetooth power state did not change");
                    }
                    if snapshot_sender.send(snapshot.clone()).is_err() {
                        break;
                    }
                    snapshot.devices = if open && snapshot.bluetooth.enabled {
                        devices()
                    } else {
                        Vec::new()
                    };
                    next_poll = Instant::now() + Duration::from_secs(if open { 5 } else { 10 });
                }
                Ok(request) => {
                    handle(request);
                    let fresh = collect(open);
                    snapshot = if open {
                        fresh
                    } else {
                        retain_expanded_status(fresh, &snapshot)
                    };
                    next_poll = Instant::now() + Duration::from_secs(if open { 5 } else { 10 });
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if !wifi_done && Instant::now() < next_poll {
                        continue;
                    }
                    let fresh = collect(open);
                    snapshot = if open {
                        fresh
                    } else {
                        retain_expanded_status(fresh, &snapshot)
                    };
                    next_poll = Instant::now() + Duration::from_secs(if open { 5 } else { 10 });
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            snapshot.wifi_connecting = connecting.clone();
            save_cached_snapshot(&snapshot, &mut last_saved);
            if snapshot_sender.send(snapshot.clone()).is_err() {
                break;
            }
        }
    });
    (snapshot_receiver, request_sender)
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    if program == "nmcli" {
        return nmcli_output(args, Duration::from_secs(3)).ok();
    }
    let result = Command::new(program).args(args).output().ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).into_owned())
}

fn bounded_output(program: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut stdout = child.stdout.take().ok_or("missing stdout")?;
    let mut stderr = child.stderr.take().ok_or("missing stderr")?;
    let (stdout_sender, stdout_receiver) = mpsc::channel();
    let (stderr_sender, stderr_receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout_sender.send(stdout.read_to_end(&mut bytes).map(|_| bytes));
    });
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr_sender.send(stderr.read_to_end(&mut bytes).map(|_| bytes));
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err("timed out".to_owned());
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(error.to_string());
            }
        }
    };
    let status = status?;
    let stdout = stdout_receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "stdout read timed out")?
        .map_err(|error| error.to_string())?;
    let stderr = stderr_receiver
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "stderr read timed out")?
        .map_err(|error| error.to_string())?;
    if status.success() {
        Ok(String::from_utf8_lossy(&stdout).into_owned())
    } else {
        let detail = String::from_utf8_lossy(&stderr);
        Err(detail
            .lines()
            .find(|line| !line.trim().is_empty())
            .map(str::trim)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("exit status {status}")))
    }
}

fn nmcli_output(args: &[&str], wait: Duration) -> Result<String, String> {
    let wait_secs = wait.as_secs().to_string();
    let mut bounded_args = vec!["--wait", wait_secs.as_str()];
    bounded_args.extend_from_slice(args);
    bounded_output("nmcli", &bounded_args, wait + Duration::from_secs(2))
}

fn bluetooth_command(program: &str, args: &[&str], action: &str) -> Option<String> {
    match Command::new(program).args(args).output() {
        Ok(result) => {
            let stdout = String::from_utf8_lossy(&result.stdout);
            let stderr = String::from_utf8_lossy(&result.stderr);
            let detail = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            if result.status.success()
                && !detail.contains("Failed")
                && !detail.contains("No default controller")
            {
                Some(stdout.into_owned())
            } else {
                eprintln!(
                    "khoai-bar: Bluetooth {action} failed: {}",
                    detail
                        .lines()
                        .find(|line| !line.trim().is_empty())
                        .unwrap_or("command returned an error")
                );
                None
            }
        }
        Err(error) => {
            eprintln!("khoai-bar: Bluetooth {action} failed: {error}");
            None
        }
    }
}

fn toggle_bluetooth(enabled: bool) {
    let rfkill = if std::path::Path::new("/usr/sbin/rfkill").is_file() {
        "/usr/sbin/rfkill"
    } else {
        "rfkill"
    };
    if !enabled {
        if let Some(state) = bluetooth_command(rfkill, &["list", "bluetooth"], "block check") {
            if bluetooth_soft_blocked(&state) {
                let _ = bluetooth_command(rfkill, &["unblock", "bluetooth"], "unblock");
            }
        }
    }
    let target = if enabled { "off" } else { "on" };
    let _ = bluetooth_command("bluetoothctl", &["power", target], "power change");
}

fn bluetooth_soft_blocked(state: &str) -> bool {
    state
        .lines()
        .any(|line| line.trim().eq_ignore_ascii_case("Soft blocked: yes"))
}

fn collect(open: bool) -> Snapshot {
    let wifi = wifi();
    let mut networks = if open { networks() } else { Vec::new() };
    if open && wifi.connected {
        for network in &mut networks {
            network.active = network.ssid == wifi.ssid;
        }
        if !networks.iter().any(|network| network.active) {
            networks.insert(
                0,
                WifiNetwork {
                    ssid: wifi.ssid.clone(),
                    signal: wifi.signal,
                    active: true,
                    ..WifiNetwork::default()
                },
            );
            networks.truncate(12);
        }
    }
    Snapshot {
        compact_ready: true,
        detailed_ready: open,
        wifi,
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
        airplane: airplane_mode(),
        auto_rotate: open
            .then(|| {
                gsetting_bool(
                    "org.gnome.settings-daemon.peripherals.touchscreen",
                    "orientation-lock",
                )
                .map(|v| !v)
            })
            .flatten(),
        networks,
        devices: if open { devices() } else { Vec::new() },
        wifi_connecting: None,
    }
}

fn gsetting_bool(schema: &str, key: &str) -> Option<bool> {
    match output("gsettings", &["get", schema, key])?.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn airplane_mode() -> Option<bool> {
    let radio = nmcli_output(
        &["-t", "-f", "WIFI,WWAN", "radio", "all"],
        Duration::from_secs(2),
    )
    .ok()?;
    parse_airplane_mode(&radio)
}

fn parse_airplane_mode(radio: &str) -> Option<bool> {
    let mut found = false;
    let mut enabled = false;
    for state in radio.split([':', '\n']) {
        match state.trim() {
            "enabled" => {
                found = true;
                enabled = true;
            }
            "disabled" => found = true,
            _ => {}
        }
    }
    found.then_some(!enabled)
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
    if let Some((_, level, max)) = backlight() {
        return Some(((level * 100 + max / 2) / max).min(100) as u8);
    }
    if let Some(level) = gnome_brightness() {
        return Some(level);
    }
    (!has_backlight())
        .then(xrandr_brightness)
        .flatten()
        .map(|(_, level)| level)
}

fn has_backlight() -> bool {
    fs::read_dir("/sys/class/backlight")
        .ok()
        .is_some_and(|mut entries| entries.next().is_some())
}

fn backlight() -> Option<(PathBuf, u64, u64)> {
    fs::read_dir("/sys/class/backlight")
        .ok()?
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            let max = fs::read_to_string(path.join("max_brightness"))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()?;
            let level = fs::read_to_string(path.join("brightness"))
                .ok()?
                .trim()
                .parse::<u64>()
                .ok()?;
            (max > 0).then_some((path, level, max))
        })
}

fn gnome_brightness() -> Option<u8> {
    let reply = output(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.gnome.SettingsDaemon.Power",
            "--object-path",
            "/org/gnome/SettingsDaemon/Power",
            "--method",
            "org.freedesktop.DBus.Properties.Get",
            "org.gnome.SettingsDaemon.Power.Screen",
            "Brightness",
        ],
    )?;
    let value = reply
        .split("int32 ")
        .nth(1)?
        .split(|c: char| !c.is_ascii_digit() && c != '-')
        .next()?
        .parse::<i32>()
        .ok()?;
    (0..=100).contains(&value).then_some(value as u8)
}

fn parse_xrandr_brightness(reply: &str) -> Option<(String, u8)> {
    let mut active = None;
    for line in reply.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            active = (parts.next() == Some("connected")
                && parts.any(|part| {
                    part.split_once('x').is_some_and(|(width, rest)| {
                        width.parse::<u32>().is_ok() && rest.split('+').count() >= 3
                    })
                }))
            .then(|| name.to_owned());
        } else if let (Some(name), Some(value)) =
            (active.as_ref(), line.trim().strip_prefix("Brightness:"))
        {
            let level = value.trim().parse::<f32>().ok()?;
            return Some((name.clone(), (level.clamp(0.1, 1.0) * 100.0).round() as u8));
        }
    }
    None
}

fn xrandr_brightness() -> Option<(String, u8)> {
    parse_xrandr_brightness(&output("xrandr", &["--verbose"])?)
}

fn set_brightness(level: u8, allow_auth: bool) -> bool {
    let level = level.min(100);
    if let Some((path, _, max)) = backlight() {
        let raw = ((level as u64 * max + 50) / 100).max(1);
        if fs::write(path.join("brightness"), raw.to_string()).is_ok() {
            return true;
        }
        let value = format!("{level}%");
        if let Some(device) = path.file_name().and_then(|name| name.to_str()) {
            if output("brightnessctl", &["-d", device, "set", &value]).is_some() {
                return true;
            }
        }
        if output("light", &["-S", &level.to_string()]).is_some() {
            return true;
        }
    }
    let variant = format!("<int32 {level}>");
    if output(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.gnome.SettingsDaemon.Power",
            "--object-path",
            "/org/gnome/SettingsDaemon/Power",
            "--method",
            "org.freedesktop.DBus.Properties.Set",
            "org.gnome.SettingsDaemon.Power.Screen",
            "Brightness",
            &variant,
        ],
    )
    .is_some()
    {
        return true;
    }
    if allow_auth {
        if let Some((path, _, max)) = backlight() {
            let raw = ((level as u64 * max + 50) / 100).max(1).to_string();
            if let Ok(mut child) = Command::new("pkexec")
                .arg("/usr/bin/tee")
                .arg(path.join("brightness"))
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(raw.as_bytes());
                }
                if child.wait().is_ok_and(|status| status.success()) {
                    return true;
                }
            }
        }
    }
    if !has_backlight() {
        if let Some((output_name, _)) = xrandr_brightness() {
            return output(
                "xrandr",
                &[
                    "--output",
                    &output_name,
                    "--brightness",
                    &format!("{:.3}", (level as f32 / 100.0).clamp(0.1, 1.0)),
                ],
            )
            .is_some();
        }
    }
    false
}

fn keyboard() -> Option<KeyboardStatus> {
    keyboard_sysfs().or_else(keyboard_upower)
}

fn keyboard_sysfs() -> Option<KeyboardStatus> {
    fs::read_dir("/sys/class/leds")
        .ok()?
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .contains("kbd_backlight")
        })
        .find_map(|entry| {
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
            (max > 0).then_some(KeyboardStatus {
                device,
                level: level.min(max),
                max,
            })
        })
}

fn upower_keyboard_call(method: &str, args: &[&str]) -> Result<String, String> {
    let mut command = vec![
        "call",
        "--system",
        "--dest",
        "org.freedesktop.UPower",
        "--object-path",
        "/org/freedesktop/UPower/KbdBacklight",
        "--method",
        method,
    ];
    command.extend_from_slice(args);
    bounded_output("gdbus", &command, Duration::from_secs(3))
}

fn upower_keyboard_value(method: &str) -> Option<u8> {
    let reply = upower_keyboard_call(method, &[]).ok()?;
    let value = reply
        .trim()
        .trim_start_matches('(')
        .trim_start_matches("uint32 ")
        .split(|ch: char| !ch.is_ascii_digit())
        .next()?
        .parse::<u16>()
        .ok()?;
    u8::try_from(value).ok()
}

fn keyboard_upower() -> Option<KeyboardStatus> {
    let max = upower_keyboard_value("org.freedesktop.UPower.KbdBacklight.GetMaxBrightness")?;
    let level = upower_keyboard_value("org.freedesktop.UPower.KbdBacklight.GetBrightness")?;
    (max > 0).then_some(KeyboardStatus {
        device: ":upower:".to_owned(),
        level: level.min(max),
        max,
    })
}

fn set_keyboard(device: &str, level: u8) -> Result<(), String> {
    let sysfs = keyboard_sysfs();
    let upower_status = (device == ":upower:").then(keyboard_upower).flatten();
    let max = if device == ":upower:" {
        upower_status.as_ref().map(|status| status.max)
    } else {
        sysfs
            .as_ref()
            .filter(|status| status.device == device)
            .map(|status| status.max)
    }
    .ok_or("device unavailable")?;
    let level = level.min(max);
    let mut write_errors = Vec::new();
    if device != ":upower:" {
        let path = PathBuf::from("/sys/class/leds")
            .join(device)
            .join("brightness");
        match fs::write(&path, level.to_string()) {
            Ok(()) => return Ok(()),
            Err(error) => write_errors.push(format!("sysfs: {error}")),
        }
        let device_arg = format!("--device={device}");
        match bounded_output(
            "brightnessctl",
            &[&device_arg, "set", &level.to_string()],
            Duration::from_secs(3),
        ) {
            Ok(_) => return Ok(()),
            Err(error) => write_errors.push(format!("brightnessctl: {error}")),
        }
    }
    let upower = upower_status.or_else(keyboard_upower).ok_or_else(|| {
        if write_errors.is_empty() {
            "UPower keyboard unavailable".to_owned()
        } else {
            format!("{}; UPower keyboard unavailable", write_errors.join("; "))
        }
    })?;
    let converted =
        ((level as u16 * upower.max as u16 + max as u16 / 2) / max as u16).min(upower.max as u16);
    upower_keyboard_call(
        "org.freedesktop.UPower.KbdBacklight.SetBrightness",
        &[&converted.to_string()],
    )
    .map(|_| ())
    .map_err(|error| format!("write failed: {error}"))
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
    parse_networks(&text)
}

fn parse_networks(text: &str) -> Vec<WifiNetwork> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let fields = split_nmcli(line);
        if fields.len() < 4 || fields[0].is_empty() {
            continue;
        }
        let network = WifiNetwork {
            ssid: fields[0].clone(),
            signal: fields[1].parse::<u8>().unwrap_or(0).min(100),
            security: fields[2].clone(),
            active: fields[3] == "yes",
        };
        if let Some(previous) = rows
            .iter_mut()
            .find(|row: &&mut WifiNetwork| row.ssid == network.ssid)
        {
            if network.active || !previous.active && network.signal > previous.signal {
                *previous = network;
            }
        } else {
            rows.push(network);
        }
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

fn launch(program: &str, args: &[&str]) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut child = command.spawn()?;
    let name = program.to_owned();
    thread::spawn(move || match child.wait() {
        Ok(status) if !status.success() => {
            eprintln!("khoai-bar: {name} exited with {status}");
        }
        Err(error) => eprintln!("khoai-bar: {name} wait failed: {error}"),
        _ => {}
    });
    Ok(())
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
            if percent > 0 && output("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "0"]).is_none()
            {
                let _ = output("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "0"]);
            }
        }
        Request::ToggleBluetooth(_) => {}
        Request::ToggleMute => {
            if output("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]).is_none() {
                let _ = output("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"]);
            }
        }
        Request::AdjustVolume(delta) => {
            let current = volume().percent.min(100) as i16;
            let target = (current + delta as i16).clamp(0, 100) as u8;
            handle(Request::SetVolume(target));
        }
        Request::SetBrightness(level) => {
            let _ = set_brightness(level, false);
        }
        Request::CommitBrightness(level) => {
            let _ = set_brightness(level, true);
        }
        Request::SetKeyboard { .. } => unreachable!("keyboard request handled by worker loop"),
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
            if let Err(error) = nmcli_output(
                &["radio", "all", if on { "off" } else { "on" }],
                Duration::from_secs(3),
            ) {
                eprintln!("khoai-bar: Airplane Mode change failed: {error}");
            }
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
        Request::ConnectWifi(_) => unreachable!("Wi-Fi request handled by worker loop"),
        Request::ScanWifi => {
            if let Err(error) = nmcli_output(&["dev", "wifi", "rescan"], Duration::from_secs(3)) {
                eprintln!("khoai-bar: Wi-Fi scan failed: {error}");
            }
        }
        Request::ToggleDevice { address, connected } => {
            let _ = output(
                "bluetoothctl",
                &[if connected { "disconnect" } else { "connect" }, &address],
            );
        }
        Request::LaunchScreenshot => match launch("gnome-screenshot", &["-i"]) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                if let Err(error) = launch(
                    "gdbus",
                    &[
                        "call",
                        "--session",
                        "--dest",
                        "org.freedesktop.portal.Desktop",
                        "--object-path",
                        "/org/freedesktop/portal/desktop",
                        "--method",
                        "org.freedesktop.portal.Screenshot.Screenshot",
                        "",
                        "{'interactive': <true>}",
                    ],
                ) {
                    eprintln!("khoai-bar: screenshot launch failed: {error}");
                }
            }
            Err(error) => eprintln!("khoai-bar: screenshot launch failed: {error}"),
        },
        Request::LaunchSettings => {
            let _ = launch("gnome-control-center", &[]);
        }
        Request::LaunchSettingsPanel(panel) => {
            if ["wifi", "bluetooth", "power"].contains(&panel) {
                let _ = launch("gnome-control-center", &[panel]);
            }
        }
        Request::LockSession => {
            if launch("loginctl", &["lock-session"]).is_err() {
                let _ = launch("gnome-screensaver-command", &["-l"]);
            }
        }
        Request::PowerMenu => {
            let _ = launch("gnome-session-quit", &["--power-off"]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        bluetooth_soft_blocked, bounded_output, parse_airplane_mode, parse_networks,
        parse_xrandr_brightness,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn subprocess_timeout_kills_stalled_command() {
        let started = Instant::now();
        let result = bounded_output("sleep", &["2"], Duration::from_millis(100));
        assert_eq!(result.unwrap_err(), "timed out");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn active_network_wins_when_access_points_share_an_ssid() {
        let networks = parse_networks("Cafe:80:WPA2:no\nCafe:45:WPA2:yes\n");
        assert_eq!(networks.len(), 1);
        assert!(networks[0].active);
        assert_eq!(networks[0].signal, 45);
    }

    #[test]
    fn detects_bluetooth_soft_block_without_matching_hard_block() {
        assert!(bluetooth_soft_blocked(
            "0: hci0: Bluetooth\n    Soft blocked: yes\n    Hard blocked: no\n"
        ));
        assert!(!bluetooth_soft_blocked(
            "0: hci0: Bluetooth\n    Soft blocked: no\n    Hard blocked: yes\n"
        ));
    }

    #[test]
    fn airplane_mode_tracks_both_nmcli_radio_states() {
        assert_eq!(parse_airplane_mode("disabled:disabled\n"), Some(true));
        assert_eq!(parse_airplane_mode("disabled:enabled\n"), Some(false));
        assert_eq!(parse_airplane_mode("enabled:disabled\n"), Some(false));
        assert_eq!(parse_airplane_mode("disabled:missing\n"), Some(true));
        assert_eq!(parse_airplane_mode("unknown:missing\n"), None);
    }

    #[test]
    fn finds_active_output_at_nonzero_origin() {
        let report = "Screen 0: minimum 8 x 8\nHDMI-1 connected 1920x1080+1920+1080\n\tBrightness: 0.72\nDP-1 disconnected\n\tBrightness: 1.0\n";
        assert_eq!(parse_xrandr_brightness(report), Some(("HDMI-1".into(), 72)));
    }
}
