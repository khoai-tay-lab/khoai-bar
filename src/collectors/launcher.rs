use crate::collectors::apps::{self, Catalog};
use egui::ColorImage;
use resvg::{tiny_skia, usvg};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

pub struct Item {
    pub app: apps::App,
    pub path: PathBuf,
    pub keywords: String,
    pub image: Option<ColorImage>,
}

pub fn spawn() -> Receiver<Vec<Item>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let items = Catalog::load()
            .launcher_apps()
            .into_iter()
            .map(|entry| Item {
                image: entry.app.icon.as_deref().and_then(decode_icon),
                app: entry.app,
                path: entry.path,
                keywords: entry.keywords,
            })
            .collect();
        let _ = sender.send(items);
    });
    receiver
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
