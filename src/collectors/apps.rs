use crate::platform::x11::AppWindow;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use x11rb::protocol::xproto::Window;

#[derive(Clone, Debug)]
pub struct App {
    pub id: String,
    pub name: String,
    pub icon: Option<PathBuf>,
    pub windows: Vec<Window>,
    pub active: bool,
    pub pinned: bool,
}

pub struct LauncherApp {
    pub app: App,
    pub keywords: String,
    pub path: PathBuf,
}

#[derive(Clone)]
struct DesktopEntry {
    path: PathBuf,
    id: String,
    name: String,
    icon: String,
    exec: String,
    wm_class: String,
    keywords: String,
    show_in_launcher: bool,
}

pub struct Catalog {
    entries: Vec<DesktopEntry>,
    icons: HashMap<String, PathBuf>,
    favorites: Vec<String>,
}

impl Catalog {
    pub fn load() -> Self {
        let mut entries = Vec::new();
        let mut icons = HashMap::new();
        for root in data_roots() {
            visit_files(&root.join("applications"), 2, &mut |path| {
                if path.extension().is_some_and(|ext| ext == "desktop") {
                    if let Some(entry) = parse_desktop(path) {
                        if !entries
                            .iter()
                            .any(|existing: &DesktopEntry| existing.id == entry.id)
                        {
                            entries.push(entry);
                        }
                    }
                }
            });
            visit_files(&root.join("icons"), 6, &mut |path| {
                index_icon(&mut icons, path)
            });
            visit_files(&root.join("pixmaps"), 2, &mut |path| {
                index_icon(&mut icons, path)
            });
        }
        if let Some(home) = std::env::var_os("HOME") {
            visit_files(&PathBuf::from(home).join(".icons"), 6, &mut |path| {
                index_icon(&mut icons, path)
            });
        }
        Self {
            entries,
            icons,
            favorites: gnome_favorites(),
        }
    }

    pub fn apps(&self, pinned: &[String], windows: &[AppWindow]) -> Vec<App> {
        self.apps_with_favorites(pinned, true, windows)
    }

    pub fn launcher_apps(&self) -> Vec<LauncherApp> {
        let mut entries: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry.show_in_launcher)
            .collect();
        entries.sort_by_key(|entry| {
            let name = normalize_name(&entry.name);
            let command = normalize_exec_target(&entry.exec);
            (name != command, name, entry.name.len(), entry.id.clone())
        });
        let mut names = HashSet::new();
        let mut commands = HashSet::new();
        let mut apps = Vec::new();
        for entry in entries {
            let name = normalize_name(&entry.name);
            let command = normalize_exec_target(&entry.exec);
            if (!name.is_empty() && names.contains(&name))
                || (!command.is_empty() && commands.contains(&command))
            {
                continue;
            }
            if !name.is_empty() {
                names.insert(name);
            }
            if !command.is_empty() {
                commands.insert(command);
            }
            apps.push(LauncherApp {
                app: self.make_app(&entry.id, false),
                keywords: entry.keywords.clone(),
                path: entry.path.clone(),
            });
        }
        apps.sort_by_key(|item| item.app.name.to_lowercase());
        apps
    }

    pub fn apps_with_favorites(
        &self,
        pinned: &[String],
        use_favorites: bool,
        windows: &[AppWindow],
    ) -> Vec<App> {
        let pinned = if pinned.is_empty() && use_favorites {
            &self.favorites
        } else {
            pinned
        };
        let mut apps = Vec::new();
        let mut seen = HashSet::new();
        let max_pinned = 6;
        for id in pinned {
            if apps.len() >= max_pinned {
                break;
            }
            let app = self.make_app(id, true);
            let key = normalize(&app.id);
            if key.is_empty() || !seen.insert(key) {
                continue;
            }
            apps.push(app);
        }
        for window in windows {
            let entry = self.find_entry(&window.class);
            let id = entry.map_or(window.class.as_str(), |entry| entry.id.as_str());
            let key = normalize(id);
            if !seen.contains(&key) {
                seen.insert(key);
                apps.push(self.make_app(id, false));
            }
        }
        for window in windows {
            if let Some(app) = apps.iter_mut().find(|app: &&mut App| {
                normalize(&app.id) == normalize(&window.class)
                    || self
                        .find_entry(&window.class)
                        .is_some_and(|entry| entry.id == app.id)
            }) {
                app.windows.push(window.id);
                app.active |= window.active;
            }
        }
        apps
    }

    fn make_app(&self, id: &str, pinned: bool) -> App {
        let entry = self.find_entry(id);
        let icon = entry.and_then(|entry| {
            self.icon_path(&entry.icon).or_else(|| {
                let name = normalize_name(&entry.name);
                (name.contains("term") || normalize(&entry.exec).contains("term"))
                    .then(|| {
                        self.icon_path("utilities-terminal")
                            .or_else(|| self.icon_path("terminal-app"))
                    })
                    .flatten()
            })
        });
        App {
            id: entry.map_or(id.to_string(), |entry| entry.id.clone()),
            name: entry.map_or_else(|| display_name(id), |entry| entry.name.clone()),
            icon,
            windows: Vec::new(),
            active: false,
            pinned,
        }
    }

    fn find_entry(&self, id: &str) -> Option<&DesktopEntry> {
        let wanted = normalize(id);
        if let Some(entry) = self
            .entries
            .iter()
            .find(|entry| normalize(&entry.id) == wanted)
        {
            return Some(entry);
        }
        self.entries.iter().find(|entry| {
            [entry.wm_class.as_str(), entry.exec.as_str()]
                .iter()
                .any(|candidate| normalize(candidate) == wanted)
        })
    }

    fn icon_path(&self, icon: &str) -> Option<PathBuf> {
        if icon.is_empty() {
            return None;
        }
        let direct = Path::new(icon);
        if direct.is_absolute() && direct.is_file() {
            return Some(direct.to_path_buf());
        }
        self.icons.get(&normalize_icon(icon)).cloned()
    }
}

pub fn launch(app: &App) -> io::Result<()> {
    let mut command = if app.id.ends_with(".desktop") {
        let mut command = Command::new("gtk-launch");
        command.arg(&app.id);
        command
    } else {
        Command::new(&app.id)
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command.spawn().map(|_| ())
}

fn data_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("XDG_DATA_HOME") {
        roots.push(PathBuf::from(home));
    } else if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".local/share"));
    }
    let dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    roots.extend(
        dirs.split(':')
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from),
    );
    roots
}

fn visit_files(root: &Path, depth: usize, visit: &mut impl FnMut(&Path)) {
    if depth == 0 {
        return;
    }
    let Ok(items) = fs::read_dir(root) else {
        return;
    };
    for item in items.flatten() {
        let path = item.path();
        if path.is_dir() {
            visit_files(&path, depth - 1, visit);
        } else if path.is_file() {
            visit(&path);
        }
    }
}

fn parse_desktop(path: &Path) -> Option<DesktopEntry> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut name = String::new();
    let mut icon = String::new();
    let mut exec = String::new();
    let mut wm_class = String::new();
    let mut keywords = String::new();
    let mut hidden = false;
    let mut no_display = false;
    let mut application = true;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "Name" => name = value.into(),
            "Icon" => icon = value.into(),
            "Exec" => {
                exec = value
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .trim_matches('"')
                    .into()
            }
            "StartupWMClass" => wm_class = value.into(),
            "Keywords" => keywords = value.into(),
            "Hidden" if value == "true" => hidden = true,
            "NoDisplay" if value == "true" => no_display = true,
            "Type" => application = value == "Application",
            _ => {}
        }
    }
    if hidden {
        return None;
    }
    let id = path.file_name()?.to_string_lossy().into_owned();
    Some(DesktopEntry {
        path: path.to_path_buf(),
        name: if name.is_empty() {
            display_name(&id)
        } else {
            name
        },
        id,
        icon,
        exec,
        wm_class,
        keywords,
        show_in_launcher: !no_display && application,
    })
}

fn index_icon(icons: &mut HashMap<String, PathBuf>, path: &Path) {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return;
    };
    if !matches!(ext, "png" | "svg") {
        return;
    }
    let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
        return;
    };
    let key = normalize_icon(stem);
    let replace = icons
        .get(&key)
        .is_none_or(|previous| icon_score(path) > icon_score(previous));
    if replace {
        icons.insert(key, path.to_path_buf());
    }
}

fn icon_score(path: &Path) -> u16 {
    if path.extension().is_some_and(|ext| ext == "svg") {
        return 375;
    }
    let name = path.to_string_lossy();
    for (directory, score) in [
        ("512x512", 600),
        ("256x256", 550),
        ("192x192", 540),
        ("128x128", 525),
        ("96x96", 500),
        ("64x64", 450),
        ("48x48", 400),
        ("32x32", 300),
        ("24x24", 250),
    ] {
        if name.contains(directory) {
            return score;
        }
    }
    200
}

fn normalize(id: &str) -> String {
    let id = id.trim_end_matches(".desktop");
    Path::new(id)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn normalize_name(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn normalize_exec_target(exec: &str) -> String {
    let command = normalize(exec);
    if matches!(
        command.as_str(),
        "env" | "sh" | "bash" | "python" | "python3" | "flatpak" | "snap" | "gtklaunch"
    ) {
        String::new()
    } else {
        command
    }
}

fn normalize_icon(icon: &str) -> String {
    icon.trim_end_matches(".png")
        .trim_end_matches(".svg")
        .to_ascii_lowercase()
}

fn display_name(id: &str) -> String {
    id.trim_end_matches(".desktop")
        .rsplit('.')
        .next()
        .unwrap_or(id)
        .replace('-', " ")
}

fn gnome_favorites() -> Vec<String> {
    let Ok(output) = Command::new("gsettings")
        .args(["get", "org.gnome.shell", "favorite-apps"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let value = String::from_utf8_lossy(&output.stdout);
    let mut favorites = Vec::new();
    let mut quote = None;
    let mut start = 0;
    for (index, ch) in value.char_indices() {
        if let Some(open) = quote {
            if ch == open {
                favorites.push(value[start..index].to_string());
                quote = None;
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            start = index + ch.len_utf8();
        }
    }
    favorites
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launcher_filters_no_display_and_hidden_desktop_entries() {
        let path = std::env::temp_dir().join(format!(
            "khoai-launcher-{}-{}.desktop",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::write(&path, "[Desktop Entry]\nType=Application\nName=Editor\nKeywords=code;write;\nNoDisplay=true\n").unwrap();
        let entry = parse_desktop(&path).unwrap();
        assert!(!entry.show_in_launcher);
        assert_eq!(entry.keywords, "code;write;");
        fs::write(
            &path,
            "[Desktop Entry]\nType=Application\nName=Editor\nHidden=true\n",
        )
        .unwrap();
        assert!(parse_desktop(&path).is_none());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn limits_unique_pins_but_keeps_other_running_apps() {
        let pins: Vec<_> = [
            "app0", "app0", "app1", "app2", "app3", "app4", "app5", "app6", "app7",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        let catalog = Catalog {
            entries: vec![],
            icons: HashMap::new(),
            favorites: pins.clone(),
        };
        let windows = [AppWindow {
            id: 42,
            class: "app7".into(),
            title: "Running".into(),
            active: true,
        }];
        for source in [pins.as_slice(), &[]] {
            let apps = catalog.apps(source, &windows);
            assert_eq!(apps.len(), 7);
            assert_eq!(apps.iter().filter(|app| app.pinned).count(), 6);
            assert_eq!(apps[6].windows, vec![42]);
            assert!(!apps[6].pinned);
        }
    }

    #[test]
    fn icon_resolution_prefers_usable_png_then_scalable_fallback() {
        let png_48 = Path::new("/icons/48x48/apps/editor.png");
        let svg = Path::new("/icons/scalable/apps/editor.svg");
        let png_32 = Path::new("/icons/32x32/apps/editor.png");
        assert!(icon_score(png_48) > icon_score(svg));
        assert!(icon_score(svg) > icon_score(png_32));
    }

    #[test]
    fn pinned_and_running_windows_share_one_app() {
        let catalog = Catalog {
            entries: vec![DesktopEntry {
                path: PathBuf::from("org.example.Editor.desktop"),
                id: "org.example.Editor.desktop".into(),
                name: "Editor".into(),
                icon: String::new(),
                exec: "editor".into(),
                wm_class: "ExampleEditor".into(),
                keywords: String::new(),
                show_in_launcher: true,
            }],
            icons: HashMap::new(),
            favorites: Vec::new(),
        };
        let windows = vec![AppWindow {
            id: 42,
            class: "ExampleEditor".into(),
            title: "Document".into(),
            active: true,
        }];
        let apps = catalog.apps(&["editor".into()], &windows);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].windows, vec![42]);
        assert!(apps[0].active);
        assert!(apps[0].pinned);
        let temporary = catalog.apps(&[], &windows);
        assert_eq!(temporary.len(), 1);
        assert!(!temporary[0].pinned);
    }

    #[test]
    fn explicit_empty_pins_do_not_restore_favorites() {
        let catalog = Catalog {
            entries: vec![],
            icons: HashMap::new(),
            favorites: vec!["editor".into()],
        };
        assert_eq!(catalog.apps(&[], &[]).len(), 1);
        assert!(catalog.apps_with_favorites(&[], false, &[]).is_empty());
    }

    #[test]
    fn launcher_deduplicates_names_and_commands_without_changing_dock_lookup() {
        let entry = |id: &str, name: &str, exec: &str| DesktopEntry {
            path: PathBuf::from(format!("/applications/{id}")),
            id: id.into(),
            name: name.into(),
            icon: String::new(),
            exec: exec.into(),
            wm_class: String::new(),
            keywords: String::new(),
            show_in_launcher: true,
        };
        let catalog = Catalog {
            entries: vec![
                entry("zalo.desktop", "Zalo", "/opt/zalo/zalo"),
                entry("zalo-alt.desktop", "Za lo", "/opt/zalo/other"),
                entry("zalo-copy.desktop", "Messenger", "/usr/bin/zalo"),
                entry("editor.desktop", "Editor", "editor"),
            ],
            icons: HashMap::new(),
            favorites: Vec::new(),
        };
        let apps = catalog.launcher_apps();
        assert_eq!(apps.len(), 2);
        assert!(apps.iter().any(|item| item.app.name == "Zalo"));
        assert_eq!(catalog.apps(&["zalo-copy.desktop".into()], &[]).len(), 1);
    }

    #[test]
    fn terminal_entries_use_an_installed_icon_when_their_icon_is_missing() {
        let fallback = PathBuf::from("/icons/utilities-terminal.svg");
        let catalog = Catalog {
            entries: vec![DesktopEntry {
                path: PathBuf::from("/applications/uxterm.desktop"),
                id: "uxterm.desktop".into(),
                name: "UXTerm".into(),
                icon: "missing-icon".into(),
                exec: "uxterm".into(),
                wm_class: String::new(),
                keywords: String::new(),
                show_in_launcher: true,
            }],
            icons: HashMap::from([("utilities-terminal".into(), fallback.clone())]),
            favorites: Vec::new(),
        };
        assert_eq!(catalog.launcher_apps()[0].app.icon, Some(fallback));
    }
}
