use crate::collectors::system::Snapshot;
use crate::config::{Appearance, Config, ConfigStore};
use crate::platform::x11::{Monitor, PointerZones, X11Platform};
use chrono::Local;
use eframe::egui::{self, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use x11rb::protocol::xproto::Rectangle;

struct Island {
    id: String,
    text: String,
    rect: Rect,
}

pub struct BarApp {
    config: ConfigStore,
    platform: X11Platform,
    stats_receiver: mpsc::Receiver<Snapshot>,
    refresh_interval: Arc<AtomicU64>,
    snapshot: Snapshot,
    attached: bool,
    last_config_poll: Instant,
    last_window_poll: Instant,
    left_keep_open_at: Option<Instant>,
    last_pointer_zones: PointerZones,
    pointer_query_failed: bool,
    occluded: bool,
    hidden: f32,
    last_frame: Instant,
    last_scale: f32,
}

impl BarApp {
    pub fn new(
        config: ConfigStore,
        platform: X11Platform,
        stats_receiver: mpsc::Receiver<Snapshot>,
        refresh_interval: Arc<AtomicU64>,
    ) -> Self {
        let now = Instant::now();
        Self {
            config,
            platform,
            stats_receiver,
            refresh_interval,
            snapshot: Snapshot::default(),
            attached: false,
            last_config_poll: now,
            last_window_poll: now,
            left_keep_open_at: None,
            last_pointer_zones: PointerZones::default(),
            pointer_query_failed: false,
            occluded: false,
            hidden: 0.0,
            last_frame: now,
            last_scale: 0.0,
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(snapshot) = self.stats_receiver.try_recv() {
            self.snapshot = snapshot;
        }
        if self.last_config_poll.elapsed() >= Duration::from_millis(500) {
            self.last_config_poll = Instant::now();
            if self.config.poll() {
                let config = &self.config.current;
                self.refresh_interval.store(
                    config.modules.system_stats.refresh_interval_ms,
                    Ordering::Relaxed,
                );
                match self.platform.select_monitor(&config.behavior.monitor) {
                    Ok(_) => {
                        position_window(ctx, self.platform.monitor, config);
                        if let Err(error) =
                            self.platform.update_strut(config, ctx.pixels_per_point())
                        {
                            eprintln!("khoai-bar: strut update failed: {error}");
                        }
                    }
                    Err(error) => eprintln!("khoai-bar: monitor update failed: {error}"),
                }
            }
        }
        if self.config.current.behavior.hide_mode == "smart"
            && self.last_window_poll.elapsed() >= Duration::from_millis(500)
        {
            self.last_window_poll = Instant::now();
            match self.platform.has_maximized_window() {
                Ok(occluded) => self.occluded = occluded,
                Err(error) => eprintln!("khoai-bar: window state check failed: {error}"),
            }
        }
    }

    fn attach(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.attached {
            return;
        }
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let window = match handle.as_raw() {
            RawWindowHandle::Xlib(handle) => handle.window as u32,
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            _ => {
                eprintln!("khoai-bar: X11 window handle unavailable");
                return;
            }
        };
        match self
            .platform
            .attach(window, &self.config.current, ctx.pixels_per_point())
        {
            Ok(()) => self.attached = true,
            Err(error) => eprintln!("khoai-bar: X11 dock setup failed: {error}"),
        }
    }

    fn label(&self, module: &str) -> Option<String> {
        let modules = &self.config.current.modules;
        match module {
            "launcher" if modules.launcher.enabled => Some(modules.launcher.label.clone()),
            "clock" if modules.clock.enabled => {
                Some(Local::now().format(&modules.clock.format).to_string())
            }
            "system_stats" if modules.system_stats.enabled => {
                let mut parts = Vec::new();
                if modules.system_stats.show_cpu {
                    parts.push(format!("CPU {:.0}%", self.snapshot.cpu_percent));
                }
                if modules.system_stats.show_ram {
                    let gb = 1024.0 * 1024.0 * 1024.0;
                    parts.push(format!(
                        "RAM {:.1}/{:.1} GB",
                        self.snapshot.ram_used_bytes as f64 / gb,
                        self.snapshot.ram_total_bytes as f64 / gb
                    ));
                }
                (!parts.is_empty()).then(|| parts.join("  "))
            }
            _ => None,
        }
    }

    fn islands(&self, ui: &egui::Ui, y: f32) -> Vec<Island> {
        let config = &self.config.current;
        let gap = config.appearance.island_gap;
        let width = ui.available_width();
        let font = FontId::proportional(14.0);
        let color = Color32::WHITE;
        let make_group = |names: &[String]| -> Vec<(String, String, f32)> {
            names
                .iter()
                .filter_map(|name| {
                    self.label(name).map(|text| {
                        let text_width = ui
                            .painter()
                            .layout_no_wrap(text.clone(), font.clone(), color)
                            .size()
                            .x;
                        (name.clone(), text, text_width + 32.0)
                    })
                })
                .collect()
        };
        let left = make_group(&config.layout.left);
        let center = make_group(&config.layout.center);
        let right = make_group(&config.layout.right);
        let group_width = |group: &[(String, String, f32)]| -> f32 {
            group.iter().map(|(_, _, width)| *width).sum::<f32>()
                + gap * group.len().saturating_sub(1) as f32
        };
        let left_width = group_width(&left);
        let center_width = group_width(&center);
        let right_width = group_width(&right);
        let padding = 12.0;
        let center_start = ((width - center_width) / 2.0)
            .max(padding + left_width + gap)
            .min(
                (width - padding - right_width - gap - center_width)
                    .max(padding + left_width + gap),
            );
        let mut islands = Vec::new();
        for (group, start) in [
            (left, padding),
            (center, center_start),
            (right, width - padding - right_width),
        ] {
            let mut x = start;
            for (id, text, item_width) in group {
                let rect = Rect::from_min_size(
                    Pos2::new(x, y),
                    Vec2::new(item_width, config.appearance.bar_height),
                );
                islands.push(Island { id, text, rect });
                x += item_width + gap;
            }
        }
        islands
    }

    fn update_input_shape(&mut self, ctx: &egui::Context, islands: &[Island], slide_y: f32) {
        let scale = ctx.pixels_per_point();
        let height = window_height(&self.config.current);
        let width = self.platform.monitor.width as f32 / scale;
        let mut rects: Vec<Rectangle> = if self.hidden >= 1.0 {
            Vec::new()
        } else {
            islands
                .iter()
                .filter_map(|island| {
                    let stationary = island.rect.translate(Vec2::new(0.0, -slide_y));
                    let clipped = stationary
                        .intersect(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height)));
                    if clipped.width() <= 0.0 || clipped.height() <= 0.0 {
                        return None;
                    }
                    Some(Rectangle {
                        x: (clipped.min.x * scale).round() as i16,
                        y: (clipped.min.y * scale).round() as i16,
                        width: (clipped.width() * scale).ceil() as u16,
                        height: (clipped.height() * scale).ceil() as u16,
                    })
                })
                .collect()
        };
        if self.config.current.behavior.hide_mode != "always" && self.hidden > 0.0 {
            let trigger = self.config.current.behavior.trigger_height_px as f32 / scale;
            rects.push(Rectangle {
                x: 0,
                y: ((height - trigger) * scale).round() as i16,
                width: self.platform.monitor.width,
                height: (trigger * scale).ceil() as u16,
            });
        }
        if let Err(error) = self.platform.set_input_rects(&rects) {
            eprintln!("khoai-bar: input shape update failed: {error}");
        }
    }
}

impl eframe::App for BarApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.attach(ctx, frame);
        self.poll(ctx);
        let scale = ctx.pixels_per_point();
        if (scale - self.last_scale).abs() > f32::EPSILON {
            self.last_scale = scale;
            position_window(ctx, self.platform.monitor, &self.config.current);
            if let Err(error) = self.platform.update_strut(&self.config.current, scale) {
                eprintln!("khoai-bar: strut update failed: {error}");
            }
        }
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let config = &self.config.current;
        let height = window_height(config);
        let should_hide = match config.behavior.hide_mode.as_str() {
            "always" => false,
            "autohide" => true,
            _ => self.occluded,
        };
        if should_hide {
            match self.platform.pointer_zones(config, scale) {
                Ok(zones) => {
                    self.last_pointer_zones = zones;
                    self.pointer_query_failed = false;
                }
                Err(error) if !self.pointer_query_failed => {
                    eprintln!("khoai-bar: pointer query failed: {error}");
                    self.pointer_query_failed = true;
                }
                Err(_) => {}
            }
        }
        let target = visibility_target(
            self.hidden,
            should_hide,
            self.last_pointer_zones,
            &mut self.left_keep_open_at,
            now,
            Duration::from_millis(config.behavior.hide_delay_ms),
        );
        let step = dt / 0.22;
        if self.hidden < target {
            self.hidden = (self.hidden + step).min(target);
        }
        if self.hidden > target {
            self.hidden = (self.hidden - step).max(target);
        }
        let eased = self.hidden * self.hidden * (3.0 - 2.0 * self.hidden);
        let y = eased * height;

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let islands = self.islands(ui, y);
                let appearance = &self.config.current.appearance;
                let bg = parse_color(&appearance.bg_color, Color32::from_rgb(24, 24, 37));
                let text = parse_color(&appearance.text_color, Color32::from_rgb(205, 214, 244));
                let accent =
                    parse_color(&appearance.accent_color, Color32::from_rgb(180, 190, 254));
                let fill = with_alpha(bg, appearance.bg_alpha);
                let stroke = Stroke::new(
                    appearance.border_width,
                    with_alpha(accent, appearance.border_alpha),
                );
                for island in &islands {
                    let response = ui.interact(
                        island.rect,
                        Id::new((&island.id, island.rect.min.x as i32)),
                        Sense::click(),
                    );
                    ui.painter()
                        .rect_filled(island.rect, appearance.corner_radius, fill);
                    if response.hovered() {
                        ui.painter().rect_filled(
                            island.rect,
                            appearance.corner_radius,
                            with_alpha(accent, 0.12),
                        );
                    }
                    ui.painter().rect_stroke(
                        island.rect,
                        appearance.corner_radius,
                        stroke,
                        StrokeKind::Inside,
                    );
                    ui.painter().text(
                        island.rect.center(),
                        egui::Align2::CENTER_CENTER,
                        &island.text,
                        FontId::proportional(14.0),
                        text,
                    );
                    if response.secondary_clicked() {
                        eprintln!("khoai-bar: settings hook: {}", island.id);
                    }
                }
                self.update_input_shape(ctx, &islands, y);
            });
        ctx.request_repaint_after(if should_hide || self.hidden != target {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(250)
        });
    }
}

fn visibility_target(
    hidden: f32,
    should_hide: bool,
    zones: PointerZones,
    left_keep_open_at: &mut Option<Instant>,
    now: Instant,
    delay: Duration,
) -> f32 {
    if !should_hide || (zones.keep_open && hidden < 1.0) || zones.trigger {
        *left_keep_open_at = None;
        return 0.0;
    }
    if hidden >= 1.0 {
        *left_keep_open_at = None;
        return 1.0;
    }
    let left_at = left_keep_open_at.get_or_insert(now);
    if now.duration_since(*left_at) >= delay {
        1.0
    } else {
        0.0
    }
}

fn parse_color(hex: &str, fallback: Color32) -> Color32 {
    let Some(hex) = hex.strip_prefix('#') else {
        return fallback;
    };
    if hex.len() != 6 {
        return fallback;
    }
    u32::from_str_radix(hex, 16)
        .map(|value| Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8))
        .unwrap_or(fallback)
}

fn with_alpha(color: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

pub fn window_height(config: &Config) -> f32 {
    let Appearance {
        bar_height,
        bottom_margin,
        ..
    } = &config.appearance;
    bar_height + bottom_margin
}

fn position_window(ctx: &egui::Context, monitor: Monitor, config: &Config) {
    let scale = ctx.pixels_per_point();
    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
        monitor.x as f32 / scale,
        (monitor.y as f32 + monitor.height as f32) / scale - window_height(config),
    )));
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
        monitor.width as f32 / scale,
        window_height(config),
    )));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visibility_waits_after_leaving_keep_open_and_cancels_on_return() {
        let now = Instant::now();
        let delay = Duration::from_millis(200);
        let outside = PointerZones::default();
        let inside = PointerZones {
            trigger: false,
            keep_open: true,
        };
        let mut left_at = None;

        assert_eq!(
            visibility_target(0.0, true, outside, &mut left_at, now, delay),
            0.0
        );
        assert_eq!(left_at, Some(now));
        assert_eq!(
            visibility_target(0.0, true, inside, &mut left_at, now + delay, delay,),
            0.0
        );
        assert_eq!(left_at, None);
        assert_eq!(
            visibility_target(0.0, true, outside, &mut left_at, now + delay, delay,),
            0.0
        );
        assert_eq!(
            visibility_target(0.5, true, outside, &mut left_at, now + delay * 2, delay,),
            1.0
        );
        assert_eq!(
            visibility_target(0.5, true, inside, &mut left_at, now + delay * 2, delay,),
            0.0
        );
    }

    #[test]
    fn hidden_bar_opens_only_from_trigger_zone() {
        let now = Instant::now();
        let delay = Duration::from_millis(200);
        let mut left_at = None;
        assert_eq!(
            visibility_target(
                1.0,
                true,
                PointerZones {
                    trigger: false,
                    keep_open: true,
                },
                &mut left_at,
                now,
                delay,
            ),
            1.0
        );
        assert_eq!(
            visibility_target(
                1.0,
                true,
                PointerZones {
                    trigger: true,
                    keep_open: true,
                },
                &mut left_at,
                now,
                delay,
            ),
            0.0
        );
    }
}
