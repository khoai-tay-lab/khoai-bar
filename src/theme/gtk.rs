use crate::config::Appearance;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const BEGIN: &str = "/* BEGIN KHOAI-BAR THEME */";
const END: &str = "/* END KHOAI-BAR THEME */";

pub fn apply(appearance: &Appearance) -> io::Result<()> {
    for path in gtk_paths()? {
        apply_path(&path, appearance)?;
    }
    Ok(())
}

pub fn remove() -> io::Result<()> {
    for path in gtk_paths()? {
        remove_path(&path)?;
    }
    Ok(())
}

fn apply_path(path: &Path, appearance: &Appearance) -> io::Result<()> {
    let original = read_or_empty(path)?;
    let (without_block, managed) = strip_block(&original)?;
    if path.exists() && !managed {
        let backup = path.with_extension("css.bak");
        if !backup.exists() {
            fs::copy(path, backup)?;
        }
    }
    let mut updated = without_block;
    updated.push_str(BEGIN);
    updated.push('\n');
    updated.push_str(&css(appearance));
    updated.push_str(END);
    updated.push('\n');
    write(path, &updated)
}

fn remove_path(path: &Path) -> io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let original = fs::read_to_string(path)?;
    let (updated, managed) = strip_block(&original)?;
    if managed {
        write(path, &updated)?;
    }
    Ok(())
}

fn gtk_paths() -> io::Result<[PathBuf; 2]> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    Ok([
        home.join(".config/gtk-3.0/gtk.css"),
        home.join(".config/gtk-4.0/gtk.css"),
    ])
}

fn read_or_empty(path: &Path) -> io::Result<String> {
    if path.exists() {
        fs::read_to_string(path)
    } else {
        Ok(String::new())
    }
}

fn write(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension("css.khoai-bar.tmp");
    fs::write(&temp, contents)?;
    if let Ok(metadata) = fs::metadata(path) {
        fs::set_permissions(&temp, metadata.permissions())?;
    }
    fs::rename(temp, path)
}

fn strip_block(contents: &str) -> io::Result<(String, bool)> {
    match (contents.find(BEGIN), contents.find(END)) {
        (None, None) => Ok((contents.to_owned(), false)),
        (Some(start), Some(end)) if start < end => {
            if contents[end + END.len()..].contains(BEGIN)
                || contents[end + END.len()..].contains(END)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "GTK CSS has multiple khoai-bar theme blocks",
                ));
            }
            let mut after = end + END.len();
            if contents[after..].starts_with("\r\n") {
                after += 2;
            } else if contents[after..].starts_with('\n') {
                after += 1;
            }
            let mut result = String::with_capacity(contents.len());
            result.push_str(&contents[..start]);
            result.push_str(&contents[after..]);
            Ok((result, true))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "GTK CSS has an incomplete khoai-bar theme block",
        )),
    }
}

fn safe_hex(value: &str, fallback: &str) -> String {
    if value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        value.to_owned()
    } else {
        fallback.to_owned()
    }
}

fn css(appearance: &Appearance) -> String {
    let bg = safe_hex(&appearance.bg_color, "#181825");
    let text = safe_hex(&appearance.text_color, "#cdd6f4");
    let accent = safe_hex(&appearance.accent_color, "#b4befe");
    let radius = appearance.corner_radius.clamp(0.0, 40.0);
    format!(
        "@define-color khoai_bg {bg};\n\
         @define-color khoai_text {text};\n\
         @define-color khoai_accent {accent};\n\
         window, dialog, popover, menu {{ color: @khoai_text; background-color: @khoai_bg; }}\n\
         headerbar, button, entry {{ border-radius: {radius:.0}px; }}\n\
         selection, button:checked, switch:checked {{ background-color: @khoai_accent; }}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_block_preserves_user_css() {
        let source = "button { padding: 4px; }\n";
        let mut updated = source.to_owned();
        updated.push_str(BEGIN);
        updated.push_str("\nwindow { color: red; }\n");
        updated.push_str(END);
        updated.push('\n');
        let (stripped, managed) = strip_block(&updated).unwrap();
        assert!(managed);
        assert_eq!(stripped, source);
        assert!(strip_block("/* BEGIN KHOAI-BAR THEME */").is_err());
    }

    #[test]
    fn apply_and_remove_preserve_existing_css_and_backup() {
        let path = std::env::temp_dir().join(format!(
            "khoai-bar-gtk-{}-{:?}/gtk.css",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = "button { padding: 4px; }";
        fs::write(&path, original).unwrap();
        let appearance = Appearance::default();
        apply_path(&path, &appearance).unwrap();
        assert_eq!(
            fs::read_to_string(path.with_extension("css.bak")).unwrap(),
            original
        );
        apply_path(&path, &appearance).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap().matches(BEGIN).count(), 1);
        remove_path(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
