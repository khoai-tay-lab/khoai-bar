use crate::collectors::apps::{self, Catalog};
use crate::config::Launcher;
use egui::ColorImage;
use resvg::{tiny_skia, usvg};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};

pub struct Item {
    pub app: apps::App,
    pub path: PathBuf,
    pub keywords: String,
    pub categories: String,
    pub desktop_ids: Vec<String>,
    pub image: Option<ColorImage>,
    pub order: Option<usize>,
}

#[derive(Clone)]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub apps: Vec<usize>,
    pub order: Option<usize>,
}

pub struct Snapshot {
    pub items: Vec<Item>,
    pub folders: Vec<Folder>,
}

pub fn apply_preferences(items: &[Item], folders: &mut [Folder], prefs: &Launcher) {
    for folder in folders.iter_mut() {
        if let Some(name) = prefs
            .folder_names
            .get(&folder.id)
            .filter(|name| !name.trim().is_empty())
        {
            folder.name = name.clone();
        }
        folder
            .apps
            .retain(|index| !prefs.memberships.contains_key(&items[*index].app.id));
    }
    for (index, item) in items.iter().enumerate() {
        if let Some(folder_id) = prefs.memberships.get(&item.app.id) {
            if let Some(folder) = folders.iter_mut().find(|folder| &folder.id == folder_id) {
                folder.apps.push(index);
            }
        }
    }
    for folder in folders {
        if let Some(order) = prefs.folder_order.get(&folder.id) {
            folder.apps.sort_by_key(|index| {
                order
                    .iter()
                    .position(|id| id == &items[*index].app.id)
                    .unwrap_or(usize::MAX)
            });
        }
    }
}

pub fn spawn() -> Receiver<Snapshot> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let layout = gsettings_get("org.gnome.shell", "app-picker-layout")
            .and_then(|value| parse_app_picker_layout(&value));
        let items: Vec<Item> = Catalog::load()
            .launcher_apps()
            .into_iter()
            .map(|entry| Item {
                image: decode_item_icon(&entry.app),
                order: layout.as_ref().and_then(|order| {
                    entry
                        .desktop_ids
                        .iter()
                        .find_map(|id| order.get(id).copied())
                }),
                app: entry.app,
                path: entry.path,
                keywords: entry.keywords,
                categories: entry.categories,
                desktop_ids: entry.desktop_ids,
            })
            .collect();
        let folders = read_folders(&items, layout.as_ref());
        let _ = sender.send(Snapshot { items, folders });
    });
    receiver
}

fn read_folders(items: &[Item], layout: Option<&HashMap<String, usize>>) -> Vec<Folder> {
    let Some(children) = gsettings_get("org.gnome.desktop.app-folders", "folder-children") else {
        return Vec::new();
    };
    let mut folders = Vec::new();
    let mut claimed = HashSet::new();
    for id in quoted_strings(&children) {
        if id.is_empty()
            || !id.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
            })
        {
            continue;
        }
        let schema = format!(
            "org.gnome.desktop.app-folders.folder:/org/gnome/desktop/app-folders/folders/{id}/"
        );
        let explicit = gsettings_get(&schema, "apps")
            .map(|value| quoted_strings(&value))
            .unwrap_or_default();
        let categories = gsettings_get(&schema, "categories")
            .map(|value| quoted_strings(&value))
            .unwrap_or_default();
        let excluded = gsettings_get(&schema, "excluded-apps")
            .map(|value| quoted_strings(&value))
            .unwrap_or_default();
        let apps = folder_apps(items, &explicit, &categories, &excluded, &mut claimed);
        if apps.is_empty() {
            continue;
        }
        let name = gsettings_get(&schema, "name")
            .and_then(|value| quoted_strings(&value).into_iter().next())
            .filter(|name| !name.is_empty() && !name.ends_with(".directory"))
            .unwrap_or_else(|| id.clone());
        let order = layout.and_then(|layout| layout.get(&id).copied());
        folders.push(Folder {
            id,
            name,
            apps,
            order,
        });
    }
    folders
}

fn folder_apps(
    items: &[Item],
    explicit: &[String],
    categories: &[String],
    excluded: &[String],
    claimed: &mut HashSet<usize>,
) -> Vec<usize> {
    let excluded: HashSet<&str> = excluded.iter().map(String::as_str).collect();
    let categories: HashSet<&str> = categories.iter().map(String::as_str).collect();
    let mut apps = Vec::new();
    for id in explicit {
        if excluded.contains(id.as_str()) {
            continue;
        }
        if let Some(index) = items
            .iter()
            .position(|item| item.desktop_ids.iter().any(|desktop_id| desktop_id == id))
        {
            if !items[index]
                .desktop_ids
                .iter()
                .any(|id| excluded.contains(id.as_str()))
                && claimed.insert(index)
            {
                apps.push(index);
            }
        }
    }
    if !categories.is_empty() {
        for (index, item) in items.iter().enumerate() {
            if item
                .desktop_ids
                .iter()
                .any(|id| excluded.contains(id.as_str()))
            {
                continue;
            }
            if item
                .categories
                .split(';')
                .any(|category| categories.contains(category.trim()))
                && claimed.insert(index)
            {
                apps.push(index);
            }
        }
    }
    apps
}

fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let output = Command::new("gsettings")
        .args(["get", schema, key])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn quoted_strings(value: &str) -> Vec<String> {
    let mut strings = Vec::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\'' && ch != '"' {
            continue;
        }
        let quote = ch;
        let mut text = String::new();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(escaped) = chars.next() {
                    text.push(escaped);
                }
            } else if ch == quote {
                strings.push(text);
                break;
            } else {
                text.push(ch);
            }
        }
    }
    strings
}

fn parse_app_picker_layout(value: &str) -> Option<HashMap<String, usize>> {
    let mut parser = LayoutParser {
        bytes: value.as_bytes(),
        at: 0,
    };
    parser.take(b'[')?;
    let mut order = HashMap::new();
    let mut page = 0usize;
    while !parser.next_is(b']') {
        parser.take(b'{')?;
        while !parser.next_is(b'}') {
            let id = parser.quoted()?;
            parser.take(b':')?;
            parser.take(b'<')?;
            parser.take(b'{')?;
            (parser.quoted()? == "position").then_some(())?;
            parser.take(b':')?;
            parser.take(b'<')?;
            let position = parser.number()?;
            parser.take(b'>')?;
            parser.take(b'}')?;
            parser.take(b'>')?;
            let rank = page.checked_mul(24)?.checked_add(position)?;
            order.insert(id, rank);
            if !parser.next_is(b'}') {
                parser.take(b',')?;
            }
        }
        parser.take(b'}')?;
        page += 1;
        if !parser.next_is(b']') {
            parser.take(b',')?;
        }
    }
    parser.take(b']')?;
    parser.skip_space();
    (parser.at == parser.bytes.len() && !order.is_empty()).then_some(order)
}

struct LayoutParser<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl LayoutParser<'_> {
    fn skip_space(&mut self) {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn next_is(&mut self, expected: u8) -> bool {
        self.skip_space();
        self.bytes.get(self.at) == Some(&expected)
    }

    fn take(&mut self, expected: u8) -> Option<()> {
        self.next_is(expected).then(|| self.at += 1)
    }

    fn quoted(&mut self) -> Option<String> {
        self.skip_space();
        let quote = *self.bytes.get(self.at)?;
        (quote == b'\'' || quote == b'"').then_some(())?;
        self.at += 1;
        let mut value = Vec::new();
        while let Some(&byte) = self.bytes.get(self.at) {
            self.at += 1;
            if byte == quote {
                return String::from_utf8(value).ok();
            }
            if byte == b'\\' {
                value.push(*self.bytes.get(self.at)?);
                self.at += 1;
            } else {
                value.push(byte);
            }
        }
        None
    }

    fn number(&mut self) -> Option<usize> {
        self.skip_space();
        let start = self.at;
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        std::str::from_utf8(self.bytes.get(start..self.at)?)
            .ok()?
            .parse()
            .ok()
    }
}

fn decode_item_icon(app: &apps::App) -> Option<ColorImage> {
    let xterm = matches!(app.name.as_str(), "UXTerm" | "XTerm");
    if xterm {
        if let Some(image) = decode_icon(Path::new(
            "/usr/share/icons/hicolor/scalable/apps/xterm.svg",
        )) {
            return Some(image);
        }
    }
    let image = app.icon.as_deref().and_then(decode_icon);
    if image
        .as_ref()
        .is_some_and(|image| image.pixels.iter().any(|pixel| pixel.a() != 0))
    {
        return image;
    }
    if xterm || app.name.to_lowercase().contains("term") {
        for path in [
            "/usr/share/icons/HighContrast/scalable/apps/utilities-terminal.svg",
            "/usr/share/icons/Humanity/apps/128/utilities-terminal.svg",
            "/usr/share/icons/hicolor/scalable/apps/xterm.svg",
        ] {
            if let Some(image) = decode_icon(Path::new(path)) {
                return Some(image);
            }
        }
    }
    None
}

fn decode_icon(path: &Path) -> Option<ColorImage> {
    let bytes = fs::read(path).ok()?;
    if path.extension().is_some_and(|ext| ext == "svg") {
        let tree = usvg::Tree::from_data(&bytes, &usvg::Options::default()).ok()?;
        let mut pixmap = tiny_skia::Pixmap::new(64, 64)?;
        let fit = 64.0 / tree.size().width().max(tree.size().height());
        let offset_x = (64.0 - tree.size().width() * fit) / 2.0;
        let offset_y = (64.0 - tree.size().height() * fit) / 2.0;
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(fit, fit).post_translate(offset_x, offset_y),
            &mut pixmap.as_mut(),
        );
        return Some(ColorImage::from_rgba_premultiplied([64, 64], pixmap.data()));
    }
    let source = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let resized = image::imageops::thumbnail(&source, 64, 64);
    Some(ColorImage::from_rgba_unmultiplied(
        [resized.width() as usize, resized.height() as usize],
        resized.as_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        apply_preferences, apps, decode_icon, folder_apps, parse_app_picker_layout, quoted_strings,
        Folder, Item,
    };
    use crate::config::Launcher;
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    #[test]
    fn custom_membership_updates_folder_preview_order() {
        let item = |id: &str| Item {
            app: apps::App {
                id: id.into(),
                name: id.into(),
                icon: None,
                windows: Vec::new(),
                active: false,
                pinned: false,
            },
            path: PathBuf::from(id),
            keywords: String::new(),
            categories: String::new(),
            desktop_ids: vec![id.into()],
            image: None,
            order: None,
        };
        let items = [item("first.desktop"), item("second.desktop")];
        let mut folders = [Folder {
            id: "Utilities".into(),
            name: "Utilities".into(),
            apps: vec![0],
            order: None,
        }];
        let mut prefs = Launcher::default();
        prefs
            .memberships
            .insert("second.desktop".into(), "Utilities".into());
        prefs
            .folder_names
            .insert("Utilities".into(), "Tools".into());
        prefs.folder_order.insert(
            "Utilities".into(),
            vec!["second.desktop".into(), "first.desktop".into()],
        );
        apply_preferences(&items, &mut folders, &prefs);
        assert_eq!(folders[0].name, "Tools");
        assert_eq!(folders[0].apps, [1, 0]);
    }

    #[test]
    fn folder_membership_uses_categories_exclusions_and_desktop_aliases() {
        let item = |id: &str, name: &str, categories: &str, aliases: &[&str]| Item {
            app: apps::App {
                id: id.into(),
                name: name.into(),
                icon: None,
                windows: Vec::new(),
                active: false,
                pinned: false,
            },
            path: PathBuf::from(id),
            keywords: String::new(),
            categories: categories.into(),
            desktop_ids: std::iter::once(id)
                .chain(aliases.iter().copied())
                .map(str::to_owned)
                .collect(),
            image: None,
            order: None,
        };
        let items = [
            item(
                "org.gnome.Characters.desktop",
                "Characters",
                "Utility;X-GNOME-Utilities;",
                &[],
            ),
            item("org.gnome.Logs.desktop", "Logs", "X-GNOME-Utilities;", &[]),
            item(
                "org.gnome.font-viewer.desktop",
                "Fonts",
                "GTK;X-GNOME-Utilities;",
                &[],
            ),
            item("htop.desktop", "Htop", "System;", &[]),
            item(
                "new-name.desktop",
                "Renamed",
                "Utility;",
                &["old-name.desktop"],
            ),
        ];
        let mut claimed = HashSet::new();
        let utilities = folder_apps(
            &items,
            &["htop.desktop".into(), "old-name.desktop".into()],
            &["X-GNOME-Utilities".into()],
            &["org.gnome.Logs.desktop".into()],
            &mut claimed,
        );
        assert_eq!(utilities, [3, 4, 0, 2]);
        assert_eq!(
            folder_apps(
                &items,
                &[],
                &["X-GNOME-Utilities".into()],
                &[],
                &mut claimed,
            ),
            [1]
        );
    }

    #[test]
    fn parses_gsettings_string_arrays_and_escaped_names() {
        assert_eq!(
            quoted_strings("['Utilities', 'John\\'s Apps', \"Tools\"]"),
            ["Utilities", "John's Apps", "Tools"]
        );
        assert!(quoted_strings("@as []").is_empty());
    }

    #[test]
    fn parses_gnome_page_and_folder_positions() {
        let layout = "[{'org.gnome.Terminal.desktop': <{'position': <1>}>, 'Utilities': <{'position': <0>}>}, {'debian-xterm.desktop': <{'position': <2>}>}]";
        let order = parse_app_picker_layout(layout).unwrap();
        assert_eq!(order["Utilities"], 0);
        assert_eq!(order["org.gnome.Terminal.desktop"], 1);
        assert_eq!(order["debian-xterm.desktop"], 26);
        assert!(parse_app_picker_layout("@aa{sv} []").is_none());
        assert!(parse_app_picker_layout("[{'app.desktop': <{}>}]").is_none());
    }

    #[test]
    fn installed_scalable_xterm_icon_renders_visible_pixels() {
        let path = Path::new("/usr/share/icons/hicolor/scalable/apps/xterm.svg");
        if path.is_file() {
            let image = decode_icon(path).unwrap();
            assert!(image.pixels.iter().any(|pixel| pixel.a() != 0));
        }
    }
}
