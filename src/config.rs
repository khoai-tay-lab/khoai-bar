use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub appearance: Appearance,
    pub theme: Theme,
    pub behavior: Behavior,
    pub layout: Layout,
    pub modules: Modules,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme_preset: String,
    pub bg_color: String,
    pub bg_alpha: f32,
    pub text_color: String,
    pub accent_color: String,
    pub border_width: f32,
    pub border_alpha: f32,
    pub corner_radius: f32,
    pub bar_height: f32,
    pub bottom_margin: f32,
    pub island_gap: f32,
    pub edge_margin: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme_preset: "dark_glass".into(),
            bg_color: "#14141d".into(),
            bg_alpha: 0.78,
            text_color: "#cdd6f4".into(),
            accent_color: "#b4befe".into(),
            border_width: 1.0,
            border_alpha: 0.09,
            corner_radius: 28.0,
            bar_height: 56.0,
            bottom_margin: 10.0,
            island_gap: 14.0,
            edge_margin: 20.0,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub sync_gtk: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Behavior {
    pub hide_mode: String,
    pub hide_delay_ms: u64,
    pub trigger_height_px: u16,
    pub monitor: String,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            hide_mode: "manual".into(),
            hide_delay_ms: 200,
            trigger_height_px: 4,
            monitor: "primary".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            left: vec!["media".into(), "telemetry".into()],
            center: vec!["dock".into()],
            right: vec!["system_stats".into(), "clock".into()],
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Modules {
    pub launcher: Launcher,
    pub clock: Clock,
    pub system_stats: SystemStats,
    pub media: Media,
    pub battery: Battery,
    pub khoai_fish: KhoaiFish,
    pub dock: Dock,
    pub settings_button: SettingsButton,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsButton {
    pub enabled: bool,
}

impl Default for SettingsButton {
    fn default() -> Self {
        Self { enabled: false }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    pub enabled: bool,
    pub pinned: Vec<String>,
    pub use_favorites: bool,
    pub icon_size: f32,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            enabled: true,
            pinned: Vec::new(),
            use_favorites: true,
            icon_size: 40.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    pub enabled: bool,
    pub max_title_len: usize,
}

impl Default for Media {
    fn default() -> Self {
        Self {
            enabled: true,
            max_title_len: 20,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Battery {
    pub enabled: bool,
}

impl Default for Battery {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct KhoaiFish {
    pub enabled: bool,
    pub command: String,
}

impl Default for KhoaiFish {
    fn default() -> Self {
        Self {
            enabled: false,
            command: "khoai-fish".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Launcher {
    pub enabled: bool,
    pub label: String,
    pub item_order: Vec<String>,
    pub item_pages: Vec<Vec<String>>,
    pub folder_order: HashMap<String, Vec<String>>,
    pub memberships: HashMap<String, String>,
    pub folder_names: HashMap<String, String>,
}

impl Default for Launcher {
    fn default() -> Self {
        Self {
            enabled: false,
            label: "Khoai".into(),
            item_order: Vec::new(),
            item_pages: Vec::new(),
            folder_order: HashMap::new(),
            memberships: HashMap::new(),
            folder_names: HashMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Clock {
    pub enabled: bool,
    pub format: String,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            enabled: true,
            format: "%H:%M".into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemStats {
    pub enabled: bool,
    pub show_cpu: bool,
    pub show_ram: bool,
    pub show_sparkline: bool,
    pub show_ram_ring: bool,
    pub refresh_interval_ms: u64,
}

impl Default for SystemStats {
    fn default() -> Self {
        Self {
            enabled: true,
            show_cpu: true,
            show_ram: true,
            show_sparkline: true,
            show_ram_ring: true,
            refresh_interval_ms: 1000,
        }
    }
}

pub struct ConfigStore {
    path: PathBuf,
    modified: Option<SystemTime>,
    pub current: Config,
}

impl ConfigStore {
    pub fn open(reset_ui: bool) -> io::Result<Self> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
        Self::at_path(home.join(".config/khoai-bar/config.toml"), reset_ui)
    }

    fn at_path(path: PathBuf, reset_ui: bool) -> io::Result<Self> {
        let current = if path.exists() {
            read_config(&path)
        } else {
            Config::default()
        };
        let mut store = Self {
            path,
            modified: None,
            current,
        };
        if reset_ui {
            store.current.appearance = Appearance::default();
            store.current.behavior = Behavior::default();
            store.save()?;
        } else if !store.path.exists() {
            store.save()?;
        }
        store.modified = modified(&store.path);
        Ok(store)
    }

    pub fn poll(&mut self) -> bool {
        let next = modified(&self.path);
        if next == self.modified {
            return false;
        }
        self.modified = next;
        self.current = read_config(&self.path);
        true
    }

    pub fn save(&mut self) -> io::Result<()> {
        self.current.sanitize();
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = toml::to_string_pretty(&self.current)
            .map_err(|error| io::Error::other(error.to_string()))?;
        fs::write(&self.path, serialized)?;
        self.modified = modified(&self.path);
        Ok(())
    }

    pub fn reload(&mut self) {
        self.current = read_config(&self.path);
        self.modified = modified(&self.path);
    }
}

fn modified(path: &PathBuf) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

fn read_config(path: &PathBuf) -> Config {
    match fs::read_to_string(path).and_then(|contents| {
        toml::from_str::<Config>(&contents)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }) {
        Ok(mut config) => {
            config.sanitize();
            config
        }
        Err(error) => {
            let message = error.to_string();
            let summary = message.lines().next().unwrap_or("invalid configuration");
            eprintln!("khoai-bar: config warning: {summary}; using defaults");
            Config::default()
        }
    }
}

impl Config {
    pub fn sanitize(&mut self) {
        if !matches!(
            self.appearance.theme_preset.as_str(),
            "dark_glass" | "light_glass" | "custom"
        ) {
            self.appearance.theme_preset = "custom".into();
        }
        let defaults = Appearance::default();
        let a = &mut self.appearance;
        for (value, fallback, min, max) in [
            (&mut a.bg_alpha, defaults.bg_alpha, 0.05, 1.0),
            (&mut a.border_width, defaults.border_width, 0.0, 8.0),
            (&mut a.border_alpha, defaults.border_alpha, 0.0, 1.0),
            (&mut a.corner_radius, defaults.corner_radius, 0.0, 40.0),
            (&mut a.bar_height, defaults.bar_height, 24.0, 100.0),
            (&mut a.bottom_margin, defaults.bottom_margin, 0.0, 40.0),
            (&mut a.island_gap, defaults.island_gap, 0.0, 60.0),
            (&mut a.edge_margin, defaults.edge_margin, 0.0, 60.0),
        ] {
            if !value.is_finite() {
                *value = fallback;
            } else {
                *value = value.clamp(min, max);
            }
        }
        if !matches!(
            self.behavior.hide_mode.as_str(),
            "always" | "autohide" | "smart" | "manual"
        ) {
            self.behavior.hide_mode = "manual".into();
        }
        self.behavior.trigger_height_px = self.behavior.trigger_height_px.clamp(1, 24);
        self.modules.system_stats.refresh_interval_ms = self
            .modules
            .system_stats
            .refresh_interval_ms
            .clamp(250, 60_000);
        self.modules.media.max_title_len = self.modules.media.max_title_len.clamp(4, 20);
        if !self.modules.dock.icon_size.is_finite() {
            self.modules.dock.icon_size = Dock::default().icon_size;
        }
        self.modules.dock.icon_size = self.modules.dock.icon_size.clamp(16.0, 40.0);
        if self.modules.khoai_fish.command.trim().is_empty() {
            self.modules.khoai_fish.command = KhoaiFish::default().command;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn test_path() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "khoai-bar-{}-{unique}/config.toml",
            std::process::id()
        ))
    }

    #[test]
    fn creates_defaults_and_recovers_from_invalid_toml() {
        let path = test_path();
        let store = ConfigStore::at_path(path.clone(), false).unwrap();
        assert!(path.exists());
        assert_eq!(store.current.behavior.hide_mode, "manual");
        fs::write(&path, "[appearance\nbroken").unwrap();
        let recovered = ConfigStore::at_path(path.clone(), false).unwrap();
        assert_eq!(recovered.current.appearance.bg_alpha, 0.78);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn reset_ui_preserves_layout_and_module_preferences() {
        let path = test_path();
        let mut custom = Config::default();
        custom.appearance.bg_alpha = 0.01;
        custom.behavior.hide_mode = "autohide".into();
        custom.layout.left = vec!["clock".into()];
        custom.modules.launcher.enabled = false;
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, toml::to_string(&custom).unwrap()).unwrap();
        let reset = ConfigStore::at_path(path.clone(), true).unwrap();
        assert_eq!(reset.current.appearance.bg_alpha, 0.78);
        assert_eq!(reset.current.behavior.hide_mode, "manual");
        assert_eq!(reset.current.layout.left, vec!["clock"]);
        assert!(!reset.current.modules.launcher.enabled);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn older_config_uses_current_defaults() {
        let old = r##"
[appearance]
bg_color = "#123456"
[modules.system_stats]
enabled = true
"##;
        let config: Config = toml::from_str(old).unwrap();
        assert_eq!(config.appearance.theme_preset, "dark_glass");
        assert_eq!(config.appearance.bg_color, "#123456");
        assert_eq!(config.appearance.bar_height, 56.0);
        assert_eq!(config.appearance.corner_radius, 28.0);
        assert_eq!(config.appearance.bottom_margin, 10.0);
        assert_eq!(config.appearance.island_gap, 14.0);
        assert!(!config.theme.sync_gtk);
        assert!(config.modules.system_stats.show_sparkline);
        assert!(config.modules.system_stats.show_ram_ring);
        assert!(config.modules.media.enabled);
        assert_eq!(config.modules.media.max_title_len, 20);
        assert!(config.modules.battery.enabled);
        assert!(!config.modules.khoai_fish.enabled);
        assert_eq!(config.modules.khoai_fish.command, "khoai-fish");
        assert!(config.modules.dock.enabled);
        assert!(config.modules.dock.pinned.is_empty());
        assert_eq!(config.modules.dock.icon_size, 40.0);
        assert!(!config.modules.settings_button.enabled);
    }

    #[test]
    fn launcher_layout_survives_save_and_reload() {
        let path = test_path();
        let mut store = ConfigStore::at_path(path.clone(), false).unwrap();
        let launcher = &mut store.current.modules.launcher;
        launcher.item_order = vec!["folder:Utilities".into(), "app:editor.desktop".into()];
        launcher.item_pages = vec![
            vec!["folder:Utilities".into()],
            vec!["app:editor.desktop".into()],
        ];
        launcher
            .memberships
            .insert("editor.desktop".into(), "Utilities".into());
        launcher
            .folder_order
            .insert("Utilities".into(), vec!["editor.desktop".into()]);
        launcher
            .folder_names
            .insert("Utilities".into(), "Tools".into());
        store.save().unwrap();
        let reloaded = ConfigStore::at_path(path.clone(), false).unwrap();
        let launcher = &reloaded.current.modules.launcher;
        assert_eq!(launcher.item_order[0], "folder:Utilities");
        assert_eq!(launcher.item_pages[1], ["app:editor.desktop"]);
        assert_eq!(launcher.memberships["editor.desktop"], "Utilities");
        assert_eq!(launcher.folder_order["Utilities"], ["editor.desktop"]);
        assert_eq!(launcher.folder_names["Utilities"], "Tools");
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
