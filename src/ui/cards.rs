use crate::collectors::{media, power, status, system};
use crate::theme::{self, palette::Palette};
use crate::ui::dashboard;
use egui::{self, Align2, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};

const QUICK_BODY: f32 = 12.25;
const QUICK_CAPTION: f32 = 10.75;
const QUICK_HEADER: f32 = 13.5;
const QUICK_BASE_HEIGHT: f32 = 352.0;
const QUICK_VIEW_ID: &str = "quick-view";

pub struct SymbolicImage {
    pub name: &'static str,
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

const SYMBOLS: &[(&str, &str)] = &[
    ("wifi", "network-wireless-signal-excellent-symbolic.svg"),
    ("wifi-good", "network-wireless-signal-good-symbolic.svg"),
    ("wifi-ok", "network-wireless-signal-ok-symbolic.svg"),
    ("wifi-weak", "network-wireless-signal-weak-symbolic.svg"),
    ("bluetooth", "bluetooth-active-symbolic.svg"),
    ("speaker", "audio-volume-high-symbolic.svg"),
    ("muted", "audio-volume-muted-symbolic.svg"),
    ("sun", "display-brightness-symbolic.svg"),
    ("screenshot", "screenshot-app-symbolic.svg"),
    ("settings", "preferences-system-symbolic.svg"),
    ("lock", "system-lock-screen-symbolic.svg"),
    ("power", "system-shutdown-symbolic.svg"),
    ("battery", "battery-level-100-symbolic.svg"),
    (
        "battery-charging",
        "battery-level-100-charging-symbolic.svg",
    ),
    ("mode", "power-profile-balanced-symbolic.svg"),
    ("performance", "power-profile-performance-symbolic.svg"),
    ("power-saver", "power-profile-power-saver-symbolic.svg"),
    ("night", "night-light-symbolic.svg"),
    ("dark", "weather-clear-night-symbolic.svg"),
    ("keyboard", "keyboard-brightness-symbolic.svg"),
    ("airplane", "airplane-mode-symbolic.svg"),
    ("rotate", "rotation-allowed-symbolic.svg"),
    ("secure", "network-wireless-encrypted-symbolic.svg"),
    ("check", "object-select-symbolic.svg"),
];

pub fn spawn_symbols() -> Receiver<SymbolicImage> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        const ROOTS: [&str; 2] = [
            "/usr/share/icons/Yaru/scalable",
            "/usr/share/icons/Adwaita/symbolic",
        ];
        const FOLDERS: [&str; 6] = [
            "status",
            "actions",
            "devices",
            "apps",
            "categories",
            "emblems",
        ];
        for &(name, file) in SYMBOLS {
            let path = ROOTS
                .iter()
                .flat_map(|root| {
                    FOLDERS
                        .iter()
                        .map(move |folder| Path::new(root).join(folder).join(file))
                })
                .find(|path| path.is_file());
            let Some(path) = path else { continue };
            let output = Command::new("convert")
                .arg("-background")
                .arg("none")
                .arg("-density")
                .arg("192")
                .arg(&path)
                .arg("-resize")
                .arg("64x64")
                .arg("PNG32:-")
                .output();
            let Ok(output) = output else { continue };
            if !output.status.success() {
                continue;
            }
            let Ok(image) = image::load_from_memory(&output.stdout) else {
                continue;
            };
            let mut rgba = image.into_rgba8();
            for pixel in rgba.pixels_mut() {
                pixel.0[0] = 255;
                pixel.0[1] = 255;
                pixel.0[2] = 255;
            }
            if sender
                .send(SymbolicImage {
                    name,
                    size: [rgba.width() as usize, rgba.height() as usize],
                    rgba: rgba.into_raw(),
                })
                .is_err()
            {
                break;
            }
        }
    });
    receiver
}

pub fn height(id: &str) -> f32 {
    let content = match id {
        "system_stats" => QUICK_BASE_HEIGHT,
        "telemetry" => 206.0,
        "media" => 130.0,
        _ => 164.0,
    };
    content + 2.0 * theme::PANEL_INSET + dashboard::BOTTOM_CLICK_STRIP
}

pub struct Data<'a> {
    pub status: &'a status::Snapshot,
    pub battery: Option<&'a power::Snapshot>,
    pub media: &'a [media::Snapshot],
    pub media_selected: &'a mut Option<String>,
    pub media_text: Option<MediaTextTransition<'a>>,
    pub art: &'a HashMap<String, Option<egui::TextureHandle>>,
    pub system: &'a system::Snapshot,
    pub telemetry_view: &'a mut TelemetryView,
    pub launch_htop: &'a mut bool,
    pub status_commands: &'a Sender<status::Request>,
    pub media_commands: &'a Sender<media::Command>,
    pub symbols: &'a HashMap<&'static str, egui::TextureHandle>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum TelemetryView {
    #[default]
    Overview,
    TopCpu,
    TopRam,
}

#[derive(Clone, Copy)]
pub struct MediaTextTransition<'a> {
    pub player: &'a str,
    pub old_title: Option<&'a str>,
    pub old_artist: Option<&'a str>,
    pub title: &'a str,
    pub artist: &'a str,
    pub progress: f32,
}

pub fn show(
    ui: &mut egui::Ui,
    id: &str,
    card: Rect,
    width: f32,
    p: Palette,
    mut data: Data<'_>,
    interactive: bool,
    scroll_ready: bool,
) {
    let Some(clip) = dashboard::content_rect(card) else {
        return;
    };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("expanded", id))
            .max_rect(clip),
    );
    child.set_clip_rect(clip.intersect(ui.clip_rect()));
    child.set_opacity(1.0);
    if !interactive {
        child.disable();
    }
    child.visuals_mut().override_text_color = Some(p.text);
    child.visuals_mut().selection.bg_fill = p.accent;
    let widgets = &mut child.visuals_mut().widgets;
    for widget in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        widget.bg_fill = p.track;
        widget.weak_bg_fill = p.track;
        widget.bg_stroke = Stroke::NONE;
        widget.fg_stroke = Stroke::new(1.0_f32, p.text);
        widget.corner_radius = 14.into();
    }
    widgets.hovered.bg_fill = p.raised;
    widgets.hovered.weak_bg_fill = p.raised;
    widgets.active.bg_fill = p.accent;
    let content_height = if id == "system_stats" {
        quick_height(ui.ctx(), data.status)
            - 2.0 * theme::PANEL_INSET
            - dashboard::BOTTOM_CLICK_STRIP
    } else if id == "media" {
        media_content_height(data.media.len(), data.media_selected.is_none())
    } else {
        height(id) - 2.0 * theme::PANEL_INSET - dashboard::BOTTOM_CLICK_STRIP
    };
    let allow_outer_scroll = id != "media" || data.media_selected.is_some();
    let mut paint = |ui: &mut egui::Ui| {
        let (_, r) = ui.allocate_space(Vec2::new((width - 32.0).max(1.0), content_height));
        match id {
            "system_stats" => quick(ui, r, p, &data, interactive),
            "media" => media_card(ui, r, p, &mut data),
            _ => telemetry(ui, r, p, &mut data),
        }
    };
    // Only constrained monitors scroll; opening animation reveals clipped content.
    if card.height() + 0.5
        < content_height + 2.0 * theme::PANEL_INSET + dashboard::BOTTOM_CLICK_STRIP
        && interactive
        && scroll_ready
        && allow_outer_scroll
    {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(clip.height())
            .show(&mut child, &mut paint);
    } else {
        paint(&mut child);
    }
}

fn row(r: Rect, y: f32, h: f32) -> Rect {
    Rect::from_min_size(r.min + Vec2::new(0.0, y), Vec2::new(r.width(), h))
}

fn label(ui: &egui::Ui, r: Rect, text: &str, size: f32, color: egui::Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.replace(['\n', '\r'], " "),
        FontId::proportional(size),
        color,
    );
    job.wrap.max_width = r.width().max(0.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .with_clip_rect(r.intersect(ui.clip_rect()))
        .galley(
            Pos2::new(r.left(), r.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
}

fn faded(color: egui::Color32, opacity: f32) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (color.a() as f32 * opacity.clamp(0.0, 1.0)).round() as u8,
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum QuickView {
    #[default]
    Overview,
    Wifi,
    Bluetooth,
    Power,
    Keyboard,
}

fn drawer_height(view: QuickView, status: &status::Snapshot) -> f32 {
    let rows = match view {
        QuickView::Wifi if status.wifi.enabled => status.networks.len().min(4).max(1),
        QuickView::Bluetooth if status.bluetooth.enabled => status.devices.len().min(4).max(1),
        QuickView::Power => status.power_modes.len().min(3).max(1),
        QuickView::Keyboard => return 112.0,
        QuickView::Overview => return 0.0,
        _ => 1,
    };
    91.0 + 38.0 * rows as f32
}

pub fn quick_height(ctx: &egui::Context, status: &status::Snapshot) -> f32 {
    let view = ctx
        .data(|d| d.get_temp::<QuickView>(egui::Id::new(QUICK_VIEW_ID)))
        .unwrap_or_default();
    QUICK_BASE_HEIGHT
        + drawer_height(view, status)
        + 2.0 * theme::PANEL_INSET
        + dashboard::BOTTOM_CLICK_STRIP
}

pub fn reset_quick_view(ctx: &egui::Context) {
    let id = egui::Id::new(QUICK_VIEW_ID);
    ctx.data_mut(|data| {
        data.remove::<QuickView>(id);
        data.remove::<(String, f64)>(id.with("pending"));
    });
}

fn quick_accent(_p: Palette) -> egui::Color32 {
    egui::Color32::from_rgb(0x43, 0x50, 0x80)
}

pub fn paint_symbol(
    painter: &egui::Painter,
    symbols: &HashMap<&'static str, egui::TextureHandle>,
    name: &str,
    rect: Rect,
    color: egui::Color32,
) -> bool {
    let Some(texture) = symbols.get(name) else {
        return false;
    };
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        color,
    );
    true
}

fn glyph(
    ui: &egui::Ui,
    symbols: &HashMap<&'static str, egui::TextureHandle>,
    name: &str,
    c: Pos2,
    color: egui::Color32,
) {
    if paint_symbol(
        ui.painter(),
        symbols,
        name,
        Rect::from_center_size(c, Vec2::splat(14.0)),
        color,
    ) {
        return;
    }
    let painter = ui.painter();
    let s = Stroke::new(1.25_f32, color);
    let line = |a: Vec2, b: Vec2| painter.line_segment([c + a * 0.85, c + b * 0.85], s);
    match name {
        "wifi" => {
            for (rad, spread) in [(8.0_f32, 0.9_f32), (5.0, 0.9)] {
                let points: Vec<_> = (0..=12)
                    .map(|i| {
                        let a = std::f32::consts::PI
                            * (1.0 + (1.0 - spread) / 2.0 + spread * i as f32 / 12.0);
                        c + Vec2::new(rad * a.cos(), rad * a.sin())
                    })
                    .collect();
                painter.add(egui::Shape::line(points, s));
            }
            painter.circle_filled(c + Vec2::new(0.0, 5.0), 1.4, color);
        }
        "bluetooth" => {
            for (a, b) in [
                (Vec2::new(0.0, -9.0), Vec2::new(0.0, 9.0)),
                (Vec2::new(0.0, -9.0), Vec2::new(5.0, -4.0)),
                (Vec2::new(5.0, -4.0), Vec2::new(-5.0, 5.0)),
                (Vec2::new(-5.0, -5.0), Vec2::new(5.0, 5.0)),
                (Vec2::new(5.0, 5.0), Vec2::new(0.0, 9.0)),
            ] {
                line(a, b);
            }
        }
        "speaker" | "muted" => {
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-8.0, -3.0),
                    c + Vec2::new(-4.0, -3.0),
                    c + Vec2::new(0.0, -7.0),
                    c + Vec2::new(0.0, 7.0),
                    c + Vec2::new(-4.0, 3.0),
                    c + Vec2::new(-8.0, 3.0),
                ],
                color,
                Stroke::NONE,
            ));
            if name == "muted" {
                line(Vec2::new(3.0, -5.0), Vec2::new(9.0, 5.0));
            } else {
                line(Vec2::new(3.0, -4.0), Vec2::new(7.0, 0.0));
                line(Vec2::new(7.0, 0.0), Vec2::new(3.0, 4.0));
            }
        }
        "sun" => {
            painter.circle_stroke(c, 3.5, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let v = Vec2::angled(a);
                line(v * 6.0, v * 9.0);
            }
        }
        "screenshot" => {
            for (a, b) in [
                (Vec2::new(-8.0, -4.0), Vec2::new(-8.0, -8.0)),
                (Vec2::new(-8.0, -8.0), Vec2::new(-4.0, -8.0)),
                (Vec2::new(8.0, -4.0), Vec2::new(8.0, -8.0)),
                (Vec2::new(8.0, -8.0), Vec2::new(4.0, -8.0)),
                (Vec2::new(-8.0, 4.0), Vec2::new(-8.0, 8.0)),
                (Vec2::new(-8.0, 8.0), Vec2::new(-4.0, 8.0)),
                (Vec2::new(8.0, 4.0), Vec2::new(8.0, 8.0)),
                (Vec2::new(8.0, 8.0), Vec2::new(4.0, 8.0)),
            ] {
                line(a, b);
            }
            painter.circle_stroke(c, 2.5, s);
        }
        "settings" => {
            painter.circle_stroke(c, 4.0, s);
            for i in 0..8 {
                let v = Vec2::angled(i as f32 * std::f32::consts::TAU / 8.0);
                line(v * 6.0, v * 9.0);
            }
        }
        "lock" => {
            painter.rect_stroke(
                Rect::from_center_size(c + Vec2::new(0.0, 3.0), Vec2::new(12.0, 10.0)),
                2.0,
                s,
                egui::StrokeKind::Inside,
            );
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(-4.0, -2.0),
                    c + Vec2::new(-4.0, -6.0),
                    c + Vec2::new(-2.0, -9.0),
                    c + Vec2::new(2.0, -9.0),
                    c + Vec2::new(4.0, -6.0),
                    c + Vec2::new(4.0, -2.0),
                ],
                s,
            ));
        }
        "power" => {
            painter.add(egui::Shape::line(
                (0..=18)
                    .map(|i| {
                        let a = -std::f32::consts::PI * 0.28
                            + i as f32 * std::f32::consts::TAU * 0.78 / 18.0;
                        c + Vec2::new(a.sin() * 8.0, a.cos() * 8.0)
                    })
                    .collect(),
                s,
            ));
            line(Vec2::new(0.0, -10.0), Vec2::new(0.0, 1.0));
        }
        "mode" => {
            painter.add(egui::Shape::line(
                (0..=12)
                    .map(|i| {
                        let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                        c + Vec2::new(a.cos() * 8.0, a.sin() * 8.0)
                    })
                    .collect(),
                s,
            ));
            line(Vec2::ZERO, Vec2::new(5.0, -5.0));
        }
        "night" | "dark" => {
            painter.circle_stroke(c, 8.0, s);
            painter.circle_filled(c + Vec2::new(4.0, -4.0), 6.0, ui.visuals().window_fill);
        }
        "keyboard" => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(18.0, 13.0)),
                2.0,
                s,
                egui::StrokeKind::Inside,
            );
            for y in [-3.0, 1.0] {
                for x in [-5.0, 0.0, 5.0] {
                    painter.circle_filled(c + Vec2::new(x, y), 0.9, color);
                }
            }
            line(Vec2::new(-5.0, 5.0), Vec2::new(5.0, 5.0));
        }
        "airplane" => {
            painter.add(egui::Shape::line(
                vec![
                    c + Vec2::new(0.0, -10.0),
                    c + Vec2::new(2.0, -2.0),
                    c + Vec2::new(9.0, 3.0),
                    c + Vec2::new(9.0, 5.0),
                    c + Vec2::new(1.0, 3.0),
                    c + Vec2::new(1.0, 8.0),
                    c + Vec2::new(4.0, 10.0),
                    c + Vec2::new(-4.0, 10.0),
                    c + Vec2::new(-1.0, 8.0),
                    c + Vec2::new(-1.0, 3.0),
                    c + Vec2::new(-9.0, 5.0),
                    c + Vec2::new(-9.0, 3.0),
                    c + Vec2::new(-2.0, -2.0),
                    c + Vec2::new(0.0, -10.0),
                ],
                s,
            ));
        }
        "rotate" => {
            painter.circle_stroke(c, 7.0, s);
            line(Vec2::new(6.0, -5.0), Vec2::new(9.0, -5.0));
            line(Vec2::new(9.0, -5.0), Vec2::new(8.0, -2.0));
        }
        "battery" | "battery-charging" => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(15.0, 10.0)),
                2.0,
                s,
                egui::StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_size(c + Vec2::new(8.0, -2.0), Vec2::new(2.0, 4.0)),
                0.5,
                color,
            );
        }
        "check" => {
            line(Vec2::new(-5.0, 0.0), Vec2::new(-1.0, 4.0));
            line(Vec2::new(-1.0, 4.0), Vec2::new(6.0, -5.0));
        }
        "secure" => {
            painter.rect_stroke(
                Rect::from_center_size(c + Vec2::new(0.0, 2.0), Vec2::new(8.0, 7.0)),
                1.0,
                s,
                egui::StrokeKind::Inside,
            );
            painter.add(egui::Shape::line(
                (0..=8)
                    .map(|i| {
                        let angle = std::f32::consts::PI + i as f32 * std::f32::consts::PI / 8.0;
                        c + Vec2::new(angle.cos() * 3.0, -2.0 + angle.sin() * 3.0)
                    })
                    .collect(),
                s,
            ));
        }
        _ => {}
    }
}

fn circle_button(
    ui: &mut egui::Ui,
    r: Rect,
    id: &str,
    tooltip: &str,
    p: Palette,
    symbols: &HashMap<&'static str, egui::TextureHandle>,
) -> bool {
    let response = ui
        .interact(r, ui.id().with(id), Sense::click())
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().circle_filled(
        r.center(),
        r.width() / 2.0,
        if response.hovered() {
            egui::Color32::from_rgb(0x3a, 0x3b, 0x40)
        } else {
            egui::Color32::from_rgb(0x2b, 0x2c, 0x31)
        },
    );
    glyph(ui, symbols, id, r.center(), p.text);
    response.clicked()
}

#[derive(Clone, Copy)]
struct SliderValue {
    value: f32,
    last_sent: f64,
    last_sent_value: Option<u8>,
    pending_until: f64,
}

fn thin_slider(
    ui: &mut egui::Ui,
    r: Rect,
    id: &str,
    current: u8,
    max: u8,
    enabled: bool,
    live: bool,
    p: Palette,
) -> (f32, Option<(u8, bool)>) {
    let key = ui.id().with(id);
    let now = ui.input(|i| i.time);
    let mut state = ui
        .data(|d| d.get_temp::<SliderValue>(key))
        .unwrap_or(SliderValue {
            value: current as f32,
            last_sent: -1.0,
            last_sent_value: None,
            pending_until: 0.0,
        });
    let track = Rect::from_center_size(r.center(), Vec2::new(r.width(), 5.0));
    let response = ui.interact(
        track.expand2(Vec2::new(5.0, 13.0)),
        key,
        if enabled {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    if !response.dragged()
        && (now > state.pending_until || (state.value - current as f32).abs() <= 1.0)
    {
        state.value = current as f32;
    }
    if enabled && (response.dragged() || response.drag_stopped() || response.clicked()) {
        if let Some(pos) = response.interact_pointer_pos() {
            state.value =
                ((pos.x - track.left()) / track.width() * max as f32).clamp(0.0, max as f32);
            state.pending_until = now + 2.0;
        }
    }
    let rounded = state.value.round() as u8;
    let send = enabled
        && (response.drag_stopped()
            || response.clicked()
            || (live
                && response.dragged()
                && state.last_sent_value != Some(rounded)
                && now - state.last_sent >= 0.10));
    if send {
        state.last_sent = now;
        state.last_sent_value = Some(rounded);
    }
    ui.data_mut(|d| d.insert_temp(key, state));
    ui.painter().rect_filled(track, 2.5, p.track);
    let fill = track.width() * state.value / max.max(1) as f32;
    if fill > 0.0 {
        ui.painter().rect_filled(
            Rect::from_min_size(track.min, Vec2::new(fill, 5.0)),
            2.5,
            p.accent,
        );
    }
    ui.painter().circle_filled(
        Pos2::new(track.left() + fill, track.center().y),
        if response.hovered() { 6.0 } else { 5.0 },
        if enabled { p.text } else { p.faint },
    );
    (
        state.value,
        send.then_some((rounded, response.drag_stopped() || response.clicked())),
    )
}

fn quick_tile(
    ui: &mut egui::Ui,
    r: Rect,
    name: &str,
    subtitle: Option<&str>,
    icon: &str,
    active: bool,
    available: bool,
    drawer: bool,
    p: Palette,
    symbols: &HashMap<&'static str, egui::TextureHandle>,
) -> (bool, bool) {
    let main = if drawer {
        Rect::from_min_max(r.min, Pos2::new(r.right() - 34.0, r.bottom()))
    } else {
        r
    };
    let response = ui
        .interact(
            main,
            ui.id().with(("quick-tile", name)),
            if available {
                Sense::click()
            } else {
                Sense::hover()
            },
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if active {
        quick_accent(p)
    } else {
        egui::Color32::from_rgb(0x2b, 0x2c, 0x31)
    };
    let radius = (r.height() * 0.5) as u8;
    ui.painter().rect_filled(r, radius, fill);
    if response.hovered() && available && !active {
        ui.painter().rect_filled(
            main,
            if drawer {
                egui::CornerRadius {
                    nw: radius,
                    sw: radius,
                    ne: 0,
                    se: 0,
                }
            } else {
                egui::CornerRadius::same(radius)
            },
            egui::Color32::from_rgb(0x36, 0x37, 0x3d),
        );
    }
    let fg = if !available {
        p.faint
    } else if active {
        egui::Color32::WHITE
    } else {
        p.text
    };
    glyph(
        ui,
        symbols,
        icon,
        Pos2::new(main.left() + 18.0, main.center().y),
        fg,
    );
    let text_top = if subtitle.is_some() {
        main.top() + 5.0
    } else {
        main.top() + 11.0
    };
    label(
        ui,
        Rect::from_min_max(
            Pos2::new(main.left() + 33.0, text_top),
            Pos2::new(main.right() - 4.0, text_top + 21.0),
        ),
        name,
        QUICK_BODY,
        fg,
    );
    if let Some(subtitle) = subtitle {
        label(
            ui,
            Rect::from_min_max(
                Pos2::new(main.left() + 33.0, main.top() + 25.0),
                Pos2::new(main.right() - 4.0, main.bottom() - 3.0),
            ),
            subtitle,
            QUICK_CAPTION,
            if active { fg } else { p.dim },
        );
    }
    let mut open = false;
    if drawer {
        let side = Rect::from_min_max(Pos2::new(main.right(), r.top()), r.max);
        let hit = ui
            .interact(
                side,
                ui.id().with(("quick-more", name)),
                if available {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if hit.hovered() && available && !active {
            ui.painter().rect_filled(
                side,
                egui::CornerRadius {
                    nw: 0,
                    sw: 0,
                    ne: radius,
                    se: radius,
                },
                egui::Color32::from_rgb(0x36, 0x37, 0x3d),
            );
        }
        ui.painter().vline(
            side.left(),
            side.top() + 7.0..=side.bottom() - 7.0,
            Stroke::new(1.0_f32, theme::palette::alpha(fg, 0.34)),
        );
        let c = side.center();
        let s = Stroke::new(1.35_f32, fg);
        ui.painter()
            .line_segment([c + Vec2::new(-2.0, -5.0), c + Vec2::new(3.0, 0.0)], s);
        ui.painter()
            .line_segment([c + Vec2::new(3.0, 0.0), c + Vec2::new(-2.0, 5.0)], s);
        open = hit.clicked();
    }
    (available && response.clicked(), open)
}

fn quick(ui: &mut egui::Ui, r: Rect, p: Palette, data: &Data<'_>, _interactive: bool) {
    let view_id = egui::Id::new(QUICK_VIEW_ID);
    let view = ui
        .data(|d| d.get_temp::<QuickView>(view_id))
        .unwrap_or_default();
    if let Some(b) = data.battery {
        let pill = Rect::from_min_size(r.min + Vec2::new(0.0, 2.0), Vec2::new(92.0, 34.0));
        ui.painter()
            .rect_filled(pill, 17.0, egui::Color32::from_rgb(0x2b, 0x2c, 0x31));
        glyph(
            ui,
            data.symbols,
            if b.charging {
                "battery-charging"
            } else {
                "battery"
            },
            pill.min + Vec2::new(20.0, 17.0),
            p.text,
        );
        percentage(
            ui,
            Rect::from_min_size(
                Pos2::new(
                    pill.right() - percentage_width(ui, QUICK_BODY, p.text) - 9.0,
                    pill.top(),
                ),
                Vec2::new(percentage_width(ui, QUICK_BODY, p.text), pill.height()),
            ),
            &format!("{:.0}%", b.percentage),
            QUICK_BODY,
            p.text,
            false,
        );
    }
    for (i, (id, tip, request)) in [
        (
            "screenshot",
            "Screenshot",
            status::Request::LaunchScreenshot,
        ),
        ("settings", "Settings", status::Request::LaunchSettings),
        ("lock", "Lock screen", status::Request::LockSession),
        ("power", "Power menu", status::Request::PowerMenu),
    ]
    .into_iter()
    .enumerate()
    {
        let area = Rect::from_min_size(
            Pos2::new(r.right() - 152.0 + i as f32 * 40.0, r.top() + 3.0),
            Vec2::splat(32.0),
        );
        if circle_button(ui, area, id, tip, p, data.symbols) {
            let _ = data.status_commands.send(request);
        }
    }
    let volume = &data.status.volume;
    let pct_width = percentage_width(ui, QUICK_BODY, p.text);
    for (y, id, icon, current, max, enabled) in [
        (
            47.0,
            "volume",
            if volume.muted { "muted" } else { "speaker" },
            volume.percent,
            150,
            volume.available,
        ),
        (
            89.0,
            "brightness",
            "sun",
            data.status.brightness.unwrap_or(0),
            100,
            data.status.brightness.is_some(),
        ),
    ] {
        let row = Rect::from_min_size(r.min + Vec2::new(0.0, y), Vec2::new(r.width(), 30.0));
        let button = Rect::from_min_size(row.min, Vec2::splat(28.0));
        let hit = ui
            .interact(
                button,
                ui.id().with(("quick-icon", id)),
                if id == "volume" && enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            )
            .on_hover_text(if id == "volume" {
                "Mute or unmute"
            } else {
                "Screen brightness"
            });
        glyph(
            ui,
            data.symbols,
            icon,
            button.center(),
            if enabled { p.text } else { p.faint },
        );
        if hit.clicked() {
            let _ = data.status_commands.send(status::Request::ToggleMute);
        }
        let track = Rect::from_min_max(
            Pos2::new(button.right() + 13.0, row.top()),
            Pos2::new(row.right() - pct_width - 12.0, row.bottom()),
        );
        let (value, changed) =
            thin_slider(ui, track, id, current, max, enabled, id == "brightness", p);
        if let Some((value, final_change)) = changed {
            let request = if id == "volume" {
                status::Request::SetVolume(value)
            } else if final_change {
                status::Request::CommitBrightness(value)
            } else {
                status::Request::SetBrightness(value)
            };
            let _ = data.status_commands.send(request);
        }
        let ready = if id == "volume" {
            data.status.compact_ready
        } else {
            data.status.detailed_ready
        };
        let value_label = if enabled {
            format!("{:.0}%", value)
        } else if !ready {
            "…".into()
        } else {
            "--".into()
        };
        percentage(
            ui,
            Rect::from_min_size(
                Pos2::new(row.right() - pct_width, row.top()),
                Vec2::new(pct_width, row.height()),
            ),
            &value_label,
            QUICK_BODY,
            if enabled { p.text } else { p.faint },
            false,
        );
    }
    let wifi = &data.status.wifi;
    let bt = &data.status.bluetooth;
    let loading = (!data.status.detailed_ready).then_some("Loading…");
    let mode = data
        .status
        .power_mode
        .as_deref()
        .unwrap_or(loading.unwrap_or("Unavailable"));
    let keyboard = data.status.keyboard.as_ref();
    let tiles = [
        (
            "Wi-Fi",
            if data.status.compact_ready {
                wifi.connected.then_some(wifi.ssid.as_str())
            } else {
                Some("Loading…")
            },
            "wifi",
            wifi.enabled && data.status.compact_ready,
            wifi.available && data.status.compact_ready,
            true,
            QuickView::Wifi,
        ),
        (
            "Bluetooth",
            if data.status.compact_ready {
                bt.device.as_deref()
            } else {
                Some("Loading…")
            },
            "bluetooth",
            bt.enabled && data.status.compact_ready,
            data.status.compact_ready,
            true,
            QuickView::Bluetooth,
        ),
        (
            "Power Mode",
            Some(match mode {
                "performance" => "Performance",
                "power-saver" => "Power Saver",
                "balanced" => "Balanced",
                _ => loading.unwrap_or("Unavailable"),
            }),
            "mode",
            mode == "performance",
            data.status.power_mode.is_some(),
            true,
            QuickView::Power,
        ),
        (
            "Night Light",
            loading,
            "night",
            data.status.night_light == Some(true),
            data.status.night_light.is_some(),
            false,
            QuickView::Overview,
        ),
        (
            "Dark Style",
            loading,
            "dark",
            data.status.dark_style == Some(true),
            data.status.dark_style.is_some(),
            false,
            QuickView::Overview,
        ),
        (
            "Keyboard",
            loading,
            "keyboard",
            keyboard.is_some_and(|k| k.level > 0),
            keyboard.is_some(),
            true,
            QuickView::Keyboard,
        ),
        (
            "Airplane Mode",
            loading,
            "airplane",
            data.status.airplane == Some(true),
            data.status.airplane.is_some(),
            false,
            QuickView::Overview,
        ),
        (
            "Auto Rotate",
            loading,
            "rotate",
            data.status.auto_rotate == Some(true),
            data.status.auto_rotate.is_some(),
            false,
            QuickView::Overview,
        ),
    ];
    let w = (r.width() - 8.0) / 2.0;
    let drawer_row = match view {
        QuickView::Wifi | QuickView::Bluetooth => Some(0),
        QuickView::Power => Some(1),
        QuickView::Keyboard => Some(2),
        QuickView::Overview => None,
    };
    let extra = drawer_height(view, data.status);
    for (i, (name, subtitle, icon, active, available, drawer, target)) in
        tiles.into_iter().enumerate()
    {
        let tile_row = i / 2;
        let offset = if drawer_row.is_some_and(|row| tile_row > row) {
            extra
        } else {
            0.0
        };
        let tile = Rect::from_min_size(
            r.min
                + Vec2::new(
                    (i % 2) as f32 * (w + 8.0),
                    132.0 + tile_row as f32 * 55.0 + offset,
                ),
            Vec2::new(w, 48.0),
        );
        let (clicked, open) = quick_tile(
            ui,
            tile,
            name,
            subtitle,
            icon,
            active,
            available,
            drawer,
            p,
            data.symbols,
        );
        if open {
            ui.data_mut(|d| {
                d.insert_temp(
                    view_id,
                    if target == view {
                        QuickView::Overview
                    } else {
                        target
                    },
                )
            });
            ui.ctx().request_repaint();
            if target == QuickView::Wifi && view != QuickView::Wifi {
                let _ = data.status_commands.send(status::Request::ScanWifi);
                let now = ui.input(|i| i.time);
                ui.data_mut(|d| d.insert_temp(view_id.with("pending"), ("scan".to_owned(), now)));
            } else {
                ui.data_mut(|d| d.remove::<(String, f64)>(view_id.with("pending")));
            }
        }
        if clicked {
            let request = match name {
                "Wi-Fi" => status::Request::SetWifi(!wifi.enabled),
                "Bluetooth" => status::Request::ToggleBluetooth(bt.enabled),
                "Night Light" => status::Request::SetNightLight(!active),
                "Dark Style" => status::Request::SetDarkStyle(!active),
                "Keyboard" => status::Request::SetKeyboard {
                    device: keyboard.unwrap().device.clone(),
                    level: if active { 0 } else { keyboard.unwrap().max },
                },
                "Airplane Mode" => status::Request::SetAirplane(!active),
                "Auto Rotate" => status::Request::SetAutoRotate(!active),
                _ => continue,
            };
            let _ = data.status_commands.send(request);
        }
        if i % 2 == 1 && drawer_row == Some(tile_row) {
            let drawer = Rect::from_min_size(
                r.min + Vec2::new(0.0, 132.0 + (tile_row + 1) as f32 * 55.0),
                Vec2::new(r.width(), extra - 7.0),
            );
            quick_drawer(ui, drawer, p, data, view, view_id);
        }
    }
}

fn quick_drawer(
    ui: &mut egui::Ui,
    r: Rect,
    p: Palette,
    data: &Data<'_>,
    view: QuickView,
    view_id: egui::Id,
) {
    let (title, icon, footer) = match view {
        QuickView::Wifi => ("Wi-Fi", "wifi", Some(("All Networks", "wifi"))),
        QuickView::Bluetooth => (
            "Bluetooth",
            "bluetooth",
            Some(("Bluetooth Settings", "bluetooth")),
        ),
        QuickView::Power => ("Power Mode", "mode", Some(("Power Settings", "power"))),
        QuickView::Keyboard => ("Keyboard", "keyboard", None),
        QuickView::Overview => return,
    };
    ui.painter()
        .rect_filled(r, 18.0, egui::Color32::from_rgb(0x24, 0x25, 0x2a));
    let badge = Pos2::new(r.left() + 27.0, r.top() + 24.0);
    ui.painter()
        .circle_filled(badge, 15.0, egui::Color32::from_rgb(0x34, 0x35, 0x3b));
    glyph(ui, data.symbols, icon, badge, p.text);
    label(
        ui,
        Rect::from_min_size(
            r.min + Vec2::new(50.0, 6.0),
            Vec2::new(r.width() - 90.0, 36.0),
        ),
        title,
        QUICK_HEADER,
        p.text,
    );

    if view == QuickView::Keyboard {
        if let Some(k) = &data.status.keyboard {
            let slider =
                Rect::from_min_max(r.min + Vec2::new(25.0, 58.0), r.max - Vec2::new(25.0, 18.0));
            let (_value, changed) = thin_slider(
                ui,
                slider,
                "keyboard-backlight",
                k.level,
                k.max,
                k.max > 0,
                true,
                p,
            );
            if let Some((level, _)) = changed {
                let _ = data.status_commands.send(status::Request::SetKeyboard {
                    device: k.device.clone(),
                    level,
                });
            }
        }
        return;
    }

    struct Entry {
        name: String,
        subtitle: String,
        id: String,
        active: bool,
        signal: u8,
        secured: bool,
    }
    let mut entries = Vec::new();
    match view {
        QuickView::Wifi if data.status.wifi.enabled => {
            for network in &data.status.networks {
                entries.push(Entry {
                    name: network.ssid.clone(),
                    subtitle: String::new(),
                    id: network.ssid.clone(),
                    active: network.active,
                    signal: network.signal,
                    secured: !network.security.is_empty() && network.security != "--",
                });
            }
        }
        QuickView::Bluetooth if data.status.bluetooth.enabled => {
            for device in &data.status.devices {
                entries.push(Entry {
                    name: device.name.clone(),
                    subtitle: if device.connected {
                        "Connected".into()
                    } else {
                        "Paired".into()
                    },
                    id: device.address.clone(),
                    active: device.connected,
                    signal: 0,
                    secured: false,
                });
            }
        }
        QuickView::Power => {
            for (name, id) in [
                ("Performance", "performance"),
                ("Balanced", "balanced"),
                ("Power Saver", "power-saver"),
            ] {
                if data.status.power_modes.iter().any(|mode| mode == id) {
                    entries.push(Entry {
                        name: name.into(),
                        subtitle: String::new(),
                        id: id.into(),
                        active: data.status.power_mode.as_deref() == Some(id),
                        signal: 0,
                        secured: false,
                    });
                }
            }
        }
        _ => {}
    }
    let list = Rect::from_min_max(r.min + Vec2::new(9.0, 45.0), r.max - Vec2::new(9.0, 39.0));
    if entries.is_empty() {
        let message = if view == QuickView::Bluetooth && !data.status.bluetooth.enabled {
            "Turn on Bluetooth to connect to devices"
        } else if view == QuickView::Wifi {
            "No networks available"
        } else {
            "No available items"
        };
        let galley = ui.painter().layout_no_wrap(
            message.to_owned(),
            FontId::proportional(QUICK_BODY),
            p.dim,
        );
        ui.painter().galley(
            Pos2::new(
                list.center().x - galley.size().x / 2.0,
                list.center().y - galley.size().y / 2.0,
            ),
            galley,
            p.dim,
        );
    } else {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("quick-list", title))
                .max_rect(list),
        );
        child.set_clip_rect(list.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical()
            .id_salt(("quick-list-scroll", title))
            .max_height(list.height())
            .show(&mut child, |ui| {
                for (index, entry) in entries.iter().enumerate() {
                    let (_, area) =
                        ui.allocate_space(Vec2::new(ui.available_width().max(1.0), 38.0));
                    let hit = ui
                        .interact(area, ui.id().with(("quick-entry", index)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if hit.hovered() {
                        ui.painter().rect_filled(
                            area.shrink(1.0),
                            9.0,
                            egui::Color32::from_rgb(0x36, 0x37, 0x3d),
                        );
                    }
                    let icon_name = match view {
                        QuickView::Wifi if entry.signal < 25 => "wifi-weak",
                        QuickView::Wifi if entry.signal < 50 => "wifi-ok",
                        QuickView::Wifi if entry.signal < 75 => "wifi-good",
                        QuickView::Wifi => "wifi",
                        QuickView::Bluetooth => "bluetooth",
                        QuickView::Power if entry.id == "performance" => "performance",
                        QuickView::Power if entry.id == "power-saver" => "power-saver",
                        _ => "mode",
                    };
                    glyph(
                        ui,
                        data.symbols,
                        icon_name,
                        Pos2::new(area.left() + 17.0, area.center().y),
                        p.text,
                    );
                    if entry.secured {
                        let lock = Pos2::new(area.left() + 37.0, area.center().y);
                        if let Some(texture) = data.symbols.get("secure") {
                            ui.painter().image(
                                texture.id(),
                                Rect::from_center_size(lock, Vec2::splat(11.0)),
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                p.dim,
                            );
                        } else {
                            ui.painter().rect_stroke(
                                Rect::from_center_size(
                                    lock + Vec2::new(0.0, 2.0),
                                    Vec2::new(7.0, 6.0),
                                ),
                                1.0,
                                Stroke::new(1.0_f32, p.dim),
                                egui::StrokeKind::Inside,
                            );
                            ui.painter().line_segment(
                                [lock + Vec2::new(-2.0, -1.0), lock + Vec2::new(-2.0, -4.0)],
                                Stroke::new(1.0_f32, p.dim),
                            );
                            ui.painter().line_segment(
                                [lock + Vec2::new(2.0, -1.0), lock + Vec2::new(2.0, -4.0)],
                                Stroke::new(1.0_f32, p.dim),
                            );
                            ui.painter().hline(
                                lock.x - 2.0..=lock.x + 2.0,
                                lock.y - 4.0,
                                Stroke::new(1.0_f32, p.dim),
                            );
                        }
                    }
                    let name_left = area.left() + if entry.secured { 49.0 } else { 38.0 };
                    let name_right = area.right() - if entry.active { 30.0 } else { 8.0 };
                    let name_rect = Rect::from_min_max(
                        Pos2::new(name_left, area.top() + 2.0),
                        Pos2::new(name_right, area.bottom() - 2.0),
                    );
                    if entry.subtitle.is_empty() {
                        label(ui, name_rect, &entry.name, QUICK_BODY, p.text);
                    } else {
                        label(
                            ui,
                            Rect::from_min_max(
                                name_rect.min,
                                Pos2::new(name_rect.right(), name_rect.center().y + 1.0),
                            ),
                            &entry.name,
                            QUICK_BODY,
                            p.text,
                        );
                        label(
                            ui,
                            Rect::from_min_max(
                                Pos2::new(name_left, name_rect.center().y),
                                name_rect.max,
                            ),
                            &entry.subtitle,
                            QUICK_CAPTION,
                            p.dim,
                        );
                    }
                    if entry.active {
                        glyph(
                            ui,
                            data.symbols,
                            "check",
                            Pos2::new(area.right() - 17.0, area.center().y),
                            p.text,
                        );
                    }
                    if hit.clicked() {
                        let request = match view {
                            QuickView::Wifi => status::Request::ConnectWifi(entry.id.clone()),
                            QuickView::Bluetooth => status::Request::ToggleDevice {
                                address: entry.id.clone(),
                                connected: entry.active,
                            },
                            QuickView::Power => status::Request::SetPowerMode(entry.id.clone()),
                            _ => continue,
                        };
                        let _ = data.status_commands.send(request);
                        if view == QuickView::Wifi || view == QuickView::Bluetooth {
                            ui.data_mut(|d| {
                                d.insert_temp(
                                    view_id.with("pending"),
                                    (entry.name.clone(), ui.input(|i| i.time)),
                                )
                            });
                        }
                    }
                }
            });
    }
    if let Some((text, panel)) = footer {
        let y = r.bottom() - 37.0;
        ui.painter().hline(
            r.left() + 13.0..=r.right() - 13.0,
            y,
            Stroke::new(1.0_f32, egui::Color32::from_rgb(0x44, 0x45, 0x4a)),
        );
        let link = Rect::from_min_max(
            Pos2::new(r.left() + 14.0, y + 2.0),
            Pos2::new(r.right() - 14.0, r.bottom() - 4.0),
        );
        let hit = ui
            .interact(link, ui.id().with(("quick-footer", panel)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        label(
            ui,
            link,
            text,
            QUICK_BODY,
            if hit.hovered() { p.text } else { p.dim },
        );
        if hit.clicked() {
            let _ = data
                .status_commands
                .send(status::Request::LaunchSettingsPanel(panel));
        }
    }
    let pending_id = view_id.with("pending");
    if let Some((name, start)) = ui.data(|d| d.get_temp::<(String, f64)>(pending_id)) {
        let elapsed = ui.input(|i| i.time) - start;
        let done = match view {
            QuickView::Wifi => data
                .status
                .networks
                .iter()
                .any(|n| n.ssid == name && n.active),
            QuickView::Bluetooth => data
                .status
                .devices
                .iter()
                .any(|d| d.name == name && d.connected),
            _ => true,
        };
        if elapsed < 5.0 && !done {
            let center = Pos2::new(r.right() - 21.0, r.top() + 24.0);
            let phase = elapsed as f32 * 7.0;
            for i in 0..8 {
                let angle = phase + i as f32 * std::f32::consts::TAU / 8.0;
                ui.painter().circle_filled(
                    center + Vec2::angled(angle) * 6.0,
                    1.15,
                    p.text.gamma_multiply((i as f32 + 1.0) / 8.0),
                );
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(16));
        } else {
            ui.data_mut(|d| d.remove::<(String, f64)>(pending_id));
        }
    }
}

pub fn media_content_height(count: usize, list: bool) -> f32 {
    if count >= 1 && list {
        40.0 + 48.0 * count.min(4) as f32
    } else {
        146.0
    }
}

pub fn media_height(count: usize, list: bool) -> f32 {
    media_content_height(count, list) + 2.0 * theme::PANEL_INSET + dashboard::BOTTOM_CLICK_STRIP
}

pub fn paint_art(painter: &egui::Painter, rect: Rect, radius: f32, texture: &egui::TextureHandle) {
    paint_art_alpha(painter, rect, radius, texture, 1.0);
}

pub fn paint_art_alpha(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    texture: &egui::TextureHandle,
    opacity: f32,
) {
    let size = texture.size_vec2();
    if size.x <= 0.0 || size.y <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let aspect = rect.width() / rect.height();
    let image_aspect = size.x / size.y;
    let (u0, v0, u1, v1) = if image_aspect > aspect {
        let span = aspect / image_aspect;
        ((1.0 - span) / 2.0, 0.0, (1.0 + span) / 2.0, 1.0)
    } else {
        let span = image_aspect / aspect;
        (0.0, (1.0 - span) / 2.0, 1.0, (1.0 + span) / 2.0)
    };
    let clipped = vec![egui::epaint::ClippedShape {
        clip_rect: painter.clip_rect(),
        shape: egui::Shape::rect_filled(rect, radius, egui::Color32::WHITE),
    }];
    for primitive in painter
        .ctx()
        .tessellate(clipped, painter.ctx().pixels_per_point())
    {
        if let egui::epaint::Primitive::Mesh(mut mesh) = primitive.primitive {
            mesh.texture_id = texture.id();
            for vertex in &mut mesh.vertices {
                vertex.uv = Pos2::new(
                    u0 + (vertex.pos.x - rect.left()) / rect.width() * (u1 - u0),
                    v0 + (vertex.pos.y - rect.top()) / rect.height() * (v1 - v0),
                );
                vertex.color = egui::Color32::from_rgba_unmultiplied(
                    255,
                    255,
                    255,
                    (vertex.color.a() as f32 * opacity.clamp(0.0, 1.0)).round() as u8,
                );
            }
            painter.add(egui::Shape::mesh(mesh));
        }
    }
}

fn media_card(ui: &mut egui::Ui, r: Rect, p: Palette, data: &mut Data<'_>) {
    if data.media.is_empty() {
        label(
            ui,
            row(r, 0.0, 22.0),
            "No media playing",
            theme::BODY,
            p.dim,
        );
        return;
    }
    if data.media_selected.is_none() {
        label(ui, row(r, 0.0, 30.0), "Media", theme::HEADER, p.text);
        let list_rect = row(r, 40.0, 48.0 * data.media.len().min(4) as f32);
        let mut list = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("media-list")
                .max_rect(list_rect),
        );
        list.set_clip_rect(list_rect.intersect(ui.clip_rect()));
        let mut paint_rows = |ui: &mut egui::Ui| {
            for track in data.media.iter() {
                let (slot, _) =
                    ui.allocate_exact_size(Vec2::new(list_rect.width(), 48.0), Sense::hover());
                let rect = Rect::from_min_size(slot.min, Vec2::new(slot.width(), 44.0));
                let response = ui.interact(rect, ui.id().with(&track.player), Sense::click());
                ui.painter().rect_filled(
                    rect,
                    12.0,
                    if response.hovered() {
                        p.raised
                    } else {
                        p.track
                    },
                );
                let thumb = Rect::from_min_size(rect.min + Vec2::new(5.0, 4.0), Vec2::splat(36.0));
                if let Some(Some(texture)) =
                    track.art_url.as_ref().and_then(|url| data.art.get(url))
                {
                    paint_art(ui.painter(), thumb, 8.0, texture);
                    ui.painter()
                        .rect_filled(thumb, 8.0, egui::Color32::from_black_alpha(30));
                } else {
                    ui.painter().rect_filled(thumb, 8.0, p.card);
                }
                label(
                    ui,
                    Rect::from_min_max(
                        Pos2::new(rect.left() + 50.0, rect.top()),
                        rect.max - Vec2::new(10.0, 0.0),
                    ),
                    if track.title.is_empty() {
                        "Unknown track"
                    } else {
                        &track.title
                    },
                    theme::BODY,
                    p.text,
                );
                if response.clicked() {
                    *data.media_selected = Some(track.player.clone());
                }
            }
        };
        if data.media.len() > 4 {
            egui::ScrollArea::vertical()
                .id_salt("media-sources")
                .max_height(list_rect.height())
                .show(&mut list, &mut paint_rows);
        } else {
            paint_rows(&mut list);
        }
        return;
    }
    let track = data
        .media
        .iter()
        .find(|track| data.media_selected.as_deref() == Some(&track.player))
        .unwrap_or(&data.media[0]);
    if back_button(ui, r.min, "media-back", p.text) {
        *data.media_selected = None;
    }
    let title_left = 30.0;
    let title_rect = Rect::from_min_max(
        r.min + Vec2::new(title_left, 0.0),
        Pos2::new(r.right(), r.top() + 26.0),
    );
    let artist_rect = row(r, 28.0, 18.0);
    if let Some(frame) = data.media_text.filter(|frame| {
        frame.player == track.player && frame.title == track.title && frame.artist == track.artist
    }) {
        if let Some(old) = frame.old_title {
            label(
                ui,
                title_rect,
                old,
                theme::HEADER,
                faded(p.text, 1.0 - frame.progress),
            );
        }
        if let Some(old) = frame.old_artist {
            label(
                ui,
                artist_rect,
                old,
                theme::CAPTION,
                faded(p.dim, 1.0 - frame.progress),
            );
        }
        let offset = Vec2::new(0.0, 5.0 * (1.0 - frame.progress));
        label(
            ui,
            title_rect.translate(offset),
            frame.title,
            theme::HEADER,
            faded(p.text, frame.progress),
        );
        label(
            ui,
            artist_rect.translate(offset),
            frame.artist,
            theme::CAPTION,
            faded(p.dim, frame.progress),
        );
    } else {
        label(ui, title_rect, &track.title, theme::HEADER, p.text);
        label(ui, artist_rect, &track.artist, theme::CAPTION, p.dim);
    }
    let volume = row(r, 60.0, 38.0);
    label(
        ui,
        Rect::from_min_size(volume.min, Vec2::new(52.0, 38.0)),
        "Volume",
        theme::CAPTION,
        p.text,
    );
    let key = ui.id().with(("media-volume", &track.player));
    let mut value = ui
        .data(|d| d.get_temp::<f32>(key))
        .unwrap_or(track.volume_percent.unwrap_or(100) as f32)
        .clamp(0.0, 150.0);
    let slider_track = Rect::from_center_size(
        Pos2::new(
            (volume.left() + 60.0 + volume.right() - 58.0) / 2.0,
            volume.center().y,
        ),
        Vec2::new((volume.width() - 118.0).max(20.0), 5.0),
    );
    let hit = slider_track.expand2(Vec2::new(7.0, 13.0));
    let response = ui.interact(
        hit,
        key,
        if track.volume_target.is_some() {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    if track.volume_target.is_some()
        && (response.dragged() || response.drag_stopped() || response.clicked())
    {
        if let Some(pos) = response.interact_pointer_pos() {
            value =
                ((pos.x - slider_track.left()) / slider_track.width() * 150.0).clamp(0.0, 150.0);
            ui.data_mut(|d| d.insert_temp(key, value));
        }
    }
    if response.drag_stopped() || response.clicked() {
        if let Some(target) = &track.volume_target {
            let _ = data.media_commands.send(media::Command::SetVolume {
                target: target.clone(),
                percent: value.round() as u8,
            });
        }
        ui.data_mut(|d| d.remove::<f32>(key));
    }
    ui.painter().rect_filled(slider_track, 2.5, p.track);
    let fill_width = slider_track.width() * value / 150.0;
    if fill_width > 0.0 {
        ui.painter().rect_filled(
            Rect::from_min_size(
                slider_track.min,
                Vec2::new(fill_width, slider_track.height()),
            ),
            2.5,
            p.accent,
        );
    }
    ui.painter().circle_filled(
        Pos2::new(slider_track.left() + fill_width, slider_track.center().y),
        if response.dragged() {
            7.0
        } else if response.hovered() {
            6.0
        } else {
            5.0
        },
        if track.volume_target.is_some() {
            p.text
        } else {
            p.faint
        },
    );
    let width = percentage_width(ui, theme::BODY, p.text);
    percentage(
        ui,
        Rect::from_min_size(
            Pos2::new(volume.right() - width, volume.top()),
            Vec2::new(width, volume.height()),
        ),
        &if track.volume_percent.is_some() || response.dragged() {
            format!("{}%", value.round() as u8)
        } else {
            "—%".into()
        },
        theme::BODY,
        p.text,
        false,
    );
    let center_x = r.center().x;
    let controls = [
        (
            Rect::from_center_size(
                Pos2::new(center_x - 55.0, r.top() + 123.0),
                Vec2::splat(32.0),
            ),
            track.can_previous,
            0,
        ),
        (
            Rect::from_center_size(Pos2::new(center_x, r.top() + 123.0), Vec2::splat(42.0)),
            track.can_play_pause,
            1,
        ),
        (
            Rect::from_center_size(
                Pos2::new(center_x + 55.0, r.top() + 123.0),
                Vec2::splat(32.0),
            ),
            track.can_next,
            2,
        ),
    ];
    for (rect, enabled, kind) in controls {
        if !enabled {
            continue;
        }
        let response = ui.interact(rect, ui.id().with(("media-control", kind)), Sense::click());
        ui.painter().rect_filled(
            rect,
            rect.height() / 2.0,
            if kind == 1 {
                p.accent
            } else if response.hovered() {
                p.raised
            } else {
                p.track
            },
        );
        let color = if kind == 1 { p.on_accent } else { p.text };
        paint_control_icon(
            ui.painter(),
            rect,
            kind,
            track.status == media::PlaybackStatus::Playing,
            color,
        );
        if response.clicked() {
            let command = match kind {
                0 => media::Command::Previous {
                    player: track.player.clone(),
                },
                1 => media::Command::PlayPause {
                    player: track.player.clone(),
                },
                _ => media::Command::Next {
                    player: track.player.clone(),
                },
            };
            let _ = data.media_commands.send(command);
        }
    }
}

fn paint_control_icon(
    painter: &egui::Painter,
    rect: Rect,
    kind: u8,
    playing: bool,
    color: egui::Color32,
) {
    let center = rect.center();
    if kind == 1 && playing {
        for x in [-5.0, 2.0] {
            painter.rect_filled(
                Rect::from_min_size(center + Vec2::new(x, -7.0), Vec2::new(3.5, 14.0)),
                1.0,
                color,
            );
        }
        return;
    }
    let dir = if kind == 0 { -1.0 } else { 1.0 };
    let x = if kind == 1 { 0.0 } else { -dir * 2.0 };
    let points = vec![
        center + Vec2::new(x - dir * 5.0, -6.0),
        center + Vec2::new(x + dir * 6.0, 0.0),
        center + Vec2::new(x - dir * 5.0, 6.0),
    ];
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    if kind != 1 {
        let bar_x = center.x + dir * 6.0;
        painter.line_segment(
            [
                Pos2::new(bar_x, center.y - 7.0),
                Pos2::new(bar_x, center.y + 7.0),
            ],
            Stroke::new(1.7_f32, color),
        );
    }
}

fn percentage_width(ui: &egui::Ui, size: f32, color: egui::Color32) -> f32 {
    ui.painter()
        .layout_no_wrap("100%".into(), FontId::proportional(size), color)
        .size()
        .x
}

fn back_button(ui: &mut egui::Ui, origin: Pos2, id: &str, color: egui::Color32) -> bool {
    let back = Rect::from_min_size(origin, Vec2::new(26.0, 30.0));
    let response = ui
        .interact(back, ui.id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let center = back.center();
    ui.painter().line_segment(
        [center + Vec2::new(3.0, -6.0), center + Vec2::new(-3.0, 0.0)],
        Stroke::new(1.7_f32, color),
    );
    ui.painter().line_segment(
        [center + Vec2::new(-3.0, 0.0), center + Vec2::new(3.0, 6.0)],
        Stroke::new(1.7_f32, color),
    );
    response.clicked()
}

fn truncated_name(ui: &egui::Ui, name: &str, max_width: f32, color: egui::Color32) -> String {
    let font = FontId::proportional(theme::BODY);
    let width = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.into(), font.clone(), color)
            .size()
            .x
    };
    if width(name) <= max_width {
        return name.to_owned();
    }
    for (end, _) in name.char_indices().rev() {
        let candidate = format!("{}...", &name[..end]);
        if width(&candidate) <= max_width {
            return candidate;
        }
    }
    String::new()
}

fn percentage(ui: &egui::Ui, r: Rect, value: &str, size: f32, color: egui::Color32, right: bool) {
    let width = percentage_width(ui, size, color);
    ui.painter().text(
        Pos2::new(
            if right {
                r.right()
            } else {
                r.left() + width / 2.0
            },
            r.center().y,
        ),
        if right {
            Align2::RIGHT_CENTER
        } else {
            Align2::CENTER_CENTER
        },
        value,
        FontId::proportional(size),
        color,
    );
}

fn htop_button(ui: &mut egui::Ui, r: Rect, p: Palette) -> bool {
    let response = ui
        .interact(r, ui.id().with("telemetry-htop"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Open htop");
    if response.hovered() {
        ui.painter().rect_stroke(
            r.shrink(1.0),
            7.0,
            Stroke::new(1.0_f32, faded(p.text, 0.16)),
            egui::StrokeKind::Inside,
        );
    }
    let c = r.center();
    let stroke = Stroke::new(1.6_f32, p.dim);
    ui.painter().rect_stroke(
        Rect::from_min_max(c + Vec2::new(-7.0, -3.0), c + Vec2::new(4.0, 8.0)),
        2.0,
        stroke,
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .line_segment([c + Vec2::new(-1.0, 2.0), c + Vec2::new(7.0, -6.0)], stroke);
    ui.painter()
        .line_segment([c + Vec2::new(2.0, -6.0), c + Vec2::new(7.0, -6.0)], stroke);
    ui.painter()
        .line_segment([c + Vec2::new(7.0, -6.0), c + Vec2::new(7.0, -1.0)], stroke);
    response.clicked()
}

fn telemetry(ui: &mut egui::Ui, r: Rect, p: Palette, data: &mut Data<'_>) {
    let stats = data.system;
    if *data.telemetry_view != TelemetryView::Overview {
        if back_button(ui, r.min, "telemetry-back", p.text) {
            *data.telemetry_view = TelemetryView::Overview;
        }
        label(
            ui,
            Rect::from_min_max(
                r.min + Vec2::new(32.0, 0.0),
                Pos2::new(r.right() - 34.0, r.top() + 30.0),
            ),
            if *data.telemetry_view == TelemetryView::TopRam {
                "Top RAM"
            } else {
                "Top CPU"
            },
            theme::HEADER,
            p.text,
        );
        let button = Rect::from_min_size(
            Pos2::new(r.right() - 26.0, r.top() + 2.0),
            Vec2::new(26.0, 26.0),
        );
        *data.launch_htop |= htop_button(ui, button, p);
        let processes = if *data.telemetry_view == TelemetryView::TopRam {
            &stats.top_ram
        } else {
            &stats.top_cpu
        };
        if processes.is_empty() {
            label(
                ui,
                row(r, 48.0, 24.0),
                "Collecting process data",
                theme::BODY,
                p.dim,
            );
        }
        for (index, process) in processes.iter().take(5).enumerate() {
            let line = row(r, 42.0 + index as f32 * 31.0, 27.0);
            let top_usage = if *data.telemetry_view == TelemetryView::TopRam {
                processes[0].memory_bytes as f32
            } else {
                processes[0].cpu_percent
            };
            let usage = if *data.telemetry_view == TelemetryView::TopRam {
                process.memory_bytes as f32
            } else {
                process.cpu_percent
            };
            let fraction = if top_usage > 0.0 {
                usage / top_usage
            } else {
                0.0
            };
            let bar = Rect::from_min_size(
                line.left_bottom() + Vec2::new(4.0, -2.0),
                Vec2::new(line.width() - 8.0, 2.0),
            );
            ui.painter().rect_filled(bar, 1.0, faded(p.accent, 0.08));
            ui.painter().rect_filled(
                Rect::from_min_size(
                    bar.min,
                    Vec2::new(bar.width() * fraction.clamp(0.0, 1.0), bar.height()),
                ),
                1.0,
                faded(p.accent, 0.65),
            );
            let value = if *data.telemetry_view == TelemetryView::TopRam {
                if process.memory_bytes >= 1_000_000_000 {
                    format!("{:.1} GB", process.memory_bytes as f64 / 1e9)
                } else {
                    format!("{:.0} MB", process.memory_bytes as f64 / 1e6)
                }
            } else {
                format!("{:.0}%", process.cpu_percent)
            };
            let value_width = if *data.telemetry_view == TelemetryView::TopRam {
                ui.painter()
                    .layout_no_wrap("999.9 GB".into(), FontId::proportional(theme::BODY), p.text)
                    .size()
                    .x
            } else {
                percentage_width(ui, theme::BODY, p.text)
            };
            let name_rect = Rect::from_min_max(
                line.min + Vec2::new(4.0, 0.0),
                Pos2::new(line.right() - value_width - 12.0, line.bottom() - 4.0),
            );
            label(
                ui,
                name_rect,
                &truncated_name(ui, &process.name, name_rect.width(), p.text),
                theme::BODY,
                p.text,
            );
            let value_rect = Rect::from_min_max(
                Pos2::new(line.right() - value_width - 4.0, line.top()),
                line.max - Vec2::new(4.0, 4.0),
            );
            if *data.telemetry_view == TelemetryView::TopCpu {
                percentage(ui, value_rect, &value, theme::BODY, p.dim, true);
            } else {
                ui.painter().text(
                    value_rect.right_center(),
                    Align2::RIGHT_CENTER,
                    value,
                    FontId::proportional(theme::BODY),
                    p.dim,
                );
            }
        }
        return;
    }

    let cpu_section = row(r, 0.0, 116.0);
    let cpu_response = ui
        .interact(cpu_section, ui.id().with("telemetry-cpu"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    label(ui, row(r, 0.0, 24.0), "CPU", theme::HEADER, p.text);
    percentage(
        ui,
        row(r, 0.0, 24.0),
        &format!("{:.0}%", stats.cpu_percent),
        theme::BODY,
        p.text,
        true,
    );
    let graph = row(r, 32.0, 80.0);
    ui.painter().rect_filled(graph, 14.0, p.card);
    let plot = graph.shrink(8.0);
    let points: Vec<_> = stats
        .cpu_history
        .iter()
        .enumerate()
        .map(|(i, value)| {
            Pos2::new(
                plot.left() + i as f32 * plot.width() / (system::CPU_HISTORY_LEN - 1) as f32,
                plot.bottom() - value.clamp(0.0, 100.0) / 100.0 * plot.height(),
            )
        })
        .collect();
    if points.len() > 1 {
        ui.painter()
            .add(egui::Shape::line(points, Stroke::new(1.5_f32, p.accent)));
    }
    let ram_section = row(r, 120.0, 58.0);
    let ram_response = ui
        .interact(ram_section, ui.id().with("telemetry-ram"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    label(ui, row(r, 124.0, 22.0), "RAM", theme::BODY, p.text);
    let fraction = if stats.ram_total_bytes == 0 {
        0.0
    } else {
        stats.ram_used_bytes as f32 / stats.ram_total_bytes as f32
    }
    .clamp(0.0, 1.0);
    percentage(
        ui,
        row(r, 124.0, 22.0),
        &format!("{:.0}%", fraction * 100.0),
        theme::BODY,
        p.text,
        true,
    );
    ui.painter().text(
        Pos2::new(r.left(), r.top() + 154.0),
        Align2::LEFT_CENTER,
        format!(
            "{:5.1} / {:5.1} GB",
            stats.ram_used_bytes as f64 / 1e9,
            stats.ram_total_bytes as f64 / 1e9
        ),
        FontId::monospace(theme::CAPTION),
        p.dim,
    );
    let bar = row(r, 165.0, 8.0);
    ui.painter().rect_filled(bar, 4.0, p.track);
    ui.painter().rect_filled(
        Rect::from_min_size(bar.min, Vec2::new(bar.width() * fraction, bar.height())),
        4.0,
        p.accent,
    );
    let button = Rect::from_min_size(
        Pos2::new(
            r.right() - percentage_width(ui, theme::BODY, p.text) - 34.0,
            r.top(),
        ),
        Vec2::new(26.0, 26.0),
    );
    *data.launch_htop |= htop_button(ui, button, p);
    if cpu_response.clicked() {
        *data.telemetry_view = TelemetryView::TopCpu;
    }
    if ram_response.clicked() {
        *data.telemetry_view = TelemetryView::TopRam;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Appearance;

    #[test]
    fn bluetooth_split_tile_keeps_toggle_and_chevron_clicks_separate() {
        let tile = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(160.0, 48.0));
        let click = |pos: Pos2| {
            let ctx = egui::Context::default();
            let mut result = (false, false);
            for pressed in [None, Some(true), Some(false)] {
                let mut events = vec![egui::Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let hit = quick_tile(
                                ui,
                                tile,
                                "Bluetooth",
                                None,
                                "bluetooth",
                                false,
                                true,
                                true,
                                Palette::for_appearance(&Appearance::default(), 1.0),
                                &HashMap::new(),
                            );
                            if pressed == Some(false) {
                                result = hit;
                            }
                        });
                    },
                );
            }
            result
        };
        assert_eq!(click(Pos2::new(80.0, 44.0)), (true, false));
        assert_eq!(click(Pos2::new(163.0, 44.0)), (false, true));
    }

    fn track() -> media::Snapshot {
        media::Snapshot {
            player: "org.mpris.MediaPlayer2.test".into(),
            title: "Một bản nhạc rất dài ".repeat(200),
            artist: "Artist ".repeat(200),
            status: media::PlaybackStatus::Playing,
            art_url: None,
            volume_percent: Some(60),
            volume_target: Some(media::VolumeTarget::Mpris {
                player: "org.mpris.MediaPlayer2.test".into(),
            }),
            can_play_pause: true,
            can_previous: true,
            can_next: true,
            position_us: Some(5_000_000),
            length_us: Some(120_000_000),
            track_id: Some("/track/one".try_into().unwrap()),
            can_seek: true,
        }
    }

    #[test]
    fn long_media_text_stays_inside_fixed_card_and_above_bottom_strip() {
        let ctx = egui::Context::default();
        let (status_tx, _) = std::sync::mpsc::channel();
        let (media_tx, _) = std::sync::mpsc::channel();
        let card = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(384.0, height("media")));
        let clip = dashboard::content_rect(card).unwrap();
        let media = [track()];
        let mut selected = Some(media[0].player.clone());
        let art = HashMap::new();
        let mut telemetry_view = TelemetryView::Overview;
        let mut launch_htop = false;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show(
                        ui,
                        "media",
                        card,
                        384.0,
                        Palette::for_appearance(&Appearance::default(), 1.0),
                        Data {
                            status: &status::Snapshot::default(),
                            battery: None,
                            media: &media,
                            media_selected: &mut selected,
                            media_text: None,
                            art: &art,
                            system: &system::Snapshot::default(),
                            telemetry_view: &mut telemetry_view,
                            launch_htop: &mut launch_htop,
                            status_commands: &status_tx,
                            media_commands: &media_tx,
                            symbols: &HashMap::new(),
                        },
                        true,
                        true,
                    );
                });
            },
        );
        let mut labels = 0;
        for shape in output.shapes {
            if let egui::Shape::Text(text) = shape.shape {
                if text.galley.job.text.starts_with("Một")
                    || text.galley.job.text.starts_with("Artist")
                {
                    labels += 1;
                    assert!(text.galley.size().x <= clip.width() + 0.1);
                    assert!(clip.contains_rect(shape.clip_rect));
                    assert!(text.pos.y + text.galley.size().y <= clip.bottom());
                }
            }
        }
        assert_eq!(labels, 2);
    }

    #[test]
    fn custom_volume_percentage_fits_inside_media_card() {
        let ctx = egui::Context::default();
        let (status_tx, _) = std::sync::mpsc::channel();
        let (media_tx, _) = std::sync::mpsc::channel();
        let card = Rect::from_min_size(
            Pos2::new(20.0, 20.0),
            Vec2::new(384.0, media_height(1, false)),
        );
        let mut source = track();
        source.volume_percent = Some(100);
        let media = [source];
        let mut selected = Some(media[0].player.clone());
        let art = HashMap::new();
        let mut telemetry_view = TelemetryView::Overview;
        let mut launch_htop = false;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show(
                        ui,
                        "media",
                        card,
                        384.0,
                        Palette::for_appearance(&Appearance::default(), 1.0),
                        Data {
                            status: &status::Snapshot::default(),
                            battery: None,
                            media: &media,
                            media_selected: &mut selected,
                            media_text: None,
                            art: &art,
                            system: &system::Snapshot::default(),
                            telemetry_view: &mut telemetry_view,
                            launch_htop: &mut launch_htop,
                            status_commands: &status_tx,
                            media_commands: &media_tx,
                            symbols: &HashMap::new(),
                        },
                        true,
                        true,
                    );
                });
            },
        );
        let percentage = output
            .shapes
            .into_iter()
            .find_map(|shape| {
                if let egui::Shape::Text(text) = shape.shape {
                    (text.galley.job.text == "100%").then_some((
                        text.pos,
                        text.galley.size(),
                        shape.clip_rect,
                    ))
                } else {
                    None
                }
            })
            .expect("custom volume percentage");
        assert!(percentage
            .2
            .contains_rect(Rect::from_min_size(percentage.0, percentage.1)));
    }

    #[test]
    fn custom_volume_sends_the_selected_source_target() {
        let ctx = egui::Context::default();
        let (status_tx, _) = std::sync::mpsc::channel();
        let (media_tx, media_rx) = std::sync::mpsc::channel();
        let card = Rect::from_min_size(
            Pos2::new(20.0, 20.0),
            Vec2::new(384.0, media_height(1, false)),
        );
        let media = [track()];
        let mut selected = Some(media[0].player.clone());
        let art = HashMap::new();
        let mut telemetry_view = TelemetryView::Overview;
        let mut launch_htop = false;
        let pos = card.min + Vec2::new(180.0, 95.0);
        for pressed in [None, Some(true), Some(false), None] {
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(
                            ui,
                            "media",
                            card,
                            384.0,
                            Palette::for_appearance(&Appearance::default(), 1.0),
                            Data {
                                status: &status::Snapshot::default(),
                                battery: None,
                                media: &media,
                                media_selected: &mut selected,
                                media_text: None,
                                art: &art,
                                system: &system::Snapshot::default(),
                                telemetry_view: &mut telemetry_view,
                                launch_htop: &mut launch_htop,
                                status_commands: &status_tx,
                                media_commands: &media_tx,
                                symbols: &HashMap::new(),
                            },
                            true,
                            true,
                        );
                    });
                },
            );
        }
        assert!(matches!(media_rx.try_recv(), Ok(media::Command::SetVolume {
            target: media::VolumeTarget::Mpris { player }, percent,
        }) if player == media[0].player && percent > 0 && percent < 150));
        assert!(media_rx.try_recv().is_err());
    }

    #[test]
    fn expanded_buttons_dispatch_once_on_release() {
        for id in ["media", "system_stats"] {
            let ctx = egui::Context::default();
            let (status_tx, status_rx) = std::sync::mpsc::channel();
            let (media_tx, media_rx) = std::sync::mpsc::channel();
            let card = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(384.0, height(id)));
            let pos = card.min
                + Vec2::new(
                    if id == "media" { 137.0 } else { 50.0 },
                    if id == "media" { 139.0 } else { 192.0 },
                );
            let mut status = status::Snapshot::default();
            status.compact_ready = true;
            status.wifi.available = true;
            let media = [track()];
            let mut selected = Some(media[0].player.clone());
            let art = HashMap::new();
            let mut telemetry_view = TelemetryView::Overview;
            let mut launch_htop = false;
            for pressed in [None, Some(true), Some(false), None] {
                let mut events = vec![egui::Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            show(
                                ui,
                                id,
                                card,
                                384.0,
                                Palette::for_appearance(&Appearance::default(), 1.0),
                                Data {
                                    status: &status,
                                    battery: None,
                                    media: &media,
                                    media_selected: &mut selected,
                                    media_text: None,
                                    art: &art,
                                    system: &system::Snapshot::default(),
                                    telemetry_view: &mut telemetry_view,
                                    launch_htop: &mut launch_htop,
                                    status_commands: &status_tx,
                                    media_commands: &media_tx,
                                    symbols: &HashMap::new(),
                                },
                                true,
                                true,
                            );
                        });
                    },
                );
            }
            if id == "media" {
                assert!(matches!(
                    media_rx.try_recv(),
                    Ok(media::Command::Previous { .. })
                ));
                assert!(media_rx.try_recv().is_err());
            } else {
                assert!(matches!(
                    status_rx.try_recv(),
                    Ok(status::Request::SetWifi(true))
                ));
                assert!(status_rx.try_recv().is_err());
            }
        }
    }

    #[test]
    fn telemetry_sections_open_process_views_and_return() {
        fn frame(
            ctx: &egui::Context,
            card: Rect,
            stats: &system::Snapshot,
            view: &mut TelemetryView,
            launch: &mut bool,
            pos: Pos2,
            pressed: Option<bool>,
        ) {
            let (status_tx, _) = std::sync::mpsc::channel();
            let (media_tx, _) = std::sync::mpsc::channel();
            let mut selected = None;
            let art = HashMap::new();
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(
                            ui,
                            "telemetry",
                            card,
                            384.0,
                            Palette::for_appearance(&Appearance::default(), 1.0),
                            Data {
                                status: &status::Snapshot::default(),
                                battery: None,
                                media: &[],
                                media_selected: &mut selected,
                                media_text: None,
                                art: &art,
                                system: stats,
                                telemetry_view: view,
                                launch_htop: launch,
                                status_commands: &status_tx,
                                media_commands: &media_tx,
                                symbols: &HashMap::new(),
                            },
                            true,
                            true,
                        );
                    });
                },
            );
        }

        fn click(
            ctx: &egui::Context,
            card: Rect,
            stats: &system::Snapshot,
            view: &mut TelemetryView,
            launch: &mut bool,
            pos: Pos2,
        ) {
            for pressed in [None, Some(true), Some(false)] {
                frame(ctx, card, stats, view, launch, pos, pressed);
            }
        }

        let ctx = egui::Context::default();
        let card =
            Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(384.0, height("telemetry")));
        let stats = system::Snapshot::default();
        let mut view = TelemetryView::Overview;
        let mut launch = false;
        let content = card.min + Vec2::splat(theme::PANEL_INSET);
        click(
            &ctx,
            card,
            &stats,
            &mut view,
            &mut launch,
            content + Vec2::new(290.0, 13.0),
        );
        assert!(launch);
        assert!(view == TelemetryView::Overview);
        launch = false;
        click(
            &ctx,
            card,
            &stats,
            &mut view,
            &mut launch,
            content + Vec2::new(60.0, 70.0),
        );
        assert!(view == TelemetryView::TopCpu);
        click(
            &ctx,
            card,
            &stats,
            &mut view,
            &mut launch,
            content + Vec2::new(13.0, 15.0),
        );
        assert!(view == TelemetryView::Overview);
        click(
            &ctx,
            card,
            &stats,
            &mut view,
            &mut launch,
            content + Vec2::new(60.0, 140.0),
        );
        assert!(view == TelemetryView::TopRam);
        click(
            &ctx,
            card,
            &stats,
            &mut view,
            &mut launch,
            content + Vec2::new(338.0, 15.0),
        );
        assert!(launch);
    }
}
