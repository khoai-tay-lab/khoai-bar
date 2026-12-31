use crate::collectors::system::Snapshot;
use crate::collectors::{fish, media, power};
use crate::config::{Appearance, Config, ConfigStore};
use crate::platform::x11::{Monitor, PointerZones, X11Platform};
use crate::theme::gtk;
use crate::ui::dashboard::{self, DashboardState, Icon};
use crate::ui::settings::{self, Action, PanelState};
use chrono::Local;
use eframe::egui::{
    self, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, ViewportId,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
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
    media_receiver: mpsc::Receiver<Option<media::Snapshot>>,
    media_commands: mpsc::Sender<media::Command>,
    media_snapshot: Option<media::Snapshot>,
    battery_receiver: mpsc::Receiver<Option<power::Snapshot>>,
    battery_snapshot: Option<power::Snapshot>,
    fish_receiver: mpsc::Receiver<bool>,
    fish_request: mpsc::Sender<fish::Request>,
    fish_running: bool,
    dashboard: Arc<Mutex<DashboardState>>,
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
    panel: Arc<Mutex<PanelState>>,
    panel_revision: u64,
}

impl BarApp {
    pub fn new(
        config: ConfigStore,
        platform: X11Platform,
        stats_receiver: mpsc::Receiver<Snapshot>,
        refresh_interval: Arc<AtomicU64>,
    ) -> Self {
        let now = Instant::now();
        let (media_receiver, media_commands) = media::spawn();
        let battery_receiver = power::spawn();
        let (fish_receiver, fish_request) =
            fish::spawn(config.current.modules.khoai_fish.command.clone());
        Self {
            panel: Arc::new(Mutex::new(PanelState::new(config.current.clone()))),
            panel_revision: 0,
            config,
            platform,
            stats_receiver,
            refresh_interval,
            snapshot: Snapshot::default(),
            media_receiver,
            dashboard: Arc::new(Mutex::new(DashboardState::new(media_commands.clone()))),
            media_commands,
            media_snapshot: None,
            battery_receiver,
            battery_snapshot: None,
            fish_receiver,
            fish_request,
            fish_running: false,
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
        while let Ok(snapshot) = self.media_receiver.try_recv() {
            self.media_snapshot = snapshot.clone();
            self.dashboard
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .media = snapshot;
        }
        while let Ok(snapshot) = self.battery_receiver.try_recv() {
            self.battery_snapshot = snapshot;
        }
        while let Ok(running) = self.fish_receiver.try_recv() {
            self.fish_running = running;
        }
        if self.last_config_poll.elapsed() >= Duration::from_millis(500) {
            self.last_config_poll = Instant::now();
            if self.config.poll() {
                self.apply_runtime_config(ctx);
                let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
                panel.config = self.config.current.clone();
                panel.revision = panel.revision.wrapping_add(1);
                self.panel_revision = panel.revision;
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

    fn apply_runtime_config(&mut self, ctx: &egui::Context) {
        let config = &self.config.current;
        let _ = self.fish_request.send(fish::Request::SetCommand(
            config.modules.khoai_fish.command.clone(),
        ));
        self.refresh_interval.store(
            config.modules.system_stats.refresh_interval_ms,
            Ordering::Relaxed,
        );
        match self.platform.select_monitor(&config.behavior.monitor) {
            Ok(_) => {
                position_window(ctx, self.platform.monitor, config);
                if let Err(error) = self.platform.update_strut(config, ctx.pixels_per_point()) {
                    eprintln!("khoai-bar: strut update failed: {error}");
                }
            }
            Err(error) => eprintln!("khoai-bar: monitor update failed: {error}"),
        }
    }

    fn process_panel(&mut self, ctx: &egui::Context) {
        let (next, actions) = {
            let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
            let next = if panel.revision != self.panel_revision {
                self.panel_revision = panel.revision;
                Some(panel.config.clone())
            } else {
                None
            };
            (next, std::mem::take(&mut panel.actions))
        };
        if let Some(mut config) = next {
            config.sanitize();
            self.config.current = config;
            self.apply_runtime_config(ctx);
        }
        for action in actions {
            let result = match action {
                Action::Save => {
                    let saved = self.config.save();
                    saved.and_then(|_| {
                        if self.config.current.theme.sync_gtk {
                            gtk::apply(&self.config.current.appearance)
                        } else {
                            Ok(())
                        }
                    })
                }
                Action::Revert => {
                    self.config.reload();
                    self.apply_runtime_config(ctx);
                    let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
                    panel.config = self.config.current.clone();
                    panel.revision = panel.revision.wrapping_add(1);
                    self.panel_revision = panel.revision;
                    Ok(())
                }
                Action::Reset => Ok(()),
                Action::ApplyGtk => gtk::apply(&self.config.current.appearance),
                Action::RemoveGtk => gtk::remove(),
            };
            let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
            panel.status = Some(match result {
                Ok(()) => match action {
                    Action::Save => "Configuration saved".into(),
                    Action::Revert => "Configuration reloaded".into(),
                    Action::Reset => "Defaults previewed".into(),
                    Action::ApplyGtk => "GTK theme applied".into(),
                    Action::RemoveGtk => "GTK theme removed".into(),
                },
                Err(error) => format!("Operation failed: {error}"),
            });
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
                (self.battery_data().is_some() || !parts.is_empty()).then(|| parts.join("  "))
            }
            "media" if modules.media.enabled => self.media_snapshot.as_ref().map(|track| {
                let title = if track.title.is_empty() {
                    "Untitled track"
                } else {
                    &track.title
                };
                truncate_title(title, modules.media.max_title_len)
            }),
            "khoai_fish" if modules.khoai_fish.enabled => Some("Fish".into()),
            _ => None,
        }
    }

    fn battery_data(&self) -> Option<power::Snapshot> {
        self.config
            .current
            .modules
            .battery
            .enabled
            .then_some(self.battery_snapshot)
            .flatten()
    }

    fn stats_parts(&self) -> (Option<String>, Option<String>) {
        let options = &self.config.current.modules.system_stats;
        let cpu = options
            .show_cpu
            .then(|| format!("CPU {:.0}%", self.snapshot.cpu_percent));
        let ram = options.show_ram.then(|| {
            let gb = 1024.0 * 1024.0 * 1024.0;
            format!(
                "RAM {:.1}/{:.1} GB",
                self.snapshot.ram_used_bytes as f64 / gb,
                self.snapshot.ram_total_bytes as f64 / gb
            )
        });
        (cpu, ram)
    }

    fn stats_width(&self, ui: &egui::Ui) -> f32 {
        let (cpu, ram) = self.stats_parts();
        let options = &self.config.current.modules.system_stats;
        let font = FontId::proportional(14.0);
        let width = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.into(), font.clone(), Color32::WHITE)
                .size()
                .x
        };
        let mut content = 0.0;
        if let Some(cpu) = cpu {
            content += width(&cpu);
            if options.show_sparkline {
                content += 6.0 + 42.0;
            }
        }
        if let Some(ram) = ram {
            if content > 0.0 {
                content += 12.0;
            }
            if options.show_ram_ring {
                content += 14.0 + 6.0;
            }
            content += width(&ram);
        }
        if let Some(battery) = self.battery_data() {
            if content > 0.0 {
                content += 12.0;
            }
            content += 23.0 + width(&format!("{:.0}%", battery.percentage));
        }
        content + 32.0
    }

    fn paint_stats(&self, ui: &egui::Ui, rect: Rect, text_color: Color32, accent: Color32) {
        let (cpu, ram) = self.stats_parts();
        let options = &self.config.current.modules.system_stats;
        let painter = ui.painter();
        let mut x = rect.left() + 16.0;
        let center_y = rect.center().y;
        let font = FontId::proportional(14.0);
        if let Some(label) = cpu {
            let width = painter
                .layout_no_wrap(label.clone(), font.clone(), text_color)
                .size()
                .x;
            painter.text(
                Pos2::new(x, center_y),
                egui::Align2::LEFT_CENTER,
                label,
                font.clone(),
                text_color,
            );
            x += width;
            if options.show_sparkline {
                x += 6.0;
                let graph =
                    Rect::from_center_size(Pos2::new(x + 21.0, center_y), Vec2::new(42.0, 15.0));
                let count = self.snapshot.cpu_history.len();
                if count > 1 {
                    let points: Vec<Pos2> = self
                        .snapshot
                        .cpu_history
                        .iter()
                        .enumerate()
                        .map(|(index, value)| {
                            Pos2::new(
                                graph.left() + index as f32 * graph.width() / (count - 1) as f32,
                                graph.bottom() - value.clamp(0.0, 100.0) / 100.0 * graph.height(),
                            )
                        })
                        .collect();
                    painter.add(egui::Shape::line(points, Stroke::new(1.6_f32, accent)));
                }
                x += 42.0;
            }
        }
        if let Some(label) = ram {
            if x > rect.left() + 16.0 {
                x += 12.0;
            }
            if options.show_ram_ring {
                let center = Pos2::new(x + 7.0, center_y);
                painter.circle_stroke(
                    center,
                    6.0,
                    Stroke::new(2.0_f32, accent.gamma_multiply(0.25)),
                );
                let fraction = if self.snapshot.ram_total_bytes == 0 {
                    0.0
                } else {
                    self.snapshot.ram_used_bytes as f32 / self.snapshot.ram_total_bytes as f32
                }
                .clamp(0.0, 1.0);
                if fraction > 0.0 {
                    let steps = ((fraction * 32.0).ceil() as usize).max(2);
                    let points: Vec<Pos2> = (0..=steps)
                        .map(|index| {
                            let angle = -std::f32::consts::FRAC_PI_2
                                + std::f32::consts::TAU * fraction * index as f32 / steps as f32;
                            Pos2::new(center.x + angle.cos() * 6.0, center.y + angle.sin() * 6.0)
                        })
                        .collect();
                    painter.add(egui::Shape::line(points, Stroke::new(2.0_f32, accent)));
                }
                x += 20.0;
            }
            painter.text(
                Pos2::new(x, center_y),
                egui::Align2::LEFT_CENTER,
                label.clone(),
                font.clone(),
                text_color,
            );
            x += painter
                .layout_no_wrap(label, font.clone(), text_color)
                .size()
                .x;
        }
        if let Some(battery) = self.battery_data() {
            if x > rect.left() + 16.0 {
                x += 12.0;
            }
            let outline = Rect::from_min_size(Pos2::new(x, center_y - 6.0), Vec2::new(16.0, 12.0));
            painter.rect_stroke(
                outline,
                2.0,
                Stroke::new(1.2_f32, text_color),
                StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x + 16.0, center_y - 2.0), Vec2::new(2.0, 4.0)),
                0.5,
                text_color,
            );
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(x + 2.0, center_y - 4.0),
                    Vec2::new(12.0 * (battery.percentage as f32 / 100.0), 8.0),
                ),
                1.0,
                accent,
            );
            x += 23.0;
            painter.text(
                Pos2::new(x, center_y),
                egui::Align2::LEFT_CENTER,
                format!("{:.0}%", battery.percentage),
                font,
                text_color,
            );
            if battery.charging {
                painter.circle_filled(Pos2::new(x - 18.0, center_y), 1.5, text_color);
            }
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
                .filter(|name| name.as_str() != "settings")
                .filter_map(|name| {
                    self.label(name).map(|text| {
                        let text_width = ui
                            .painter()
                            .layout_no_wrap(text.clone(), font.clone(), color)
                            .size()
                            .x;
                        let item_width = match name.as_str() {
                            "system_stats" => self.stats_width(ui),
                            "media" => text_width + 66.0,
                            "khoai_fish" => text_width + 46.0,
                            _ => text_width + 32.0,
                        };
                        (name.clone(), text, item_width)
                    })
                })
                .collect()
        };
        let mut left_names = config.layout.left.clone();
        let mut right_names = config.layout.right.clone();
        let placed = |name: &str| {
            [
                &config.layout.left,
                &config.layout.center,
                &config.layout.right,
            ]
            .iter()
            .any(|group| group.iter().any(|item| item == name))
        };
        if !placed("media") {
            left_names.push("media".into());
        }
        if !placed("khoai_fish") {
            right_names.push("khoai_fish".into());
        }
        let left = make_group(&left_names);
        let center = make_group(&config.layout.center);
        let mut right = make_group(&right_names);
        right.push((
            "settings".into(),
            String::new(),
            config.appearance.bar_height,
        ));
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
        self.process_panel(ctx);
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
                    let response = if island.id == "settings" {
                        response.on_hover_text(
                            "Left-click: Ubuntu Settings | Right-click: Taskbar Settings",
                        )
                    } else {
                        response
                    };
                    let radius = if island.id == "settings" {
                        island.rect.height() / 2.0
                    } else {
                        appearance.corner_radius
                    };
                    ui.painter().rect_filled(island.rect, radius, fill);
                    if response.hovered() {
                        ui.painter()
                            .rect_filled(island.rect, radius, with_alpha(accent, 0.12));
                    }
                    ui.painter().rect_stroke(
                        island.rect,
                        radius,
                        if island.id == "settings" && response.hovered() {
                            Stroke::new(
                                appearance.border_width.max(1.0),
                                with_alpha(accent, (appearance.border_alpha + 0.25).min(1.0)),
                            )
                        } else {
                            stroke
                        },
                        StrokeKind::Inside,
                    );
                    if island.id == "system_stats" {
                        self.paint_stats(ui, island.rect, text, accent);
                    } else if island.id == "media" {
                        ui.painter().text(
                            Pos2::new(island.rect.left() + 16.0, island.rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &island.text,
                            FontId::proportional(14.0),
                            text,
                        );
                        let button = Rect::from_center_size(
                            Pos2::new(island.rect.right() - 21.0, island.rect.center().y),
                            Vec2::splat(28.0),
                        );
                        let button_hovered =
                            response.hover_pos().is_some_and(|pos| button.contains(pos));
                        if button_hovered {
                            ui.painter()
                                .rect_filled(button, 8.0, with_alpha(accent, 0.15));
                        }
                        let icon = if self
                            .media_snapshot
                            .as_ref()
                            .is_some_and(|track| track.status == media::PlaybackStatus::Playing)
                        {
                            Icon::Pause
                        } else {
                            Icon::Play
                        };
                        dashboard::paint_icon(ui.painter(), button, icon, text);
                        if response.clicked()
                            && response
                                .interact_pointer_pos()
                                .is_some_and(|pos| button.contains(pos))
                        {
                            media::play_pause(&self.media_commands);
                        }
                    } else if island.id == "khoai_fish" {
                        ui.painter().circle_filled(
                            Pos2::new(island.rect.left() + 17.0, island.rect.center().y),
                            4.0,
                            if self.fish_running {
                                accent
                            } else {
                                text.gamma_multiply(0.35)
                            },
                        );
                        ui.painter().text(
                            Pos2::new(island.rect.left() + 28.0, island.rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            &island.text,
                            FontId::proportional(14.0),
                            text,
                        );
                    } else if island.id == "settings" {
                        paint_gear(
                            ui.painter(),
                            island.rect,
                            if response.hovered() { accent } else { text },
                        );
                    } else {
                        ui.painter().text(
                            island.rect.center(),
                            egui::Align2::CENTER_CENTER,
                            &island.text,
                            FontId::proportional(14.0),
                            text,
                        );
                    }
                    if response.secondary_clicked() {
                        let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
                        panel.open = !panel.open;
                    } else if island.id == "settings" && response.clicked() {
                        if let Err(error) = Command::new("gnome-control-center").spawn() {
                            eprintln!("khoai-bar: could not open Ubuntu Settings: {error}");
                        }
                    } else if island.id == "clock" && response.clicked() {
                        let mut dashboard =
                            self.dashboard.lock().unwrap_or_else(|p| p.into_inner());
                        dashboard.open = !dashboard.open;
                    } else if island.id == "khoai_fish" && response.clicked() {
                        let _ = self.fish_request.send(fish::Request::Toggle(
                            self.config.current.modules.khoai_fish.command.clone(),
                        ));
                    }
                }
                self.update_input_shape(ctx, &islands, y);
            });
        let panel = Arc::clone(&self.panel);
        let open = panel.lock().unwrap_or_else(|p| p.into_inner()).open;
        if open {
            ctx.show_viewport_deferred(
                ViewportId::from_hash_of("khoai-bar-settings"),
                egui::ViewportBuilder::default()
                    .with_title("khoai-bar Settings")
                    .with_inner_size([540.0, 420.0])
                    .with_min_inner_size([450.0, 320.0])
                    .with_window_type(egui::X11WindowType::Normal)
                    .with_decorations(true)
                    .with_transparent(false)
                    .with_always_on_top(),
                move |ctx, class| settings::show(ctx, &panel, class),
            );
        }
        let dashboard = Arc::clone(&self.dashboard);
        if dashboard.lock().unwrap_or_else(|p| p.into_inner()).open {
            let appearance = self.config.current.appearance.clone();
            let monitor = self.platform.monitor;
            let x = monitor.x as f32 / scale
                + (monitor.width as f32 / scale - dashboard::WIDTH).max(0.0) / 2.0;
            let y = (monitor.y as f32 + monitor.height as f32) / scale
                - window_height(&self.config.current)
                - dashboard::HEIGHT
                - 12.0;
            let y = y.max(monitor.y as f32 / scale + 8.0);
            ctx.show_viewport_deferred(
                ViewportId::from_hash_of("khoai-bar-dashboard"),
                egui::ViewportBuilder::default()
                    .with_title("khoai-bar Dashboard")
                    .with_inner_size([dashboard::WIDTH, dashboard::HEIGHT])
                    .with_position([x, y])
                    .with_window_type(egui::X11WindowType::Normal)
                    .with_decorations(false)
                    .with_transparent(true)
                    .with_taskbar(false)
                    .with_always_on_top(),
                move |ctx, class| dashboard::show(ctx, &dashboard, class, &appearance),
            );
        }
        ctx.request_repaint_after(if should_hide || self.hidden != target {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(250)
        });
    }
}

fn truncate_title(title: &str, max_len: usize) -> String {
    let mut chars = title.chars();
    let mut short: String = chars.by_ref().take(max_len).collect();
    if chars.next().is_some() {
        short.push('…');
    }
    short
}

fn paint_gear(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let radius = (rect.height() * 0.28).clamp(7.0, 14.0);
    let base_radius = radius * 0.78;
    let stroke = Stroke::new(1.65_f32, color);
    let step = std::f32::consts::TAU / 8.0;
    let mut outline = Vec::with_capacity(48);
    for index in 0..8 {
        let middle = index as f32 * step;
        for (offset, distance) in [
            (-0.38, base_radius),
            (-0.22, base_radius),
            (-0.16, radius),
            (0.16, radius),
            (0.22, base_radius),
            (0.38, base_radius),
        ] {
            let angle = middle + offset * step;
            outline.push(center + Vec2::new(angle.cos(), angle.sin()) * distance);
        }
    }
    painter.add(egui::Shape::closed_line(outline, stroke));
    painter.circle_stroke(center, radius * 0.27, stroke);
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
