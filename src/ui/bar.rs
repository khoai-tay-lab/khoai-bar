use crate::collectors::system::Snapshot;
use crate::collectors::{apps, fish, launcher, media, power, status, world_clocks};
use crate::config::{Appearance, Config, ConfigStore};
use crate::platform::x11::{Monitor, PointerZones, X11Platform};
use crate::theme::{
    self, glass, gtk,
    motion::{self, Animated, Morph},
    palette::Palette,
};
use crate::ui::cards;
use crate::ui::dashboard::{self, DashboardState};
use crate::ui::icons::{self, Glyph};
use crate::ui::settings::{self, Action, PanelState};
use chrono::Local;
use eframe::egui::{
    self, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, ViewportId,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::HashMap;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use x11rb::protocol::xproto::{Rectangle, Window};

#[derive(Clone)]
struct Island {
    id: String,
    text: String,
    rect: Rect,
}

struct ClosingCard {
    id: &'static str,
    morph: Morph,
}

#[derive(Clone, Copy)]
struct VolumeOsd {
    percent: u8,
    changed_at: Instant,
    dragging: bool,
    last_sent_at: Instant,
    last_sent_percent: u8,
}

struct DockActionStrip {
    app_id: String,
    open: bool,
}

struct DockPreview {
    app_id: String,
    reveal: Animated,
    last_inside: Instant,
    scroll: f32,
}

struct DockPress {
    app_id: String,
    started: Instant,
}

#[derive(Clone, Copy)]
enum DockAction {
    Pin,
    NewWindow,
    Close,
}

impl DockAction {
    fn label(self, pinned: bool) -> &'static str {
        match self {
            Self::Pin if pinned => "Unpin",
            Self::Pin => "Pin",
            Self::NewWindow => "New Window",
            Self::Close => "Close",
        }
    }

    fn glyph(self, pinned: bool) -> Glyph {
        match self {
            Self::Pin if pinned => Glyph::PinOff,
            Self::Pin => Glyph::Pin,
            Self::NewWindow => Glyph::SquarePlus,
            Self::Close => Glyph::Close,
        }
    }
}

fn wake_receiver<T: Send + 'static>(
    source: mpsc::Receiver<T>,
    ctx: egui::Context,
) -> mpsc::Receiver<T> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(value) = source.recv() {
            if sender.send(value).is_err() {
                break;
            }
            ctx.request_repaint();
        }
    });
    receiver
}

enum Icon {
    Play,
    Pause,
}

#[derive(Clone)]
struct MediaVisual {
    key: String,
    player: String,
    title: String,
    artist: String,
    texture: egui::TextureHandle,
}

struct MediaSwitch {
    current: Option<MediaVisual>,
    previous: Option<MediaVisual>,
    started: Instant,
    transitioning: bool,
}

impl MediaSwitch {
    fn new(now: Instant) -> Self {
        Self {
            current: None,
            previous: None,
            started: now,
            transitioning: false,
        }
    }

    fn update(&mut self, now: Instant, target: Option<MediaVisual>) {
        if self.current.as_ref().map(|item| &item.key) != target.as_ref().map(|item| &item.key) {
            self.previous = self.current.take();
            self.current = target;
            self.started = now;
            self.transitioning = true;
        }
        if !self.active(now) {
            self.previous = None;
            self.transitioning = false;
        }
    }

    fn active(&self, now: Instant) -> bool {
        self.transitioning && now.saturating_duration_since(self.started) < motion::MEDIA_SWITCH
    }

    fn progress(&self, now: Instant) -> f32 {
        if self.transitioning {
            motion::ease_out_cubic(
                now.saturating_duration_since(self.started).as_secs_f32()
                    / motion::MEDIA_SWITCH.as_secs_f32(),
            )
        } else {
            1.0
        }
    }

    fn paint_background(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        radius: f32,
        now: Instant,
    ) -> bool {
        if let Some(previous) = &self.previous {
            cards::paint_art(painter, rect, radius, &previous.texture);
        }
        if let Some(current) = &self.current {
            cards::paint_art_alpha(painter, rect, radius, &current.texture, self.progress(now));
        }
        self.previous.is_some() || self.current.is_some()
    }

    fn paint_pill_title(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        color: Color32,
        max_len: usize,
        now: Instant,
    ) {
        let clip = Rect::from_min_max(
            rect.min + Vec2::new(PILL_INSET, 0.0),
            Pos2::new(rect.right() - 46.0, rect.bottom()),
        );
        let painter = painter.with_clip_rect(clip);
        let progress = self.progress(now);
        if let Some(old) = &self.previous {
            painter.text(
                Pos2::new(rect.left() + PILL_INSET, rect.center().y),
                egui::Align2::LEFT_CENTER,
                truncate_title(&old.title, max_len),
                FontId::proportional(BODY_FONT_SIZE),
                with_alpha(color, 1.0 - progress),
            );
        }
        if let Some(current) = &self.current {
            painter.text(
                Pos2::new(
                    rect.left() + PILL_INSET,
                    rect.center().y + 5.0 * (1.0 - progress),
                ),
                egui::Align2::LEFT_CENTER,
                truncate_title(&current.title, max_len),
                FontId::proportional(BODY_FONT_SIZE),
                with_alpha(color, progress),
            );
        }
    }

    fn text_frame(&self, now: Instant) -> Option<cards::MediaTextTransition<'_>> {
        let current = self.current.as_ref()?;
        Some(cards::MediaTextTransition {
            player: &current.player,
            old_title: self.previous.as_ref().map(|item| item.title.as_str()),
            old_artist: self.previous.as_ref().map(|item| item.artist.as_str()),
            title: &current.title,
            artist: &current.artist,
            progress: self.progress(now),
        })
    }
}

const BODY_FONT_SIZE: f32 = theme::BODY;
const CLOCK_FONT_SIZE: f32 = theme::CLOCK;
const PILL_INSET: f32 = 16.0;
const STATUS_FONT_SIZE: f32 = theme::BODY;
const STATUS_INSET: f32 = 15.0;
const STATS_SPACING: f32 = 9.0;
const SPARKLINE_GAP: f32 = 5.0;
const SPARKLINE_WIDTH: f32 = 26.0;
const SPARKLINE_HEIGHT: f32 = 20.0;
const RAM_RING_RADIUS: f32 = 8.0;
const RAM_RING_ADVANCE: f32 = 22.0;
const BATTERY_ADVANCE: f32 = 25.0;
const DOCK_INSET: f32 = 10.0;
const DOCK_ICON_GAP: f32 = 8.0;
const DOCK_ACTION_SIZE: f32 = 30.0;
const DOCK_ACTION_GAP: f32 = 3.0;
const DOCK_ACTION_INSET: f32 = 5.0;
const STATUS_SPACING: f32 = 7.0;
const STATUS_ICON_WIDTH: f32 = 19.0;
const STATUS_OSD_HEIGHT: f32 = 34.0;
const STATUS_OSD_TOP_INSET: f32 = 8.0;
const STATUS_OSD_HOLD: Duration = Duration::from_millis(1500);
const GRID_WIDTH: f32 = 40.0;
const QUICK_TRIGGER_WIDTH: f32 = 34.0;
const QUICK_HOVER_DELAY: Duration = Duration::from_millis(120);
const QUICK_LEAVE_GRACE: Duration = Duration::from_millis(160);

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusControl {
    Wifi,
    Airplane,
    Bluetooth,
    Volume,
}

pub struct BarApp {
    config: ConfigStore,
    platform: X11Platform,
    stats_receiver: mpsc::Receiver<Snapshot>,
    refresh_interval: Arc<AtomicU64>,
    process_view_active: Arc<AtomicBool>,
    snapshot: Snapshot,
    media_receiver: mpsc::Receiver<Vec<media::Snapshot>>,
    media_commands: mpsc::Sender<media::Command>,
    media_discovered: Vec<media::Snapshot>,
    media_snapshots: Vec<media::Snapshot>,
    media_selected: Option<String>,
    media_cycle_start: Instant,
    media_pill_visual: MediaSwitch,
    media_card_visual: MediaSwitch,
    art_requests: mpsc::Sender<String>,
    art_receiver: mpsc::Receiver<Option<media::ArtImage>>,
    art_cache: HashMap<String, Option<egui::TextureHandle>>,
    battery_receiver: mpsc::Receiver<Option<power::Snapshot>>,
    battery_snapshot: Option<power::Snapshot>,
    status_receiver: mpsc::Receiver<status::Snapshot>,
    status_commands: mpsc::SyncSender<status::Request>,
    status_snapshot: status::Snapshot,
    status_card_open: bool,
    volume_osd: Option<VolumeOsd>,
    volume_osd_height: Animated,
    fish_receiver: mpsc::Receiver<bool>,
    fish_request: mpsc::Sender<fish::Request>,
    fish_running: bool,
    app_catalog: apps::Catalog,
    launcher_receiver: mpsc::Receiver<launcher::Snapshot>,
    super_receiver: mpsc::Receiver<()>,
    launcher_apps: Vec<launcher::Item>,
    launcher_folders: Vec<launcher::Folder>,
    launcher_base_folders: Vec<launcher::Folder>,
    launcher_textures: HashMap<String, egui::TextureHandle>,
    launcher_state: cards::LauncherState,
    launcher_open: bool,
    launcher_morph: Option<Morph>,
    launcher_outside_armed: bool,
    dock_apps: Vec<apps::App>,
    dock_visible_count: usize,
    dock_visible_pinned: usize,
    dock_windows: HashMap<Window, String>,
    dock_actions: Option<DockActionStrip>,
    dock_action_width: Animated,
    dock_preview: Option<DockPreview>,
    dock_preview_suppressed: Option<String>,
    dock_press: Option<DockPress>,
    dock_drag: Option<String>,
    quick_open: bool,
    quick_hover_started: Option<Instant>,
    quick_last_inside: Option<Instant>,
    quick_reveal: Animated,
    quick_pinned_page: usize,
    quick_running_page: usize,
    quick_actions: Option<String>,
    quick_preview_anchor: Option<(String, Rect)>,
    window_close_commands: mpsc::SyncSender<Window>,
    icon_cache: HashMap<PathBuf, Option<egui::TextureHandle>>,
    dashboard: Arc<Mutex<DashboardState>>,
    world_clock_receiver: mpsc::Receiver<Vec<world_clocks::Clock>>,
    world_clock_commands: mpsc::SyncSender<world_clocks::Request>,
    attached: bool,
    last_config_poll: Instant,
    last_window_poll: Instant,
    last_apps_poll: Instant,
    left_keep_open_at: Option<Instant>,
    last_pointer_zones: PointerZones,
    pointer_query_failed: bool,
    button_query_failed: bool,
    occluded: bool,
    manual_hidden: bool,
    manual_hide_pending: bool,
    hidden: f32,
    active_card: &'static str,
    telemetry_view: cards::TelemetryView,
    card_progress: f32,
    card_morph: Option<Morph>,
    closing_cards: Vec<ClosingCard>,
    opening_start_rect: Option<Rect>,
    outside_dismiss_armed: bool,
    card_release_suppressed: bool,
    feedback: HashMap<String, Animated>,
    last_viewport_extra: f32,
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
        process_view_active: Arc<AtomicBool>,
        ctx: egui::Context,
    ) -> Self {
        ctx.tessellation_options_mut(|options| {
            options.feathering = true;
            options.feathering_size_in_pixels = 1.0;
        });
        let now = Instant::now();
        let (media_receiver, media_commands) = media::spawn();
        let (art_requests, art_receiver) = media::spawn_art();
        let battery_receiver = power::spawn();
        let (status_receiver, status_commands) = status::spawn();
        let (world_clock_receiver, world_clock_commands) = world_clocks::spawn();
        let (fish_receiver, fish_request) = fish::spawn(
            config.current.modules.khoai_fish.command.clone(),
            config.current.modules.khoai_fish.enabled,
        );
        let app_catalog = apps::Catalog::load();
        Self {
            panel: Arc::new(Mutex::new(PanelState::new(config.current.clone()))),
            panel_revision: 0,
            config,
            platform,
            stats_receiver: wake_receiver(stats_receiver, ctx.clone()),
            refresh_interval,
            process_view_active,
            snapshot: Snapshot::default(),
            media_receiver: wake_receiver(media_receiver, ctx.clone()),
            dashboard: Arc::new(Mutex::new(DashboardState::new())),
            world_clock_receiver: wake_receiver(world_clock_receiver, ctx.clone()),
            world_clock_commands,
            media_commands,
            media_discovered: Vec::new(),
            media_snapshots: Vec::new(),
            media_selected: None,
            media_cycle_start: now,
            media_pill_visual: MediaSwitch::new(now),
            media_card_visual: MediaSwitch::new(now),
            art_requests,
            art_receiver: wake_receiver(art_receiver, ctx.clone()),
            art_cache: HashMap::new(),
            battery_receiver: wake_receiver(battery_receiver, ctx.clone()),
            battery_snapshot: None,
            status_receiver: wake_receiver(status_receiver, ctx.clone()),
            status_commands,
            status_snapshot: status::load_cached_snapshot(),
            status_card_open: false,
            volume_osd: None,
            volume_osd_height: Animated::new(0.0),
            fish_receiver: wake_receiver(fish_receiver, ctx.clone()),
            fish_request,
            fish_running: false,
            app_catalog,
            launcher_receiver: wake_receiver(launcher::spawn(), ctx.clone()),
            super_receiver: wake_receiver(X11Platform::spawn_super_listener(), ctx.clone()),
            launcher_apps: Vec::new(),
            launcher_folders: Vec::new(),
            launcher_base_folders: Vec::new(),
            launcher_textures: HashMap::new(),
            launcher_state: cards::LauncherState::default(),
            launcher_open: false,
            launcher_morph: None,
            launcher_outside_armed: false,
            dock_apps: Vec::new(),
            dock_visible_count: 0,
            dock_visible_pinned: 0,
            dock_windows: HashMap::new(),
            dock_actions: None,
            dock_action_width: Animated::new(0.0),
            dock_preview: None,
            dock_preview_suppressed: None,
            dock_press: None,
            dock_drag: None,
            quick_open: false,
            quick_hover_started: None,
            quick_last_inside: None,
            quick_reveal: Animated::new(0.0),
            quick_pinned_page: 0,
            quick_running_page: 0,
            quick_actions: None,
            quick_preview_anchor: None,
            window_close_commands: X11Platform::spawn_window_closer(),
            icon_cache: HashMap::new(),
            attached: false,
            last_config_poll: now,
            last_window_poll: now,
            last_apps_poll: now - Duration::from_secs(1),
            left_keep_open_at: None,
            last_pointer_zones: PointerZones::default(),
            pointer_query_failed: false,
            button_query_failed: false,
            occluded: false,
            manual_hidden: false,
            manual_hide_pending: false,
            hidden: 0.0,
            active_card: "clock",
            telemetry_view: cards::TelemetryView::Overview,
            card_progress: 0.0,
            card_morph: None,
            closing_cards: Vec::new(),
            opening_start_rect: None,
            outside_dismiss_armed: false,
            card_release_suppressed: false,
            feedback: HashMap::new(),
            last_viewport_extra: f32::NAN,
            last_frame: now,
            last_scale: 0.0,
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(snapshot) = self.launcher_receiver.try_recv() {
            self.launcher_apps = snapshot.items;
            self.launcher_base_folders = snapshot.folders;
            self.refresh_launcher_folders();
            self.launcher_state.folder = None;
            self.launcher_state.folder_editing = false;
            self.launcher_state.page = 0;
            self.launcher_state.reset_visuals();
            self.launcher_textures.clear();
        }
        while let Ok(clocks) = self.world_clock_receiver.try_recv() {
            self.dashboard
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .world_clocks = clocks;
        }
        while let Ok(snapshot) = self.stats_receiver.try_recv() {
            self.snapshot = snapshot;
        }
        let mut media_changed = false;
        while let Ok(snapshot) = self.media_receiver.try_recv() {
            self.media_discovered = snapshot;
            media_changed = true;
            for url in self
                .media_discovered
                .iter()
                .filter(|track| !track.title.trim().is_empty())
                .filter_map(|track| track.art_url.as_ref())
            {
                if !self.art_cache.contains_key(url) {
                    self.art_cache.insert(url.clone(), None);
                    let _ = self.art_requests.send(url.clone());
                }
            }
        }
        while let Ok(result) = self.art_receiver.try_recv() {
            if let Some(image) = result {
                let color = egui::ColorImage::from_rgba_unmultiplied(image.size, &image.rgba);
                let texture =
                    ctx.load_texture(image.url.clone(), color, egui::TextureOptions::LINEAR);
                self.art_cache.insert(image.url, Some(texture));
                media_changed = true;
            }
        }
        if media_changed {
            let previous_count = self.media_snapshots.len();
            self.media_snapshots = self
                .media_discovered
                .iter()
                .filter(|track| media_is_visible(track, &self.art_cache))
                .cloned()
                .collect();
            if self.media_snapshots.is_empty() {
                self.media_selected = None;
            } else if previous_count != 1
                && self.media_snapshots.len() == 1
                && self.media_selected.is_none()
            {
                self.media_selected = Some(self.media_snapshots[0].player.clone());
            } else if self.media_selected.as_ref().is_some_and(|selected| {
                !self
                    .media_snapshots
                    .iter()
                    .any(|track| &track.player == selected)
            }) {
                self.media_selected = if self.media_snapshots.len() == 1 {
                    Some(self.media_snapshots[0].player.clone())
                } else {
                    None
                };
            }
        }
        while let Ok(snapshot) = self.battery_receiver.try_recv() {
            self.battery_snapshot = snapshot;
        }
        while let Ok(snapshot) = self.status_receiver.try_recv() {
            self.status_snapshot = snapshot;
        }
        while let Ok(running) = self.fish_receiver.try_recv() {
            self.fish_running = running;
        }
        if self.last_config_poll.elapsed() >= Duration::from_millis(500) {
            self.last_config_poll = Instant::now();
            if self.config.poll() {
                self.apply_runtime_config(ctx);
                self.refresh_launcher_folders();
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
        if self.config.current.modules.dock.enabled
            && self.last_apps_poll.elapsed() >= Duration::from_millis(500)
        {
            self.last_apps_poll = Instant::now();
            if let Ok(windows) = self.platform.app_windows() {
                self.dock_windows = windows
                    .iter()
                    .map(|window| (window.id, window.title.clone()))
                    .collect();
                self.dock_apps = if self.config.current.modules.dock.use_favorites {
                    self.app_catalog
                        .apps(&self.config.current.modules.dock.pinned, &windows)
                } else {
                    self.app_catalog.apps_with_favorites(
                        &self.config.current.modules.dock.pinned,
                        false,
                        &windows,
                    )
                };
            }
        }
    }

    fn apply_runtime_config(&mut self, ctx: &egui::Context) {
        if self.config.current.behavior.hide_mode != "manual" {
            self.manual_hidden = false;
            self.manual_hide_pending = false;
        }
        let config = &self.config.current;
        let _ = self.fish_request.send(fish::Request::SetCommand(
            config.modules.khoai_fish.command.clone(),
        ));
        let _ = self
            .fish_request
            .send(fish::Request::SetEnabled(config.modules.khoai_fish.enabled));
        self.refresh_interval.store(
            config.modules.system_stats.refresh_interval_ms,
            Ordering::Relaxed,
        );
        match self.platform.select_monitor(&config.behavior.monitor) {
            Ok(_) => {
                self.last_viewport_extra = f32::NAN;
                if let Err(error) =
                    self.platform
                        .update_strut(config, ctx.pixels_per_point(), self.manual_hidden)
                {
                    eprintln!("khoai-bar: strut update failed: {error}");
                }
            }
            Err(error) => eprintln!("khoai-bar: monitor update failed: {error}"),
        }
    }

    fn refresh_launcher_folders(&mut self) {
        self.launcher_folders = self.launcher_base_folders.clone();
        launcher::apply_preferences(
            &self.launcher_apps,
            &mut self.launcher_folders,
            &self.config.current.modules.launcher,
        );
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
            self.refresh_launcher_folders();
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
                    self.refresh_launcher_folders();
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
                let now = Local::now();
                Some(format!(
                    "{}  {}",
                    now.format("%a %d %b"),
                    now.format(&modules.clock.format)
                ))
            }
            "system_stats" if modules.system_stats.enabled => Some(String::new()),
            "telemetry"
                if modules.system_stats.enabled
                    && (modules.system_stats.show_cpu || modules.system_stats.show_ram) =>
            {
                Some(String::new())
            }
            "media" if modules.media.enabled => self.cycled_media().map(|track| {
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

    fn cycled_media(&self) -> Option<&media::Snapshot> {
        let len = self.media_snapshots.len();
        if len == 0 {
            None
        } else {
            self.media_snapshots
                .get((self.media_cycle_start.elapsed().as_secs() as usize / 4) % len)
        }
    }

    fn refresh_media_visuals(&mut self, now: Instant) {
        let pill = self
            .cycled_media()
            .and_then(|track| media_visual(track, &self.art_cache));
        let card = self
            .media_snapshots
            .iter()
            .find(|track| self.media_selected.as_deref() == Some(&track.player))
            .or_else(|| self.cycled_media())
            .and_then(|track| media_visual(track, &self.art_cache));
        self.media_pill_visual.update(now, pill);
        self.media_card_visual.update(now, card);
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
            .then(|| format!("{:.0}%", self.snapshot.cpu_percent));
        let ram = options.show_ram.then(|| {
            let fraction = if self.snapshot.ram_total_bytes == 0 {
                0.0
            } else {
                self.snapshot.ram_used_bytes as f64 / self.snapshot.ram_total_bytes as f64
            };
            format!("{:.0}%", (fraction * 100.0).clamp(0.0, 100.0))
        });
        (cpu, ram)
    }

    fn telemetry_width(&self, ui: &egui::Ui) -> f32 {
        let (cpu, ram) = self.stats_parts();
        let options = &self.config.current.modules.system_stats;
        let font = FontId::proportional(STATUS_FONT_SIZE);
        let width = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.into(), font.clone(), Color32::WHITE)
                .size()
                .x
        };
        let mut content = 0.0;
        if cpu.is_some() {
            content += 19.0 + width("100%");
            if options.show_sparkline {
                content += SPARKLINE_GAP + SPARKLINE_WIDTH;
            }
        }
        if ram.is_some() {
            if content > 0.0 {
                content += STATS_SPACING;
            }
            if options.show_ram_ring {
                content += RAM_RING_ADVANCE;
            }
            content += width("100%");
        }
        content + STATUS_INSET * 2.0
    }

    fn status_width(&self, ui: &egui::Ui) -> f32 {
        let font = FontId::proportional(STATUS_FONT_SIZE);
        let width = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.into(), font.clone(), Color32::WHITE)
                .size()
                .x
        };
        let mut content = 0.0;
        if cards::airplane_active(ui.ctx(), &self.status_snapshot)
            || self.status_snapshot.wifi.connected
        {
            content += STATUS_ICON_WIDTH + STATUS_SPACING;
        }
        if self.status_snapshot.bluetooth.device.is_some() {
            content += STATUS_ICON_WIDTH + STATUS_SPACING;
        }
        content += STATUS_ICON_WIDTH;
        if self.battery_data().is_some() {
            content += STATUS_SPACING + BATTERY_ADVANCE + width("100%");
        }
        content + STATUS_INSET * 2.0
    }

    fn status_controls(&self, ctx: &egui::Context, rect: Rect) -> Vec<(StatusControl, Rect)> {
        let mut controls = Vec::with_capacity(3);
        let mut x = rect.left() + STATUS_INSET;
        if cards::airplane_active(ctx, &self.status_snapshot) {
            controls.push((
                StatusControl::Airplane,
                Rect::from_min_size(
                    Pos2::new(x, rect.top()),
                    Vec2::new(STATUS_ICON_WIDTH, rect.height()),
                ),
            ));
            x += STATUS_ICON_WIDTH + STATUS_SPACING;
        } else if self.status_snapshot.wifi.connected {
            controls.push((
                StatusControl::Wifi,
                Rect::from_min_size(
                    Pos2::new(x, rect.top()),
                    Vec2::new(STATUS_ICON_WIDTH, rect.height()),
                ),
            ));
            x += STATUS_ICON_WIDTH + STATUS_SPACING;
        }
        if self.status_snapshot.bluetooth.device.is_some() {
            controls.push((
                StatusControl::Bluetooth,
                Rect::from_min_size(
                    Pos2::new(x, rect.top()),
                    Vec2::new(STATUS_ICON_WIDTH, rect.height()),
                ),
            ));
            x += STATUS_ICON_WIDTH + STATUS_SPACING;
        }
        controls.push((
            StatusControl::Volume,
            Rect::from_min_size(
                Pos2::new(x, rect.top()),
                Vec2::new(STATUS_ICON_WIDTH, rect.height()),
            ),
        ));
        controls
    }

    fn paint_telemetry(&self, ui: &egui::Ui, rect: Rect, text_color: Color32, accent: Color32) {
        let (cpu, ram) = self.stats_parts();
        let options = &self.config.current.modules.system_stats;
        let painter = ui.painter();
        let mut x = rect.left() + STATUS_INSET;
        let center_y = rect.center().y;
        let font = FontId::proportional(STATUS_FONT_SIZE);
        if let Some(label) = cpu {
            paint_cpu(ui.painter(), Pos2::new(x + 7.0, center_y), text_color);
            x += 19.0;
            let width = painter
                .layout_no_wrap("100%".into(), font.clone(), text_color)
                .size()
                .x;
            painter.text(
                Pos2::new(x + width / 2.0, center_y),
                egui::Align2::CENTER_CENTER,
                label,
                font.clone(),
                text_color,
            );
            x += width;
            if options.show_sparkline {
                x += SPARKLINE_GAP;
                let graph = Rect::from_center_size(
                    Pos2::new(x + SPARKLINE_WIDTH / 2.0, center_y),
                    Vec2::new(SPARKLINE_WIDTH, SPARKLINE_HEIGHT),
                );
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
                    painter.add(egui::Shape::line(points, Stroke::new(1.9_f32, accent)));
                }
                x += SPARKLINE_WIDTH;
            }
        }
        if let Some(label) = ram {
            if x > rect.left() + STATUS_INSET {
                x += STATS_SPACING;
            }
            if options.show_ram_ring {
                let center = Pos2::new(x + 9.0, center_y);
                painter.circle_stroke(
                    center,
                    RAM_RING_RADIUS,
                    Stroke::new(2.3_f32, accent.gamma_multiply(0.25)),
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
                            Pos2::new(
                                center.x + angle.cos() * RAM_RING_RADIUS,
                                center.y + angle.sin() * RAM_RING_RADIUS,
                            )
                        })
                        .collect();
                    painter.add(egui::Shape::line(points, Stroke::new(2.3_f32, accent)));
                }
                x += RAM_RING_ADVANCE;
            }
            let width = painter
                .layout_no_wrap("100%".into(), font.clone(), text_color)
                .size()
                .x;
            painter.text(
                Pos2::new(x + width / 2.0, center_y),
                egui::Align2::CENTER_CENTER,
                label,
                font.clone(),
                text_color,
            );
        }
    }

    fn paint_status(&self, ui: &egui::Ui, rect: Rect, text_color: Color32, _accent: Color32) {
        let painter = ui.painter();
        let center_y = rect.center().y;
        let font = FontId::proportional(STATUS_FONT_SIZE);
        let controls = self.status_controls(ui.ctx(), rect);
        for (kind, area) in &controls {
            let glyph = match kind {
                StatusControl::Wifi => Glyph::Wifi(self.status_snapshot.wifi.signal),
                StatusControl::Airplane => Glyph::Airplane,
                StatusControl::Bluetooth => Glyph::Bluetooth,
                StatusControl::Volume => Glyph::Speaker {
                    percent: self
                        .volume_osd
                        .map_or(self.status_snapshot.volume.percent, |osd| osd.percent),
                    muted: self
                        .volume_osd
                        .map_or(self.status_snapshot.volume.muted, |osd| osd.percent == 0)
                        || !self.status_snapshot.volume.available,
                },
            };
            let size = if matches!(kind, StatusControl::Wifi | StatusControl::Airplane) {
                18.0
            } else {
                16.0
            };
            icons::paint(painter, glyph, area.center(), size, text_color);
        }
        if let Some(battery) = self.battery_data() {
            let x = controls
                .last()
                .map_or(rect.left() + STATUS_INSET, |(_, area)| area.right())
                + STATUS_SPACING;
            let center = Pos2::new(x + icons::BATTERY_SIZE / 2.0, center_y);
            icons::paint_battery(
                painter,
                center,
                (battery.percentage / 100.0) as f32,
                battery.charging,
                text_color,
            );
            let x = x + BATTERY_ADVANCE;
            let width = painter
                .layout_no_wrap("100%".into(), font.clone(), text_color)
                .size()
                .x;
            painter.text(
                Pos2::new(x + width / 2.0, center_y),
                egui::Align2::CENTER_CENTER,
                format!("{:.0}%", battery.percentage),
                font,
                text_color,
            );
        }
    }

    fn paint_volume_slider(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        row_top: f32,
        mut osd: VolumeOsd,
        now: Instant,
        palette: Palette,
    ) {
        let strip = Rect::from_min_max(rect.min, Pos2::new(rect.right(), row_top));
        if strip.height() < 8.0 {
            return;
        }
        let top_inner_edge = (strip.top() + STATUS_OSD_TOP_INSET).min(row_top);
        let slider_center_y = (top_inner_edge + row_top) / 2.0;
        let track = Rect::from_center_size(
            Pos2::new(strip.center().x, slider_center_y),
            Vec2::new((rect.width() - STATUS_INSET * 2.0).max(1.0), 5.0),
        );
        let response = ui
            .interact(
                track.expand2(Vec2::new(5.0, 13.0)).intersect(strip),
                Id::new("volume-osd-slider"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.dragged() || response.drag_stopped() || response.clicked() {
            osd.changed_at = now;
            osd.dragging = response.dragged();
            if let Some(pos) = response.interact_pointer_pos() {
                osd.percent = (((pos.x - track.left()) / track.width()) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8;
                if osd.percent != osd.last_sent_percent
                    && (response.drag_stopped()
                        || response.clicked()
                        || now.saturating_duration_since(osd.last_sent_at)
                            >= Duration::from_millis(100))
                {
                    let _ = self
                        .status_commands
                        .try_send(status::Request::SetVolume(osd.percent));
                    osd.last_sent_at = now;
                    osd.last_sent_percent = osd.percent;
                }
            }
            self.volume_osd = Some(osd);
        }
        cards::paint_thin_slider(
            &ui.painter().with_clip_rect(strip),
            track,
            osd.percent as f32 / 100.0,
            response.hovered(),
            true,
            palette,
        );
    }

    fn islands(&mut self, ui: &egui::Ui, y: f32, now: Instant) -> Vec<Island> {
        let config = &self.config.current;
        let gap = config.appearance.island_gap;
        let screen_left = ui.max_rect().left();
        let screen_width = self.platform.monitor.width as f32 / ui.ctx().pixels_per_point();
        let color = Color32::WHITE;
        let make_group = |names: &[String]| -> Vec<(String, String, f32)> {
            names
                .iter()
                .filter(|name| name.as_str() != "settings" && name.as_str() != "dock")
                .filter_map(|name| {
                    self.label(name).map(|text| {
                        let font = FontId::proportional(if name == "clock" {
                            CLOCK_FONT_SIZE
                        } else {
                            BODY_FONT_SIZE
                        });
                        let text_width = ui
                            .painter()
                            .layout_no_wrap(text.clone(), font, color)
                            .size()
                            .x;
                        let item_width = match name.as_str() {
                            "system_stats" => self.status_width(ui),
                            "telemetry" => self.telemetry_width(ui),
                            "clock" => {
                                clock_galley(
                                    ui,
                                    &text,
                                    Palette::for_appearance(&config.appearance, 0.0),
                                )
                                .size()
                                .x + PILL_INSET * 2.0
                            }
                            "media" => 208.0,
                            "khoai_fish" => text_width + 42.0,
                            _ => text_width + PILL_INSET * 2.0,
                        };
                        (name.clone(), text, item_width)
                    })
                })
                .collect()
        };
        let mut left_names = config.layout.left.clone();
        let center_names = config.layout.center.clone();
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
        if !placed("telemetry") {
            left_names.push("telemetry".into());
        }
        if !placed("khoai_fish") {
            right_names.push("khoai_fish".into());
        }
        let left = make_group(&left_names);
        let center = make_group(&center_names);
        let mut right = make_group(&right_names);
        if config.modules.settings_button.enabled {
            right.push((
                "settings".into(),
                String::new(),
                config.appearance.bar_height,
            ));
        }
        if config.behavior.hide_mode == "manual" {
            right.push((
                "manual_toggle".into(),
                String::new(),
                config.appearance.bar_height,
            ));
        }
        let group_width = |group: &[(String, String, f32)]| -> f32 {
            group.iter().map(|(_, _, width)| *width).sum::<f32>()
                + gap * group.len().saturating_sub(1) as f32
        };
        let right_width = group_width(&right);
        let padding = config.appearance.edge_margin;
        let base = dock_width_for(config.modules.dock.icon_size, 0, 0.0);
        let left_used = padding
            + group_width(&left)
            + group_width(&center)
            + gap * (usize::from(!left.is_empty()) + usize::from(!center.is_empty())) as f32;
        let right_used = padding + right_width + gap;
        let max_width = ((screen_width / 2.0 - left_used).min(screen_width / 2.0 - right_used)
            * 2.0)
            .min(640.0)
            .max(base);
        let pinned_total = self.dock_apps.iter().take_while(|app| app.pinned).count();
        let running_total = self.dock_apps.len() - pinned_total;
        let (pinned_visible, running_visible) = dock_row_counts(
            config.modules.dock.icon_size,
            max_width,
            self.dock_action_width.value(now),
            pinned_total,
            running_total,
        );
        self.dock_visible_pinned = pinned_visible;
        self.dock_visible_count = pinned_visible + running_visible;
        let dock_width = self.dock_width(now);
        let dock_start = centered_dock_left(screen_left, screen_width, dock_width);
        let center_start = dock_start - group_width(&center) - gap;
        let mut islands = Vec::new();
        for (group, start) in [
            (left, screen_left + padding),
            (center, center_start),
            (right, screen_left + screen_width - padding - right_width),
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
        if config.modules.dock.enabled {
            islands.push(Island {
                id: "dock".into(),
                text: String::new(),
                rect: Rect::from_min_size(
                    Pos2::new(dock_start, y),
                    Vec2::new(dock_width, config.appearance.bar_height),
                ),
            });
        }
        islands
    }

    fn dock_pinned_count(&self) -> usize {
        self.dock_visible_pinned
    }

    fn dock_visible_app_index(&self, slot: usize) -> usize {
        if slot < self.dock_visible_pinned {
            slot
        } else {
            self.dock_apps.iter().take_while(|app| app.pinned).count() + slot
                - self.dock_visible_pinned
        }
    }

    fn dock_visible_slot(&self, index: usize) -> Option<usize> {
        let pinned_total = self.dock_apps.iter().take_while(|app| app.pinned).count();
        if index < self.dock_visible_pinned {
            Some(index)
        } else if index >= pinned_total
            && index - pinned_total < self.dock_visible_count - self.dock_visible_pinned
        {
            Some(self.dock_visible_pinned + index - pinned_total)
        } else {
            None
        }
    }

    fn dock_separator_width(&self) -> f32 {
        if self.dock_pinned_count() < self.dock_visible_count {
            DOCK_ICON_GAP + 1.0
        } else {
            0.0
        }
    }

    fn dock_grid_divider_x(&self, dock: Rect) -> f32 {
        let size = self.config.current.modules.dock.icon_size;
        let pinned_row0 = self.dock_pinned_count();
        let running_row0 = self.dock_visible_count - pinned_row0;
        if pinned_row0 > 0 && running_row0 > 0 {
            dock_separator_x(dock, pinned_row0, size, self.dock_separator_width())
        } else if pinned_row0 > 0 {
            dock_icon_left(dock, pinned_row0 - 1, size, pinned_row0, 0.0)
                + size
                + DOCK_ICON_GAP
                + 0.5
        } else if running_row0 > 0 {
            dock_icon_left(dock, 0, size, 0, self.dock_separator_width()) - DOCK_ICON_GAP - 0.5
        } else {
            dock.center().x
        }
    }

    fn dock_width(&self, now: Instant) -> f32 {
        dock_width_for(
            self.config.current.modules.dock.icon_size,
            self.dock_visible_count,
            self.dock_separator_width(),
        ) + self.dock_action_width.value(now)
    }

    fn dock_action_geometry(&self, now: Instant) -> (Option<usize>, f32) {
        let index = self
            .dock_actions
            .as_ref()
            .and_then(|strip| self.dock_apps.iter().position(|app| app.id == strip.app_id))
            .and_then(|index| self.dock_visible_slot(index));
        (
            index,
            index.map_or(0.0, |_| self.dock_action_width.value(now)),
        )
    }

    fn update_input_shape(
        &mut self,
        ctx: &egui::Context,
        islands: &[Island],
        cards: &[Rect],
        tooltip: Option<Rect>,
        status_osd_rect: Option<Rect>,
        slide_y: f32,
        viewport_height: f32,
    ) {
        let scale = ctx.pixels_per_point();
        let height = viewport_height;
        let width = self.platform.monitor.width as f32 / scale;
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, height));
        let mut rects: Vec<Rectangle> = if self.hidden >= 1.0 {
            Vec::new()
        } else {
            islands
                .iter()
                .map(|island| {
                    if island.id == "system_stats" {
                        status_osd_rect.unwrap_or(island.rect)
                    } else {
                        island.rect
                    }
                })
                .chain(cards.iter().copied())
                .chain(tooltip)
                .filter_map(|rect| {
                    let stationary = rect.translate(Vec2::new(0.0, -slide_y));
                    let clipped = stationary.intersect(viewport);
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

    fn paint_dock(
        &mut self,
        ctx: &egui::Context,
        ui: &egui::Ui,
        rect: Rect,
        now: Instant,
        hover: Option<usize>,
        grid_hover: bool,
        accent: Color32,
        text: Color32,
        show_separator: bool,
    ) {
        let size = self.config.current.modules.dock.icon_size;
        let pinned = self.dock_pinned_count();
        let separator = self.dock_separator_width();
        let (action_index, action_width) = self.dock_action_geometry(now);
        let grid = Rect::from_min_size(
            Pos2::new(rect.left() + DOCK_INSET, rect.center().y - GRID_WIDTH / 2.0),
            Vec2::splat(GRID_WIDTH),
        );
        if grid_hover {
            ui.painter()
                .rect_filled(grid, 9.0, with_alpha(accent, 0.03));
        }
        paint_app_grid(ui.painter(), grid, if grid_hover { accent } else { text });
        if show_separator && self.dock_apps.iter().any(|app| !app.pinned) {
            let x = self.dock_grid_divider_x(rect)
                + if action_index.is_some_and(|index| index < pinned) {
                    action_width
                } else {
                    0.0
                };
            ui.painter().line_segment(
                [
                    Pos2::new(x, rect.center().y - 13.0),
                    Pos2::new(x, rect.center().y + 13.0),
                ],
                Stroke::new(
                    1.0_f32,
                    Palette::for_appearance(&self.config.current.appearance, 0.0).line,
                ),
            );
        }
        for index in 0..self.dock_visible_count {
            let app = &self.dock_apps[self.dock_visible_app_index(index)];
            let center = Pos2::new(
                dock_shifted_icon_left(
                    rect,
                    index,
                    size,
                    pinned,
                    separator,
                    action_index,
                    action_width,
                ) + size / 2.0,
                rect.center().y,
            );
            let hovered = hover == Some(index);
            let running = !app.windows.is_empty();
            let slot_rect = Rect::from_center_size(center, Vec2::splat(size));
            let icon_rect = Rect::from_center_size(center, Vec2::splat(size - 2.0));
            let highlight = Rect::from_center_size(center, Vec2::splat(size + 2.0));
            if hovered || running {
                let alpha = if hovered {
                    13
                } else if app.active {
                    12
                } else {
                    8
                };
                ui.painter()
                    .rect_filled(highlight, 9.0, Color32::from_white_alpha(alpha));
            }
            let texture = app.icon.as_ref().and_then(|path| {
                self.icon_cache
                    .entry(path.clone())
                    .or_insert_with(|| load_icon(ctx, path))
                    .as_ref()
            });
            if let Some(texture) = texture {
                let [width, height] = texture.size();
                let fit = (size - 2.0) / width.max(height) as f32;
                let image_rect = Rect::from_center_size(
                    center,
                    Vec2::new(width as f32 * fit, height as f32 * fit),
                );
                ui.painter().image(
                    texture.id(),
                    image_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                ui.painter()
                    .rect_filled(icon_rect, 7.0, with_alpha(accent, 0.28));
                ui.painter().text(
                    icon_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    app.name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string(),
                    FontId::proportional(size * 0.60),
                    text,
                );
            }
            if running {
                let (width, height, alpha) = if app.active {
                    (16.0, 2.5, 0.85)
                } else {
                    (8.0, 2.0, 0.38)
                };
                let centers: &[f32] = if app.windows.len() >= 2 {
                    &[-5.0, 5.0]
                } else {
                    &[0.0]
                };
                for offset in centers {
                    let underline = Rect::from_center_size(
                        Pos2::new(slot_rect.center().x + offset, rect.bottom() - 4.0),
                        Vec2::new(if centers.len() == 2 { 6.0 } else { width }, height),
                    );
                    ui.painter()
                        .rect_filled(underline, height / 2.0, with_alpha(accent, alpha));
                }
            }
        }
        if let Some(index) = action_index {
            if action_width > 0.5 {
                let app = &self.dock_apps[self.dock_visible_app_index(index)];
                let icon_right = dock_shifted_icon_left(
                    rect,
                    index,
                    size,
                    pinned,
                    separator,
                    action_index,
                    action_width,
                ) + size;
                let clip = Rect::from_min_max(
                    Pos2::new(icon_right, rect.top()),
                    Pos2::new(icon_right + action_width, rect.bottom()),
                );
                let painter = ui.painter().with_clip_rect(clip);
                let strip = Rect::from_min_max(
                    Pos2::new(icon_right + 2.0, rect.center().y - 19.0),
                    Pos2::new(icon_right + action_width - 2.0, rect.center().y + 19.0),
                );
                if strip.width() > 0.0 {
                    painter.rect_filled(strip, 14.0, with_alpha(accent, 0.10));
                }
                for (slot, action) in dock_actions_for(app).into_iter().enumerate() {
                    let button = dock_action_rect(rect, icon_right, slot);
                    let hovered = ui
                        .input(|input| input.pointer.hover_pos())
                        .is_some_and(|pos| button.contains(pos) && clip.contains(pos));
                    if hovered {
                        painter.rect_filled(button, 10.0, Color32::from_white_alpha(13));
                    }
                    icons::paint(
                        &painter,
                        action.glyph(app.pinned),
                        button.center(),
                        16.0,
                        text,
                    );
                }
            }
        }
        let trigger = quick_trigger_rect(rect);
        if ui
            .input(|input| input.pointer.hover_pos())
            .is_some_and(|pos| trigger.contains(pos))
        {
            ui.painter()
                .rect_filled(trigger, 9.0, Color32::from_white_alpha(13));
        }
        icons::paint(ui.painter(), Glyph::ChevronUp, trigger.center(), 18.0, text);
    }

    fn paint_quick_drawer(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        dock: Rect,
        now: Instant,
        screen_width: f32,
        suspended: bool,
    ) -> (Option<Rect>, Option<Rect>) {
        let pinned_total = self.dock_apps.iter().take_while(|app| app.pinned).count();
        let pinned_row0 = self.dock_pinned_count();
        let running_row0 = self.dock_visible_count.saturating_sub(pinned_row0);
        let pinned_overflow = pinned_total - pinned_row0;
        let running_overflow = self.dock_apps.len() - pinned_total - running_row0;
        let pinned_pages = pinned_overflow.div_ceil(cards::QUICK_PIN_PAGE).max(1);
        let running_pages = running_overflow.div_ceil(cards::QUICK_RUNNING_PAGE).max(1);
        self.quick_pinned_page = self.quick_pinned_page.min(pinned_pages - 1);
        self.quick_running_page = self.quick_running_page.min(running_pages - 1);
        if self
            .quick_actions
            .as_ref()
            .is_some_and(|id| !self.dock_apps.iter().any(|app| &app.id == id))
        {
            self.quick_actions = None;
        }
        let pinned_start = pinned_row0 + self.quick_pinned_page * cards::QUICK_PIN_PAGE;
        let running_start =
            pinned_total + running_row0 + self.quick_running_page * cards::QUICK_RUNNING_PAGE;
        let layout = cards::quick_apps_layout(
            dock,
            screen_width,
            pinned_total.saturating_sub(pinned_start),
            self.dock_apps.len().saturating_sub(running_start),
            self.dock_grid_divider_x(dock),
            self.config.current.modules.dock.icon_size,
            DOCK_ICON_GAP,
            pinned_total < self.dock_apps.len(),
            self.quick_actions.is_some(),
        );
        let pointer = ui.input(|input| input.pointer.hover_pos());
        let trigger_inside =
            !suspended && pointer.is_some_and(|pos| quick_trigger_rect(dock).contains(pos));
        let drawer_inside = !suspended
            && self.quick_open
            && (pointer.is_some_and(|pos| layout.rect.contains(pos))
                || (self.dock_preview.is_some() && self.quick_preview_anchor.is_some()));
        if trigger_inside {
            let started = self.quick_hover_started.get_or_insert(now);
            if now.saturating_duration_since(*started) >= QUICK_HOVER_DELAY {
                self.quick_open = true;
                self.dock_preview = None;
                self.close_dock_actions(now);
            } else {
                ctx.request_repaint_after(
                    QUICK_HOVER_DELAY - now.saturating_duration_since(*started),
                );
            }
        } else {
            self.quick_hover_started = None;
        }
        if trigger_inside || drawer_inside {
            self.quick_last_inside = Some(now);
        } else if self.quick_open {
            let elapsed = self
                .quick_last_inside
                .map_or(QUICK_LEAVE_GRACE, |at| now.saturating_duration_since(at));
            if elapsed >= QUICK_LEAVE_GRACE || suspended {
                self.quick_open = false;
                self.quick_actions = None;
                self.quick_preview_anchor = None;
                self.dock_preview = None;
            } else {
                ctx.request_repaint_after(QUICK_LEAVE_GRACE - elapsed);
            }
        }
        let target = if self.quick_open { 1.0 } else { 0.0 };
        if self.quick_reveal.target() != target {
            self.quick_reveal.go(
                now,
                target,
                Some(if self.quick_open {
                    motion::PANEL
                } else {
                    motion::RETREAT
                }),
            );
        }
        let progress = self.quick_reveal.value(now).clamp(0.0, 1.0);
        if progress <= 0.001 || suspended {
            return (None, None);
        }
        let visible = Rect::from_min_max(
            Pos2::new(
                dock.left() + (layout.rect.left() - dock.left()) * progress,
                dock.top() - (layout.rect.height() - dock.height()) * progress,
            ),
            Pos2::new(
                dock.right() + (layout.rect.right() - dock.right()) * progress,
                dock.bottom(),
            ),
        );
        let mut drawer = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("quick-apps-drawer")
                .max_rect(layout.rect),
        );
        drawer.set_clip_rect(visible.intersect(ui.clip_rect()));
        let surface = Palette::for_appearance(&self.config.current.appearance, progress);
        glass::fill(drawer.painter(), visible, 24.0, &surface);
        glass::rim(
            drawer.painter(),
            visible,
            24.0,
            self.config.current.appearance.border_width,
            &surface,
        );
        cards::paint_quick_apps(&drawer, &layout, pinned_pages, running_pages);
        self.paint_dock(
            ctx,
            &drawer,
            dock,
            now,
            None,
            false,
            Palette::for_appearance(&self.config.current.appearance, 0.0).accent,
            Palette::for_appearance(&self.config.current.appearance, 0.0).text,
            false,
        );
        if self.quick_open && pinned_pages > 1 {
            if drawer
                .interact(
                    layout.pinned_back,
                    Id::new("quick-pinned-back"),
                    Sense::click(),
                )
                .clicked()
            {
                self.quick_pinned_page = (self.quick_pinned_page + pinned_pages - 1) % pinned_pages;
                self.quick_actions = None;
                self.quick_preview_anchor = None;
            }
            if drawer
                .interact(
                    layout.pinned_next,
                    Id::new("quick-pinned-next"),
                    Sense::click(),
                )
                .clicked()
            {
                self.quick_pinned_page = (self.quick_pinned_page + 1) % pinned_pages;
                self.quick_actions = None;
                self.quick_preview_anchor = None;
            }
        }
        if self.quick_open && running_pages > 1 {
            if drawer
                .interact(
                    layout.running_back,
                    Id::new("quick-running-back"),
                    Sense::click(),
                )
                .clicked()
            {
                self.quick_running_page =
                    (self.quick_running_page + running_pages - 1) % running_pages;
                self.quick_actions = None;
                self.quick_preview_anchor = None;
            }
            if drawer
                .interact(
                    layout.running_next,
                    Id::new("quick-running-next"),
                    Sense::click(),
                )
                .clicked()
            {
                self.quick_running_page = (self.quick_running_page + 1) % running_pages;
                self.quick_actions = None;
                self.quick_preview_anchor = None;
            }
        }
        let mut tooltip = None;
        let mut activate = None;
        for (cell, index) in layout.pinned_cells.iter().copied().zip(pinned_start..) {
            if let Some(app) = self.dock_apps.get(index).cloned() {
                self.paint_quick_app(
                    &drawer,
                    cell,
                    &app,
                    now,
                    &mut tooltip,
                    &mut activate,
                    index,
                    false,
                );
            }
        }
        for (cell, index) in layout.running_cells.iter().copied().zip(running_start..) {
            if let Some(app) = self.dock_apps.get(index).cloned() {
                self.paint_quick_app(
                    &drawer,
                    cell,
                    &app,
                    now,
                    &mut tooltip,
                    &mut activate,
                    index,
                    false,
                );
            }
        }
        if let (Some(id), Some(actions)) = (self.quick_actions.clone(), layout.actions) {
            if let Some(index) = self.dock_apps.iter().position(|app| app.id == id) {
                let app = self.dock_apps[index].clone();
                let available = dock_actions_for(&app);
                drawer
                    .painter()
                    .rect_filled(actions, 10.0, Color32::from_white_alpha(12));
                let width = actions.width() / available.len() as f32;
                for (slot, action) in available.into_iter().enumerate() {
                    let button = Rect::from_min_size(
                        Pos2::new(actions.left() + slot as f32 * width, actions.top()),
                        Vec2::new(width, actions.height()),
                    );
                    let response =
                        drawer.interact(button, Id::new(("quick-action", slot)), Sense::click());
                    if response.hovered() {
                        drawer.painter().rect_filled(
                            button.shrink(2.0),
                            8.0,
                            Color32::from_white_alpha(13),
                        );
                    }
                    icons::paint(
                        drawer.painter(),
                        action.glyph(app.pinned),
                        Pos2::new(button.left() + 18.0, button.center().y),
                        15.0,
                        Color32::WHITE,
                    );
                    drawer.painter().text(
                        Pos2::new(button.left() + 34.0, button.center().y),
                        egui::Align2::LEFT_CENTER,
                        action.label(app.pinned),
                        FontId::proportional(11.0),
                        Color32::WHITE,
                    );
                    if response.clicked() {
                        self.run_dock_action(index, action);
                        self.quick_actions = None;
                        ctx.request_repaint();
                    }
                }
            }
        }
        if let Some(index) = activate {
            self.activate_app(index);
            self.quick_open = false;
            self.quick_actions = None;
            self.quick_last_inside = None;
            self.quick_preview_anchor = None;
            ctx.request_repaint();
        }
        (Some(visible), tooltip)
    }

    fn paint_quick_app(
        &mut self,
        ui: &egui::Ui,
        cell: Rect,
        app: &apps::App,
        _now: Instant,
        tooltip: &mut Option<Rect>,
        activate: &mut Option<usize>,
        index: usize,
        inside_launcher: bool,
    ) {
        let hit = cell;
        let response = ui.interact(hit, Id::new(("quick-app", &app.id)), Sense::click());
        let running = !app.windows.is_empty();
        if response.hovered() || running {
            let alpha = if response.hovered() {
                13
            } else if app.active {
                12
            } else {
                8
            };
            ui.painter()
                .rect_filled(hit.expand(1.0), 9.0, Color32::from_white_alpha(alpha));
        }
        let size = hit.width() - 2.0;
        let center = hit.center();
        let texture = app.icon.as_ref().and_then(|path| {
            self.icon_cache
                .entry(path.clone())
                .or_insert_with(|| load_icon(ui.ctx(), path))
                .as_ref()
        });
        if let Some(texture) = texture {
            let [width, height] = texture.size();
            let fit = size / width.max(height) as f32;
            ui.painter().image(
                texture.id(),
                Rect::from_center_size(center, Vec2::new(width as f32 * fit, height as f32 * fit)),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            ui.painter().rect_filled(
                Rect::from_center_size(center, Vec2::splat(size)),
                7.0,
                with_alpha(
                    Palette::for_appearance(&self.config.current.appearance, 0.0).accent,
                    0.28,
                ),
            );
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                app.name
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string(),
                FontId::proportional(hit.width() * 0.60),
                Palette::for_appearance(&self.config.current.appearance, 0.0).text,
            );
        }
        if running {
            ui.painter().rect_filled(
                Rect::from_center_size(
                    Pos2::new(hit.center().x, hit.bottom() - 2.0),
                    Vec2::new(10.0, 2.0),
                ),
                1.0,
                Color32::WHITE,
            );
        }
        if response.hovered() {
            if app.windows.len() >= 2 {
                self.quick_preview_anchor = Some((app.id.clone(), hit));
            } else {
                *tooltip = Some(dock_tooltip(
                    ui,
                    hit,
                    hit,
                    &app.name,
                    ui.ctx().screen_rect().width(),
                ));
            }
        }
        if response.secondary_clicked() {
            if inside_launcher {
                self.toggle_launcher_pin(&app.id);
            } else {
                self.quick_actions = Some(app.id.clone());
                self.dock_preview = None;
            }
            ui.ctx().request_repaint();
        } else if response.clicked() {
            *activate = Some(index);
        }
    }

    fn paint_launcher_dock_grid(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        dock: Rect,
        screen_width: f32,
        now: Instant,
    ) {
        let pinned_total = self.dock_apps.iter().take_while(|app| app.pinned).count();
        let pinned_row0 = self.dock_pinned_count();
        let running_row0 = self.dock_visible_count.saturating_sub(pinned_row0);
        let pinned_overflow = pinned_total - pinned_row0;
        let running_overflow = self.dock_apps.len() - pinned_total - running_row0;
        let pinned_pages = pinned_overflow.div_ceil(cards::QUICK_PIN_PAGE).max(1);
        let running_pages = running_overflow.div_ceil(cards::QUICK_RUNNING_PAGE).max(1);
        self.quick_pinned_page = self.quick_pinned_page.min(pinned_pages - 1);
        self.quick_running_page = self.quick_running_page.min(running_pages - 1);
        let pinned_start = pinned_row0 + self.quick_pinned_page * cards::QUICK_PIN_PAGE;
        let running_start =
            pinned_total + running_row0 + self.quick_running_page * cards::QUICK_RUNNING_PAGE;
        let layout = cards::quick_apps_layout(
            dock,
            screen_width,
            pinned_total.saturating_sub(pinned_start),
            self.dock_apps.len().saturating_sub(running_start),
            self.dock_grid_divider_x(dock),
            self.config.current.modules.dock.icon_size,
            DOCK_ICON_GAP,
            pinned_total < self.dock_apps.len(),
            false,
        );
        let mut grid = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("launcher-dock-grid")
                .max_rect(layout.rect),
        );
        grid.set_clip_rect(layout.rect.intersect(ui.clip_rect()));
        cards::paint_quick_apps(&grid, &layout, pinned_pages, running_pages);
        if pinned_pages > 1 {
            if grid
                .interact(
                    layout.pinned_back,
                    Id::new("launcher-pinned-back"),
                    Sense::click(),
                )
                .clicked()
            {
                self.quick_pinned_page = (self.quick_pinned_page + pinned_pages - 1) % pinned_pages;
            }
            if grid
                .interact(
                    layout.pinned_next,
                    Id::new("launcher-pinned-next"),
                    Sense::click(),
                )
                .clicked()
            {
                self.quick_pinned_page = (self.quick_pinned_page + 1) % pinned_pages;
            }
        }
        if running_pages > 1 {
            if grid
                .interact(
                    layout.running_back,
                    Id::new("launcher-running-back"),
                    Sense::click(),
                )
                .clicked()
            {
                self.quick_running_page =
                    (self.quick_running_page + running_pages - 1) % running_pages;
            }
            if grid
                .interact(
                    layout.running_next,
                    Id::new("launcher-running-next"),
                    Sense::click(),
                )
                .clicked()
            {
                self.quick_running_page = (self.quick_running_page + 1) % running_pages;
            }
        }
        let mut tooltip = None;
        let mut activate = None;
        for (cell, index) in layout.pinned_cells.iter().copied().zip(pinned_start..) {
            if let Some(app) = self.dock_apps.get(index).cloned() {
                self.paint_quick_app(
                    &grid,
                    cell,
                    &app,
                    now,
                    &mut tooltip,
                    &mut activate,
                    index,
                    true,
                );
            }
        }
        for (cell, index) in layout.running_cells.iter().copied().zip(running_start..) {
            if let Some(app) = self.dock_apps.get(index).cloned() {
                self.paint_quick_app(
                    &grid,
                    cell,
                    &app,
                    now,
                    &mut tooltip,
                    &mut activate,
                    index,
                    true,
                );
            }
        }
        if let Some(index) = activate {
            self.activate_app(index);
            self.platform.forget_launcher_focus();
            self.launcher_open = false;
            ctx.request_repaint();
        }
    }

    fn paint_dock_preview(
        &mut self,
        ui: &egui::Ui,
        dock: Rect,
        now: Instant,
        screen_width: f32,
        raw_presses: &[(i16, i16)],
        scale: f32,
        viewport_height: f32,
    ) -> Option<Rect> {
        let pointer = ui.input(|input| input.pointer.hover_pos());
        let size = self.config.current.modules.dock.icon_size;
        let pinned = self.dock_pinned_count();
        let separator = self.dock_separator_width();
        let (action_index, action_width) = self.dock_action_geometry(now);
        let dock_hover = dock_hover_index(
            pointer,
            dock,
            size,
            self.dock_visible_count,
            pinned,
            action_index,
            action_width,
        )
        .map(|slot| self.dock_visible_app_index(slot));
        let quick_hover = self.quick_preview_anchor.as_ref().and_then(|(id, rect)| {
            (self.quick_open && pointer.is_some_and(|pos| rect.contains(pos)))
                .then(|| self.dock_apps.iter().position(|app| &app.id == id))
                .flatten()
        });
        let hover_index = quick_hover.or(dock_hover);
        let hovered_id = hover_index.map(|index| self.dock_apps[index].id.clone());
        if self.dock_preview_suppressed.as_ref() != hovered_id.as_ref() {
            self.dock_preview_suppressed = None;
        }
        let strip_open = self.dock_actions.as_ref().is_some_and(|strip| strip.open);
        if strip_open {
            self.dock_preview = None;
            return None;
        }
        let candidate = hover_index
            .filter(|&index| self.dock_apps[index].windows.len() >= 2)
            .filter(|&index| {
                self.dock_preview_suppressed.as_deref() != Some(&self.dock_apps[index].id)
            });
        if candidate.is_none()
            && hover_index.is_some_and(|index| {
                self.dock_preview
                    .as_ref()
                    .is_some_and(|preview| preview.app_id != self.dock_apps[index].id)
            })
        {
            self.dock_preview = None;
        }
        if let Some(index) = candidate {
            let app_id = &self.dock_apps[index].id;
            if self
                .dock_preview
                .as_ref()
                .is_none_or(|preview| &preview.app_id != app_id)
            {
                let mut reveal = Animated::new(0.0);
                reveal.go(now, 1.0, Some(motion::PANEL));
                self.dock_preview = Some(DockPreview {
                    app_id: app_id.clone(),
                    reveal,
                    last_inside: now,
                    scroll: 0.0,
                });
            }
        }
        let app = self
            .dock_preview
            .as_ref()
            .and_then(|preview| self.dock_apps.iter().find(|app| app.id == preview.app_id))
            .filter(|app| app.windows.len() >= 2)
            .cloned();
        let Some(app) = app else {
            self.dock_preview = None;
            return None;
        };
        let index = self.dock_apps.iter().position(|item| item.id == app.id)?;
        let quick_icon = self
            .quick_preview_anchor
            .as_ref()
            .filter(|(id, _)| self.quick_open && id == &app.id)
            .map(|(_, rect)| *rect);
        let icon = quick_icon.unwrap_or_else(|| {
            let icon_left = dock_shifted_icon_left(
                dock,
                index,
                size,
                pinned,
                separator,
                action_index,
                action_width,
            );
            Rect::from_min_size(
                Pos2::new(icon_left, dock.center().y - size / 2.0),
                Vec2::splat(size),
            )
        });
        let full = dock_preview_rect(
            icon,
            quick_icon.unwrap_or(dock),
            app.windows.len(),
            screen_width,
        );
        let preview = self.dock_preview.as_mut()?;
        let reveal = preview.reveal.value(now).clamp(0.0, 1.0);
        let visible = Rect::from_min_max(
            Pos2::new(full.left(), full.bottom() - full.height() * reveal),
            full.max,
        );
        let inside = pointer.is_some_and(|pos| icon.contains(pos) || visible.contains(pos));
        if inside {
            preview.last_inside = now;
            if preview.reveal.target() != 1.0 {
                preview.reveal.go(now, 1.0, Some(motion::PANEL));
            }
        } else {
            let elapsed = now.saturating_duration_since(preview.last_inside);
            let grace = Duration::from_millis(160);
            if elapsed >= grace {
                if preview.reveal.target() != 0.0 {
                    preview.reveal.go(now, 0.0, Some(motion::RETREAT));
                }
            } else {
                ui.ctx().request_repaint_after(grace - elapsed);
            }
        }
        let root_left = self.platform.monitor.x as f32 / scale;
        let root_top = (self.platform.monitor.y as f32 + self.platform.monitor.height as f32)
            / scale
            - viewport_height;
        let raw_outside = raw_presses.iter().any(|(x, y)| {
            let pos = Pos2::new(*x as f32 / scale - root_left, *y as f32 / scale - root_top);
            !icon.contains(pos) && !visible.contains(pos)
        });
        let local_outside = ui.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !icon.contains(pos) && !visible.contains(pos))
        });
        if raw_outside || local_outside {
            self.dock_preview_suppressed = Some(app.id);
            self.dock_preview = None;
            return None;
        }
        if preview.reveal.target() == 0.0 && preview.reveal.settled(now) {
            self.dock_preview = None;
            return None;
        }
        if !preview.reveal.settled(now) {
            ui.ctx().request_repaint();
        }
        let painter = ui.painter().with_clip_rect(visible);
        painter.rect_filled(full, 10.0, Color32::from_rgba_unmultiplied(25, 27, 39, 245));
        painter.rect_stroke(
            full,
            10.0,
            Stroke::new(1.0_f32, Color32::from_white_alpha(35)),
            StrokeKind::Inside,
        );
        let content_height = 12.0 + app.windows.len() as f32 * 32.0;
        let max_scroll = (content_height - full.height()).max(0.0);
        if pointer.is_some_and(|pos| visible.contains(pos)) {
            let wheel = ui.input(|input| input.raw_scroll_delta.y);
            preview.scroll = (preview.scroll - wheel).clamp(0.0, max_scroll);
        } else {
            preview.scroll = preview.scroll.min(max_scroll);
        }
        let mut clicked = None;
        for (row_index, &window) in app.windows.iter().enumerate() {
            let row = Rect::from_min_size(
                Pos2::new(
                    full.left() + 6.0,
                    full.top() + 6.0 + row_index as f32 * 32.0 - preview.scroll,
                ),
                Vec2::new(full.width() - 12.0, 32.0),
            );
            let hit = row.intersect(visible.shrink2(Vec2::new(0.0, 4.0)));
            if hit.width() <= 0.0 || hit.height() <= 0.0 {
                continue;
            }
            let response = ui
                .interact(
                    hit,
                    ui.id().with(("dock-preview-row", window)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.hovered() {
                painter.rect_filled(row, 7.0, Color32::from_white_alpha(13));
            }
            let close = Rect::from_center_size(
                Pos2::new(row.right() - 16.0, row.center().y),
                Vec2::splat(24.0),
            );
            let close_hovered = pointer.is_some_and(|pos| close.contains(pos));
            icons::paint(
                &painter,
                Glyph::Close,
                close.center(),
                14.0,
                if close_hovered {
                    Color32::WHITE
                } else {
                    Color32::from_gray(180)
                },
            );
            let title = self
                .dock_windows
                .get(&window)
                .filter(|title| !title.is_empty())
                .map(String::as_str)
                .unwrap_or(&app.name);
            let galley = truncated_dock_title(ui, title, row.width() - 48.0);
            painter.galley(
                Pos2::new(row.left() + 9.0, row.center().y - galley.size().y / 2.0),
                galley,
                Color32::WHITE,
            );
            if response.clicked() {
                clicked = Some((window, close_hovered));
            }
        }
        if let Some((window, close)) = clicked {
            if close {
                if self.window_close_commands.try_send(window).is_err() {
                    eprintln!("khoai-bar: window close queue unavailable");
                }
                self.last_apps_poll = now - Duration::from_secs(1);
            } else {
                if let Err(error) = self.platform.activate_window(window) {
                    eprintln!("khoai-bar: could not focus window: {error}");
                }
                self.dock_preview_suppressed = Some(app.id);
                self.dock_preview = None;
                return None;
            }
        }
        Some(visible)
    }

    fn activate_app(&self, index: usize) {
        let Some(app) = self.dock_apps.get(index) else {
            return;
        };
        if let Some(&window) = app.windows.first() {
            if let Err(error) = self.platform.activate_window(window) {
                eprintln!("khoai-bar: could not focus app: {error}");
            }
        } else if let Err(error) = apps::launch(app) {
            eprintln!("khoai-bar: could not launch app: {error}");
        }
    }

    fn toggle_dock_actions(&mut self, index: usize, now: Instant) {
        let Some(app) = self.dock_apps.get(index) else {
            return;
        };
        if self
            .dock_actions
            .as_ref()
            .is_some_and(|strip| strip.app_id == app.id && strip.open)
        {
            self.close_dock_actions(now);
        } else {
            self.dock_preview = None;
            self.dock_actions = Some(DockActionStrip {
                app_id: app.id.clone(),
                open: true,
            });
            self.dock_action_width.go(
                now,
                dock_action_extent(dock_actions_for(app).len()),
                Some(motion::PANEL),
            );
        }
    }

    fn close_dock_actions(&mut self, now: Instant) {
        if let Some(strip) = self.dock_actions.as_mut() {
            strip.open = false;
            self.dock_action_width.go(now, 0.0, Some(motion::RETREAT));
        }
    }

    fn dock_action_at(&self, rect: Rect, point: Pos2, now: Instant) -> Option<DockAction> {
        let strip = self.dock_actions.as_ref()?;
        if !strip.open {
            return None;
        }
        let (Some(index), width) = self.dock_action_geometry(now) else {
            return None;
        };
        let size = self.config.current.modules.dock.icon_size;
        let pinned = self.dock_pinned_count();
        let separator = self.dock_separator_width();
        let app = &self.dock_apps[self.dock_visible_app_index(index)];
        let icon_right =
            dock_shifted_icon_left(rect, index, size, pinned, separator, Some(index), width) + size;
        let visible = Rect::from_min_max(
            Pos2::new(icon_right, rect.top()),
            Pos2::new(icon_right + width, rect.bottom()),
        );
        dock_actions_for(app)
            .into_iter()
            .enumerate()
            .find_map(|(slot, action)| {
                (visible.contains(point)
                    && dock_action_rect(rect, icon_right, slot).contains(point))
                .then_some(action)
            })
    }

    fn run_dock_action(&mut self, index: usize, action: DockAction) {
        let Some(app) = self.dock_apps.get(index).cloned() else {
            return;
        };
        match action {
            DockAction::Pin => {
                let previous = self.config.current.modules.dock.clone();
                let mut pins: Vec<String> = self
                    .dock_apps
                    .iter()
                    .filter(|item| item.pinned)
                    .map(|item| item.id.clone())
                    .collect();
                if app.pinned {
                    pins.retain(|id| id != &app.id);
                } else {
                    pins.insert(0, app.id.clone());
                }
                self.config.current.modules.dock.pinned = pins;
                self.config.current.modules.dock.use_favorites = false;
                if let Err(error) = self.config.save() {
                    self.config.current.modules.dock = previous;
                    eprintln!("khoai-bar: could not save dock pins: {error}");
                } else {
                    self.last_apps_poll = Instant::now() - Duration::from_secs(1);
                    if let Ok(windows) = self.platform.app_windows() {
                        self.dock_apps = self.app_catalog.apps_with_favorites(
                            &self.config.current.modules.dock.pinned,
                            self.config.current.modules.dock.use_favorites,
                            &windows,
                        );
                    }
                    let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
                    panel.config = self.config.current.clone();
                    panel.revision = panel.revision.wrapping_add(1);
                    self.panel_revision = panel.revision;
                }
            }
            DockAction::NewWindow => {
                if let Err(error) = apps::launch(&app) {
                    eprintln!("khoai-bar: could not launch new window: {error}");
                }
            }
            DockAction::Close => {
                if let Err(error) = self.platform.close_windows(&app.windows) {
                    eprintln!("khoai-bar: could not close app windows: {error}");
                }
            }
        }
    }

    fn toggle_launcher(&mut self, now: Instant) {
        self.launcher_open = !self.launcher_open;
        if let Err(error) = self.platform.set_launcher_focus(self.launcher_open) {
            eprintln!("khoai-bar: launcher focus update failed: {error}");
        }
        self.launcher_outside_armed = false;
        if self.launcher_open {
            self.quick_open = false;
            self.quick_actions = None;
            self.quick_preview_anchor = None;
            self.dashboard
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .open = false;
            self.launcher_state.query.clear();
            self.launcher_state.page = 0;
            self.launcher_state.folder = None;
            self.launcher_state.folder_editing = false;
            self.launcher_state.focus_search = true;
            self.manual_hide_pending = false;
            self.dock_preview = None;
            self.close_dock_actions(now);
        }
    }

    fn toggle_launcher_pin(&mut self, id: &str) {
        let previous = self.config.current.modules.dock.clone();
        let mut pins: Vec<String> = self
            .dock_apps
            .iter()
            .filter(|app| app.pinned)
            .map(|app| app.id.clone())
            .collect();
        if pins.iter().any(|pin| pin == id) {
            pins.retain(|pin| pin != id);
        } else {
            pins.insert(0, id.to_string());
        }
        self.config.current.modules.dock.pinned = pins;
        self.config.current.modules.dock.use_favorites = false;
        if let Err(error) = self.config.save() {
            self.config.current.modules.dock = previous;
            eprintln!("khoai-bar: could not save launcher pin: {error}");
            return;
        }
        self.last_apps_poll = Instant::now() - Duration::from_secs(1);
        if let Ok(windows) = self.platform.app_windows() {
            self.dock_apps = self.app_catalog.apps_with_favorites(
                &self.config.current.modules.dock.pinned,
                false,
                &windows,
            );
        }
        let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
        panel.config = self.config.current.clone();
        panel.revision = panel.revision.wrapping_add(1);
        self.panel_revision = panel.revision;
    }

    fn place_dock_pin(&mut self, id: &str, slot: usize) {
        let mut pins: Vec<String> = self
            .dock_apps
            .iter()
            .filter(|app| app.pinned)
            .map(|app| app.id.clone())
            .collect();
        let original = pins.clone();
        let previous_slot = pins.iter().position(|pin| pin == id);
        pins.retain(|pin| pin != id);
        let slot = if previous_slot.is_some_and(|old| old < slot) {
            slot.saturating_sub(1)
        } else {
            slot
        };
        let slot = slot.min(pins.len());
        pins.insert(slot, id.to_string());
        if pins == original && !self.config.current.modules.dock.use_favorites {
            return;
        }
        let previous = self.config.current.modules.dock.clone();
        self.config.current.modules.dock.pinned = pins;
        self.config.current.modules.dock.use_favorites = false;
        if let Err(error) = self.config.save() {
            self.config.current.modules.dock = previous;
            eprintln!("khoai-bar: could not save dock order: {error}");
            return;
        }
        self.last_apps_poll = Instant::now() - Duration::from_secs(1);
        if let Ok(windows) = self.platform.app_windows() {
            self.dock_apps = self.app_catalog.apps_with_favorites(
                &self.config.current.modules.dock.pinned,
                false,
                &windows,
            );
        }
        let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
        panel.config = self.config.current.clone();
        panel.revision = panel.revision.wrapping_add(1);
        self.panel_revision = panel.revision;
    }

    fn save_launcher_preferences(&mut self, previous: crate::config::Launcher) {
        if let Err(error) = self.config.save() {
            self.config.current.modules.launcher = previous;
            eprintln!("khoai-bar: could not save launcher layout: {error}");
            return;
        }
        self.refresh_launcher_folders();
        let mut panel = self.panel.lock().unwrap_or_else(|p| p.into_inner());
        panel.config = self.config.current.clone();
        panel.revision = panel.revision.wrapping_add(1);
        self.panel_revision = panel.revision;
    }

    fn place_launcher_item(
        &mut self,
        id: String,
        folder: Option<String>,
        order: Vec<String>,
        pages: Option<Vec<Vec<String>>>,
    ) {
        let previous = self.config.current.modules.launcher.clone();
        let prefs = &mut self.config.current.modules.launcher;
        prefs
            .memberships
            .insert(id, folder.clone().unwrap_or_default());
        if let Some(folder_id) = folder {
            prefs.folder_order.insert(
                folder_id,
                order
                    .into_iter()
                    .filter_map(|key| key.strip_prefix("app:").map(str::to_owned))
                    .collect(),
            );
        } else {
            prefs.item_order = order;
        }
        if let Some(mut pages) = pages {
            while pages.len() > 1 && pages.last().is_some_and(Vec::is_empty) {
                pages.pop();
            }
            prefs.item_order = pages.iter().flatten().cloned().collect();
            prefs.item_pages = pages;
        }
        self.save_launcher_preferences(previous);
    }

    fn rename_launcher_folder(&mut self, id: String, name: String) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let previous = self.config.current.modules.launcher.clone();
        self.config
            .current
            .modules
            .launcher
            .folder_names
            .insert(id, name.to_string());
        self.save_launcher_preferences(previous);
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
        if !self.config.current.modules.dock.enabled {
            self.dock_preview = None;
            self.dock_preview_suppressed = None;
            self.launcher_open = false;
            self.launcher_state.end_drag();
            self.dock_drag = None;
            self.dock_press = None;
            self.quick_open = false;
            self.quick_actions = None;
            self.quick_preview_anchor = None;
        }
        let scale = ctx.pixels_per_point();
        if (scale - self.last_scale).abs() > f32::EPSILON {
            self.last_scale = scale;
            self.last_viewport_extra = f32::NAN;
            if let Err(error) =
                self.platform
                    .update_strut(&self.config.current, scale, self.manual_hidden)
            {
                eprintln!("khoai-bar: strut update failed: {error}");
            }
        }
        let now = Instant::now();
        while self.super_receiver.try_recv().is_ok() {
            if self.config.current.modules.dock.enabled {
                self.toggle_launcher(now);
                ctx.request_repaint();
            }
        }
        self.refresh_media_visuals(now);
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        let raw_presses = match self.platform.poll_button_presses() {
            Ok(presses) => {
                self.button_query_failed = false;
                presses
            }
            Err(error) => {
                if !self.button_query_failed {
                    eprintln!("khoai-bar: button query failed: {error}");
                    self.button_query_failed = true;
                }
                Vec::new()
            }
        };
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if escape {
            self.launcher_state.end_drag();
            self.dock_drag = None;
            self.dock_press = None;
            self.quick_open = false;
            self.quick_actions = None;
            self.quick_preview_anchor = None;
            if self.launcher_open && !self.launcher_state.query.is_empty() {
                self.launcher_state.query.clear();
                self.launcher_state.page = 0;
                self.launcher_state.focus_search = true;
            } else if self.launcher_open && self.launcher_state.folder.is_some() {
                self.launcher_state.close_folder(now);
                self.launcher_state.focus_search = true;
            } else {
                self.launcher_open = false;
                self.close_dock_actions(now);
                self.dock_preview_suppressed = self
                    .dock_preview
                    .as_ref()
                    .map(|preview| preview.app_id.clone());
                self.dock_preview = None;
            }
        }
        if self
            .dock_actions
            .as_ref()
            .is_some_and(|strip| !self.dock_apps.iter().any(|app| app.id == strip.app_id))
        {
            self.dock_actions = None;
            self.dock_action_width.set(0.0);
        }
        if self.dock_actions.as_ref().is_some_and(|strip| !strip.open)
            && self.dock_action_width.settled(now)
        {
            self.dock_actions = None;
            self.dock_action_width.set(0.0);
        }
        if let Some(strip) = self.dock_actions.as_ref().filter(|strip| strip.open) {
            if let Some(app) = self.dock_apps.iter().find(|app| app.id == strip.app_id) {
                let target = dock_action_extent(dock_actions_for(app).len());
                if self.dock_action_width.target() != target {
                    self.dock_action_width.go(now, target, Some(motion::PANEL));
                }
            }
        }
        if ctx.input(|input| input.pointer.any_pressed()) {
            self.card_release_suppressed = false;
        }
        let active_card = self.active_card;
        let card_open = {
            let mut dashboard = self.dashboard.lock().unwrap_or_else(|p| p.into_inner());
            if escape {
                dashboard.open = false;
            }
            dashboard.open
        };
        if card_open && active_card == "system_stats" {
            self.volume_osd = None;
            self.volume_osd_height.set(0.0);
        } else {
            let open = self.volume_osd.is_some_and(|osd| {
                (osd.dragging && ctx.input(|input| input.pointer.primary_down()))
                    || now.saturating_duration_since(osd.changed_at) < STATUS_OSD_HOLD
            });
            let target = if open { STATUS_OSD_HEIGHT } else { 0.0 };
            if self.volume_osd_height.target() != target {
                self.volume_osd_height.go(
                    now,
                    target,
                    Some(if open { motion::PANEL } else { motion::RETREAT }),
                );
            }
            if !open && self.volume_osd_height.settled(now) {
                self.volume_osd = None;
            }
        }
        if active_card != "system_stats" || !card_open {
            cards::reset_quick_view(ctx);
        }
        if !card_open {
            self.outside_dismiss_armed = false;
        }
        let config = &self.config.current;
        let height = window_height(config);
        let monitor_height = self.platform.monitor.height as f32 / scale;
        let bar_height = config.appearance.bar_height;
        let bottom_margin = config.appearance.bottom_margin;
        let viewport_extra = (monitor_height - height).max(0.0);
        let viewport_height = ctx.screen_rect().height();
        if (viewport_extra - self.last_viewport_extra).abs() > 0.1
            || (viewport_height - monitor_height).abs() > 1.0
        {
            position_window(ctx, self.platform.monitor, config, viewport_extra);
            self.last_viewport_extra = viewport_extra;
        }
        let should_hide = match config.behavior.hide_mode.as_str() {
            "always" => false,
            "autohide" => true,
            "manual" => self.manual_hidden,
            _ => self.occluded,
        } && !card_open
            && !self.launcher_open
            && self.launcher_morph.is_none()
            && self.card_progress <= 0.0
            && self.dock_preview.is_none()
            && !self.quick_open;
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
        let target = if self.manual_hide_pending {
            self.left_keep_open_at = None;
            1.0
        } else {
            visibility_target(
                self.hidden,
                should_hide,
                self.last_pointer_zones,
                &mut self.left_keep_open_at,
                now,
                Duration::from_millis(config.behavior.hide_delay_ms),
            )
        };
        let step = dt / 0.22;
        if self.hidden < target {
            self.hidden = (self.hidden + step).min(target);
        }
        if self.hidden > target {
            self.hidden = (self.hidden - step).max(target);
        }
        if self.hidden >= 1.0 {
            self.manual_hide_pending = false;
        }
        let eased = self.hidden * self.hidden * (3.0 - 2.0 * self.hidden);
        let y = row_top(
            viewport_height,
            config.appearance.bar_height,
            config.appearance.bottom_margin,
            eased * height,
        );

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let screen_width = self.platform.monitor.width as f32 / scale;
                let preferred_width = if active_card == "clock" {
                    dashboard::card_width(ui, screen_width)
                } else {
                    theme::POPUP_WIDTH
                };
                let card_width = preferred_width.min(
                    (screen_width - 2.0 * self.config.current.appearance.edge_margin).max(1.0),
                );
                let content_height = if card_open || self.card_progress > 0.0 {
                    if active_card == "clock" {
                        dashboard::measure_height(
                            ui,
                            &self.dashboard,
                            &self.config.current.appearance,
                            card_width,
                        )
                    } else {
                        if active_card == "media" {
                            cards::media_height(
                                self.media_snapshots.len(),
                                self.media_selected.is_none(),
                            )
                        } else {
                            if active_card == "system_stats" {
                                cards::quick_height(ctx, &self.status_snapshot)
                            } else {
                                cards::height(active_card)
                            }
                        }
                    }
                } else {
                    0.0
                };
                let card_height =
                    bounded_card_height(content_height, bar_height, monitor_height, bottom_margin);
                let mut islands = self.islands(ui, y, now);
                if !islands.iter().any(|island| island.id == active_card) {
                    self.dashboard
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .open = false;
                    self.card_progress = 0.0;
                    self.card_morph = None;
                    self.closing_cards.clear();
                }
                let appearance = self.config.current.appearance.clone();
                let mut closing_rects = Vec::new();
                self.closing_cards.retain_mut(|closing| {
                    let Some(anchor) = islands
                        .iter()
                        .find(|island| island.id == closing.id)
                        .map(|island| island.rect)
                    else {
                        return false;
                    };
                    let radius = appearance
                        .corner_radius
                        .min(anchor.height() / 2.0)
                        .min(24.0);
                    closing.morph.go(
                        now,
                        [0.0, 0.0, anchor.width(), anchor.height(), radius],
                        Some(motion::RETREAT),
                    );
                    if closing.morph.settled(now) {
                        return false;
                    }
                    let [x, y, w, h, r] = closing.morph.sample(now);
                    let rect = Rect::from_min_size(
                        anchor.min + Vec2::new(x, y),
                        Vec2::new(w.max(1.0), h.max(1.0)),
                    )
                    .intersect(Rect::from_min_max(
                        Pos2::new(appearance.edge_margin, 0.0),
                        Pos2::new(screen_width - appearance.edge_margin, anchor.bottom()),
                    ));
                    closing_rects.push((
                        closing.id,
                        rect,
                        r.max(0.0).min(rect.width().min(rect.height()) / 2.0),
                    ));
                    true
                });
                let mut card_radius = theme::PANEL_RADIUS;
                let card = islands
                    .iter()
                    .find(|island| island.id == active_card)
                    .map(|clock| {
                        let anchor = clock.rect;
                        let collapsed_radius = appearance
                            .corner_radius
                            .min(anchor.height() / 2.0)
                            .min(24.0);
                        let collapsed =
                            [0.0, 0.0, anchor.width(), anchor.height(), collapsed_radius];
                        let mut target_islands = islands.clone();
                        let expanded = morph_islands(
                            &mut target_islands,
                            active_card,
                            card_width,
                            card_height - bar_height,
                            1.0,
                            screen_width,
                            appearance.edge_margin,
                            appearance.island_gap,
                        )
                        .unwrap_or(anchor);
                        let target_rect = expanded_card_target(anchor, expanded, card_height);
                        let target = if card_open {
                            [
                                target_rect.left() - anchor.left(),
                                target_rect.top() - anchor.top(),
                                target_rect.width(),
                                target_rect.height(),
                                theme::PANEL_RADIUS,
                            ]
                        } else {
                            collapsed
                        };
                        let morph = self.card_morph.get_or_insert_with(|| {
                            let start = self.opening_start_rect.take().unwrap_or(anchor);
                            Morph::new([
                                start.left() - anchor.left(),
                                start.top() - anchor.top(),
                                start.width(),
                                start.height(),
                                collapsed_radius,
                            ])
                        });
                        morph.go(
                            now,
                            target,
                            Some(if card_open {
                                motion::PANEL
                            } else {
                                motion::RETREAT
                            }),
                        );
                        let [x, y, width, height, radius] = morph.sample(now);
                        let rect = Rect::from_min_size(
                            anchor.min + Vec2::new(x, y),
                            Vec2::new(width.max(1.0), height.max(1.0)),
                        );
                        // Bound overshoot on small monitors using the same geometry for every layer.
                        let rect = rect.intersect(Rect::from_min_max(
                            Pos2::new(appearance.edge_margin, 0.0),
                            Pos2::new(screen_width - appearance.edge_margin, anchor.bottom()),
                        ));
                        card_radius = radius.max(0.0).min(rect.width().min(rect.height()) / 2.0);
                        self.card_progress = if !card_open && morph.settled(now) {
                            0.0
                        } else {
                            ((rect.height() - bar_height) / (card_height - bar_height).max(1.0))
                                .max(
                                    (rect.width() - anchor.width())
                                        / (card_width - anchor.width()).max(1.0),
                                )
                                .clamp(0.0, 1.0)
                        };
                        rect
                    });
                let base_islands = islands.clone();
                if let Some(card) = card {
                    move_card_neighbors(
                        &mut islands,
                        active_card,
                        card,
                        screen_width,
                        appearance.island_gap,
                    );
                }
                for (closing_id, closing_rect, _) in &closing_rects {
                    let mut displaced = base_islands.clone();
                    move_card_neighbors(
                        &mut displaced,
                        closing_id,
                        *closing_rect,
                        screen_width,
                        appearance.island_gap,
                    );
                    for (island, (base, candidate)) in islands
                        .iter_mut()
                        .zip(base_islands.iter().zip(displaced.iter()))
                    {
                        if island.id == active_card || island.id == *closing_id {
                            continue;
                        }
                        let current_shift = island.rect.left() - base.rect.left();
                        let closing_shift = candidate.rect.left() - base.rect.left();
                        if closing_shift.abs() > current_shift.abs() {
                            island.rect = candidate.rect;
                        }
                    }
                }
                let launcher_rect = islands
                    .iter()
                    .find(|island| island.id == "dock")
                    .map(|dock| dock.rect)
                    .and_then(|dock| {
                        let width = cards::LAUNCHER_WIDTH
                            .min((screen_width - appearance.edge_margin * 2.0).max(1.0));
                        let height = (cards::LAUNCHER_HEIGHT + dock.height())
                            .min((dock.bottom() - 10.0).max(dock.height()));
                        let target = [
                            (dock.center().x - width / 2.0).clamp(
                                appearance.edge_margin,
                                (screen_width - appearance.edge_margin - width)
                                    .max(appearance.edge_margin),
                            ),
                            dock.bottom() - height,
                            width,
                            height,
                            theme::PANEL_RADIUS,
                        ];
                        let collapsed = [
                            dock.left(),
                            dock.top(),
                            dock.width(),
                            dock.height(),
                            dock.height() / 2.0,
                        ];
                        if self.launcher_open && self.launcher_morph.is_none() {
                            self.launcher_morph = Some(Morph::new(collapsed));
                        }
                        let morph = self.launcher_morph.as_mut()?;
                        morph.go(
                            now,
                            if self.launcher_open {
                                target
                            } else {
                                collapsed
                            },
                            Some(if self.launcher_open {
                                motion::PANEL
                            } else {
                                motion::RETREAT
                            }),
                        );
                        if !self.launcher_open && morph.settled(now) {
                            self.launcher_morph = None;
                            return None;
                        }
                        let [x, _y, w, h, radius] = morph.sample(now);
                        Some((
                            Rect::from_min_size(
                                Pos2::new(x, dock.bottom() - h),
                                Vec2::new(w.max(1.0), h.max(1.0)),
                            ),
                            radius,
                        ))
                    });
                if let Some((launcher, radius)) = launcher_rect {
                    if self.launcher_open && self.launcher_outside_armed {
                        let root_left = self.platform.monitor.x as f32 / scale;
                        let root_top = (self.platform.monitor.y as f32
                            + self.platform.monitor.height as f32)
                            / scale
                            - viewport_height;
                        let dock = islands
                            .iter()
                            .find(|island| island.id == "dock")
                            .map(|island| island.rect);
                        if raw_presses.iter().any(|(x, y)| {
                            let point = Pos2::new(
                                *x as f32 / scale - root_left,
                                *y as f32 / scale - root_top,
                            );
                            !launcher.contains(point)
                                && !dock.is_some_and(|rect| dock_grid_rect(rect).contains(point))
                        }) {
                            self.platform.forget_launcher_focus();
                            self.launcher_open = false;
                            self.launcher_outside_armed = false;
                            ctx.request_repaint();
                        }
                    } else if self.launcher_open
                        && raw_presses.is_empty()
                        && !ctx.input(|input| input.pointer.any_down())
                    {
                        self.launcher_outside_armed = true;
                    }
                    let surface = Palette::for_appearance(&appearance, 1.0);
                    let radius = radius
                        .max(0.0)
                        .min(launcher.width().min(launcher.height()) / 2.0);
                    glass::shadow(ui.painter(), launcher, radius);
                    glass::fill(ui.painter(), launcher, radius, &surface);
                }
                if self.dock_actions.as_ref().is_some_and(|strip| strip.open) {
                    let dock = islands
                        .iter()
                        .find(|island| island.id == "dock")
                        .map(|island| island.rect);
                    let root_left = self.platform.monitor.x as f32 / scale;
                    let root_top = (self.platform.monitor.y as f32
                        + self.platform.monitor.height as f32)
                        / scale
                        - viewport_height;
                    let raw_outside = raw_presses.iter().any(|(x, y)| {
                        let point =
                            Pos2::new(*x as f32 / scale - root_left, *y as f32 / scale - root_top);
                        dock.is_none_or(|rect| !rect.contains(point))
                    });
                    let local_outside = ctx.input(|input| {
                        input.pointer.any_pressed()
                            && input
                                .pointer
                                .interact_pos()
                                .is_some_and(|point| dock.is_none_or(|rect| !rect.contains(point)))
                    });
                    if raw_outside || local_outside {
                        self.close_dock_actions(now);
                        ctx.request_repaint();
                    }
                }
                let mut dismissed_by_raw = false;
                if let Some(card) = card {
                    let mut dashboard = self.dashboard.lock().unwrap_or_else(|p| p.into_inner());
                    if dashboard.open && self.outside_dismiss_armed {
                        let root_left = self.platform.monitor.x as f32 / scale;
                        let root_top = (self.platform.monitor.y as f32
                            + self.platform.monitor.height as f32)
                            / scale
                            - viewport_height;
                        if raw_presses.iter().any(|(x, y)| {
                            let point = Pos2::new(
                                *x as f32 / scale - root_left,
                                *y as f32 / scale - root_top,
                            );
                            outside_all_cards(point, card, &islands, &closing_rects)
                        }) {
                            dashboard.open = false;
                            self.outside_dismiss_armed = false;
                            self.card_release_suppressed = true;
                            dismissed_by_raw = true;
                            ctx.request_repaint();
                        }
                    } else if dashboard.open
                        && raw_presses.is_empty()
                        && !ctx.input(|input| input.pointer.any_down())
                    {
                        self.outside_dismiss_armed = true;
                    }
                }
                let palette = Palette::for_appearance(&appearance, 0.0);
                let text = palette.text;
                let accent = palette.accent;
                let mut launch_htop = false;
                for (id, rect, radius) in &closing_rects {
                    let surface = Palette::for_appearance(&appearance, 1.0);
                    glass::shadow(ui.painter(), *rect, *radius);
                    glass::fill(ui.painter(), *rect, *radius, &surface);
                    if *id == "media"
                        && self.media_card_visual.paint_background(
                            ui.painter(),
                            *rect,
                            *radius,
                            now,
                        )
                    {
                        ui.painter()
                            .rect_filled(*rect, *radius, Color32::from_black_alpha(153));
                    }
                    if dashboard::content_rect(*rect).is_some() {
                        if *id == "clock" {
                            ui.add_enabled_ui(false, |ui| {
                                dashboard::show(ui, &self.dashboard, &appearance, *rect, false)
                            });
                        } else {
                            cards::show(
                                ui,
                                id,
                                *rect,
                                theme::POPUP_WIDTH,
                                surface,
                                cards::Data {
                                    status: &self.status_snapshot,
                                    battery: self.battery_snapshot.as_ref(),
                                    media: &self.media_snapshots,
                                    media_selected: &mut self.media_selected,
                                    media_text: None,
                                    art: &self.art_cache,
                                    system: &self.snapshot,
                                    telemetry_view: &mut self.telemetry_view,
                                    launch_htop: &mut launch_htop,
                                    status_commands: &self.status_commands,
                                    media_commands: &self.media_commands,
                                },
                                false,
                                false,
                            );
                        }
                    }
                    glass::rim(
                        ui.painter(),
                        *rect,
                        *radius,
                        appearance.border_width,
                        &surface,
                    );
                }
                for island in &islands {
                    let rect =
                        if island.id == active_card && (card_open || self.card_progress > 0.0) {
                            card.unwrap_or(island.rect)
                        } else if island.id == "system_stats" {
                            expanded_status_rect(island.rect, self.volume_osd_height.value(now))
                        } else {
                            island.rect
                        };
                    let radius = if island.id == "manual_toggle" || island.id == "settings" {
                        bar_height / 2.0
                    } else if island.id == active_card {
                        card_radius
                    } else {
                        appearance.corner_radius.min(bar_height / 2.0).min(24.0)
                    };
                    if island.id != "dock"
                        || (launcher_rect.is_none() && self.quick_reveal.value(now) <= 0.001)
                    {
                        glass::shadow(ui.painter(), rect, radius);
                    }
                }
                for island in &islands {
                    let bottom_strip = (island.id == active_card && card_open)
                        .then(|| card.map(dashboard::bottom_click_rect))
                        .flatten();
                    let click_rect = if island.id == active_card
                        && active_card != "clock"
                        && (card_open || self.card_progress > 0.0)
                    {
                        card.and_then(dashboard::content_rect)
                            .map_or(island.rect, |content| {
                                let strip_top = bottom_strip.map_or(
                                    card.unwrap().bottom() - dashboard::BOTTOM_CLICK_STRIP,
                                    |strip| strip.top(),
                                );
                                Rect::from_min_max(
                                    Pos2::new(island.rect.left(), content.bottom()),
                                    Pos2::new(island.rect.right(), strip_top),
                                )
                            })
                    } else {
                        card_pill_click_rect(island.rect, bottom_strip)
                    };
                    let response = ui.interact(
                        click_rect,
                        Id::new(("island", &island.id)),
                        if island.id == "dock" {
                            Sense::click_and_drag()
                        } else {
                            Sense::click()
                        },
                    );
                    let bottom_clicked = bottom_strip.is_some_and(|strip| {
                        ui.interact(strip, Id::new("card-bottom-strip"), Sense::click())
                            .clicked()
                    });
                    let response = if island.id == "settings" {
                        response.on_hover_text("Open Ubuntu Settings")
                    } else if island.id == "manual_toggle" {
                        response.on_hover_text(if self.manual_hidden {
                            "Pin taskbar"
                        } else {
                            "Hide taskbar"
                        })
                    } else if island.id == "dock" {
                        response
                    } else {
                        response
                    };
                    if island.id == "system_stats"
                        && (island.id != active_card || (!card_open && self.card_progress <= 0.0))
                        && response.hovered()
                        && self.status_snapshot.volume.available
                    {
                        let scroll = ui.input(|input| input.raw_scroll_delta.y);
                        if scroll.abs() >= 1.0 {
                            let current = self
                                .volume_osd
                                .map_or(self.status_snapshot.volume.percent.min(100), |osd| {
                                    osd.percent
                                });
                            let percent = if scroll > 0.0 {
                                current.saturating_add(5).min(100)
                            } else {
                                current.saturating_sub(5)
                            };
                            self.volume_osd = Some(VolumeOsd {
                                percent,
                                changed_at: now,
                                dragging: false,
                                last_sent_at: now,
                                last_sent_percent: percent,
                            });
                            if self.volume_osd_height.target() != STATUS_OSD_HEIGHT {
                                self.volume_osd_height.go(
                                    now,
                                    STATUS_OSD_HEIGHT,
                                    Some(motion::PANEL),
                                );
                            }
                            let _ = self.status_commands.try_send(status::Request::AdjustVolume(
                                if scroll > 0.0 { 5 } else { -5 },
                            ));
                            ctx.request_repaint();
                        }
                    }
                    let dock_hover = if island.id == "dock" {
                        let (action_index, action_width) = self.dock_action_geometry(now);
                        dock_hover_index(
                            response.hover_pos(),
                            island.rect,
                            self.config.current.modules.dock.icon_size,
                            self.dock_visible_count,
                            self.dock_pinned_count(),
                            action_index,
                            action_width,
                        )
                    } else {
                        None
                    };
                    let grid_hover = island.id == "dock"
                        && response
                            .hover_pos()
                            .is_some_and(|pos| dock_grid_rect(island.rect).contains(pos));
                    if island.id == "dock"
                        && response.is_pointer_button_down_on()
                        && ui.input(|input| input.pointer.primary_down())
                    {
                        if self.dock_press.is_none() {
                            let origin = ui.input(|input| input.pointer.press_origin());
                            let (action_index, action_width) = self.dock_action_geometry(now);
                            if let Some(index) = dock_hover_index(
                                origin,
                                island.rect,
                                self.config.current.modules.dock.icon_size,
                                self.dock_visible_count,
                                self.dock_pinned_count(),
                                action_index,
                                action_width,
                            ) {
                                if let Some(app) = self
                                    .dock_apps
                                    .get(self.dock_visible_app_index(index))
                                    .filter(|app| app.pinned)
                                {
                                    self.dock_press = Some(DockPress {
                                        app_id: app.id.clone(),
                                        started: now,
                                    });
                                }
                            }
                        }
                        if let Some(press) = &self.dock_press {
                            if response.drag_started()
                                || now.duration_since(press.started) >= Duration::from_millis(350)
                            {
                                self.dock_drag = Some(press.app_id.clone());
                                self.dock_preview = None;
                                self.close_dock_actions(now);
                            } else {
                                ctx.request_repaint_after(Duration::from_millis(350));
                            }
                        }
                    }
                    let expanded_card =
                        island.id == active_card && (card_open || self.card_progress > 0.0);
                    let paint_rect = if expanded_card {
                        card.unwrap_or(island.rect)
                    } else if island.id == "system_stats" {
                        expanded_status_rect(island.rect, self.volume_osd_height.value(now))
                    } else {
                        island.rect
                    };
                    let radius = if island.id == "settings" || island.id == "manual_toggle" {
                        appearance.bar_height / 2.0
                    } else if island.id == active_card {
                        card_radius
                    } else {
                        appearance
                            .corner_radius
                            .min(island.rect.height() / 2.0)
                            .min(24.0)
                    };
                    let surface = Palette::for_appearance(
                        &appearance,
                        if island.id == active_card {
                            self.card_progress
                        } else {
                            0.0
                        },
                    );
                    if island.id != "dock"
                        || (launcher_rect.is_none() && self.quick_reveal.value(now) <= 0.001)
                    {
                        glass::fill(ui.painter(), paint_rect, radius, &surface);
                    }
                    if island.id == "media" {
                        let visual = if expanded_card {
                            &self.media_card_visual
                        } else {
                            &self.media_pill_visual
                        };
                        if visual.paint_background(ui.painter(), paint_rect, radius, now) {
                            ui.painter().rect_filled(
                                paint_rect,
                                radius,
                                Color32::from_black_alpha(153),
                            );
                        }
                    }
                    let feedback_target = if expanded_card || island.id == "dock" {
                        0.0
                    } else if response.is_pointer_button_down_on() {
                        0.12
                    } else if response.hovered() {
                        0.05
                    } else {
                        0.0
                    };
                    let feedback = self
                        .feedback
                        .entry(island.id.clone())
                        .or_insert_with(|| Animated::new(0.0));
                    if feedback.target() != feedback_target {
                        feedback.go(now, feedback_target, Some(motion::FEEDBACK));
                    }
                    if !expanded_card {
                        ui.painter().rect_filled(
                            paint_rect,
                            radius,
                            with_alpha(surface.glow.to_opaque(), feedback.value(now)),
                        );
                    }
                    if !feedback.settled(now) {
                        ctx.request_repaint();
                    }
                    if (island.id != active_card || self.card_progress <= 0.0)
                        && (island.id != "dock"
                            || (launcher_rect.is_none() && self.quick_reveal.value(now) <= 0.001))
                    {
                        glass::rim(
                            ui.painter(),
                            paint_rect,
                            radius,
                            appearance.border_width,
                            &surface,
                        );
                    }
                    if !expanded_card {
                        if island.id == "dock"
                            && (launcher_rect.is_some() || self.quick_reveal.value(now) <= 0.001)
                        {
                            self.paint_dock(
                                ctx,
                                ui,
                                island.rect,
                                now,
                                dock_hover,
                                grid_hover,
                                accent,
                                text,
                                launcher_rect.is_none(),
                            );
                        } else if island.id == "system_stats" {
                            self.paint_status(ui, island.rect, text, accent);
                        } else if island.id == "telemetry" {
                            self.paint_telemetry(ui, island.rect, text, accent);
                        } else if island.id == "media" {
                            self.media_pill_visual.paint_pill_title(
                                ui.painter(),
                                island.rect,
                                text,
                                self.config.current.modules.media.max_title_len,
                                now,
                            );
                            let button = Rect::from_center_size(
                                Pos2::new(island.rect.right() - 23.0, island.rect.center().y),
                                Vec2::splat(30.0),
                            );
                            if let Some(track) =
                                self.cycled_media().filter(|track| track.can_play_pause)
                            {
                                if response.hover_pos().is_some_and(|pos| button.contains(pos)) {
                                    ui.painter()
                                        .rect_filled(button, 9.0, with_alpha(accent, 0.03));
                                }
                                let icon = if track.status == media::PlaybackStatus::Playing {
                                    Icon::Pause
                                } else {
                                    Icon::Play
                                };
                                paint_media_icon(ui.painter(), button, icon, text);
                            }
                        } else if island.id == "khoai_fish" {
                            ui.painter().circle_filled(
                                Pos2::new(island.rect.left() + 15.0, island.rect.center().y),
                                4.0,
                                if self.fish_running {
                                    accent
                                } else {
                                    text.gamma_multiply(0.35)
                                },
                            );
                            ui.painter().text(
                                Pos2::new(island.rect.left() + 27.0, island.rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                &island.text,
                                FontId::proportional(BODY_FONT_SIZE),
                                text,
                            );
                        } else if island.id == "settings" {
                            paint_gear(
                                ui.painter(),
                                island.rect,
                                if response.hovered() { accent } else { text },
                            );
                        } else if island.id == "manual_toggle" {
                            paint_manual_toggle(
                                ui.painter(),
                                island.rect,
                                self.manual_hidden,
                                if response.hovered() { accent } else { text },
                            );
                        } else if island.id == "clock" {
                            let galley = clock_galley(ui, &island.text, palette);
                            let bounds = galley.mesh_bounds;
                            let pos = island.rect.center()
                                - Vec2::new(bounds.center().x, bounds.center().y);
                            ui.ctx()
                                .layer_painter(ui.layer_id())
                                .with_clip_rect(island.rect.shrink2(Vec2::new(4.0, 3.0)))
                                .galley(pos, galley, text);
                        } else if island.id != "clock" {
                            ui.painter().text(
                                island.rect.center(),
                                egui::Align2::CENTER_CENTER,
                                &island.text,
                                FontId::proportional(if island.id == "clock" {
                                    CLOCK_FONT_SIZE
                                } else {
                                    BODY_FONT_SIZE
                                }),
                                text,
                            );
                        }
                    }
                    if island.id == "settings" && response.clicked() {
                        if let Err(error) = Command::new("gnome-control-center").spawn() {
                            eprintln!("khoai-bar: could not open Ubuntu Settings: {error}");
                        }
                    } else if island.id == "manual_toggle" && response.clicked() {
                        self.manual_hidden = !self.manual_hidden;
                        self.manual_hide_pending = self.manual_hidden;
                        if self.manual_hidden {
                            self.dashboard
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .open = false;
                        }
                        self.left_keep_open_at = None;
                        if let Err(error) = self.platform.update_strut(
                            &self.config.current,
                            scale,
                            self.manual_hidden,
                        ) {
                            eprintln!("khoai-bar: strut update failed: {error}");
                        }
                        ctx.request_repaint();
                    } else if matches!(
                        island.id.as_str(),
                        "clock" | "system_stats" | "media" | "telemetry"
                    ) && !dismissed_by_raw
                        && !self.card_release_suppressed
                        && (response.clicked() || bottom_clicked)
                    {
                        let mut dashboard =
                            self.dashboard.lock().unwrap_or_else(|p| p.into_inner());
                        if island.id != active_card {
                            if island.id == "media" {
                                self.media_selected = if self.media_snapshots.len() == 1 {
                                    Some(self.media_snapshots[0].player.clone())
                                } else {
                                    None
                                };
                            }
                            if self.card_progress > 0.0 {
                                if let Some(morph) = self.card_morph.take() {
                                    self.closing_cards
                                        .retain(|closing| closing.id != active_card);
                                    self.closing_cards.push(ClosingCard {
                                        id: active_card,
                                        morph,
                                    });
                                }
                            }
                            let next_card = match island.id.as_str() {
                                "media" => "media",
                                "telemetry" => "telemetry",
                                "system_stats" => "system_stats",
                                _ => "clock",
                            };
                            if let Some(index) = self
                                .closing_cards
                                .iter()
                                .position(|closing| closing.id == next_card)
                            {
                                self.card_morph = Some(self.closing_cards.remove(index).morph);
                                self.opening_start_rect = None;
                            } else {
                                self.card_morph = None;
                                self.opening_start_rect = Some(island.rect);
                            }
                            self.active_card = next_card;
                            if next_card == "telemetry" {
                                self.telemetry_view = cards::TelemetryView::Overview;
                            }
                            if next_card == "clock" {
                                dashboard.reset_view_month();
                            }
                            dashboard.open = true;
                        } else {
                            if !dashboard.open && island.id == "media" {
                                self.media_selected = if self.media_snapshots.len() == 1 {
                                    Some(self.media_snapshots[0].player.clone())
                                } else {
                                    None
                                };
                            }
                            if !dashboard.open && island.id == "telemetry" {
                                self.telemetry_view = cards::TelemetryView::Overview;
                            }
                            if !dashboard.open && island.id == "clock" {
                                dashboard.reset_view_month();
                            }
                            dashboard.open = !dashboard.open;
                        }
                        self.outside_dismiss_armed = false;
                        ctx.request_repaint();
                    } else if island.id == "khoai_fish" && response.clicked() {
                        let _ = self.fish_request.send(fish::Request::Toggle(
                            self.config.current.modules.khoai_fish.command.clone(),
                        ));
                    } else if island.id == "dock" && response.secondary_clicked() {
                        let clicked = response.interact_pointer_pos();
                        let (action_index, action_width) = self.dock_action_geometry(now);
                        if let Some(index) = dock_hover_index(
                            clicked,
                            island.rect,
                            self.config.current.modules.dock.icon_size,
                            self.dock_visible_count,
                            self.dock_pinned_count(),
                            action_index,
                            action_width,
                        ) {
                            self.toggle_dock_actions(self.dock_visible_app_index(index), now);
                        } else {
                            self.close_dock_actions(now);
                        }
                        ctx.request_repaint();
                    } else if island.id == "dock"
                        && response.clicked()
                        && self.dock_drag.is_none()
                        && self.launcher_state.dragging.is_none()
                    {
                        let clicked = response.interact_pointer_pos();
                        if let Some((index, action)) = clicked.and_then(|pos| {
                            let index = self.dock_action_geometry(now).0?;
                            self.dock_action_at(island.rect, pos, now)
                                .map(|action| (self.dock_visible_app_index(index), action))
                        }) {
                            self.run_dock_action(index, action);
                            self.close_dock_actions(now);
                            ctx.request_repaint();
                        } else if clicked
                            .is_some_and(|pos| dock_grid_rect(island.rect).contains(pos))
                        {
                            self.toggle_launcher(now);
                            ctx.request_repaint();
                        } else if let Some(index) = dock_hover_index(
                            clicked,
                            island.rect,
                            self.config.current.modules.dock.icon_size,
                            self.dock_visible_count,
                            self.dock_pinned_count(),
                            self.dock_action_geometry(now).0,
                            self.dock_action_geometry(now).1,
                        ) {
                            if self.launcher_open {
                                self.platform.forget_launcher_focus();
                                self.launcher_open = false;
                            }
                            let index = self.dock_visible_app_index(index);
                            self.activate_app(index);
                            self.dock_preview_suppressed =
                                self.dock_apps.get(index).map(|app| app.id.clone());
                            self.dock_preview = None;
                            self.close_dock_actions(now);
                        } else {
                            self.close_dock_actions(now);
                        }
                    }
                }
                if self.card_progress > 0.0 {
                    if let Some(card) = card {
                        if dashboard::content_rect(card).is_some() {
                            if active_card == "clock" {
                                if dashboard::show(
                                    ui,
                                    &self.dashboard,
                                    &appearance,
                                    card,
                                    content_height > card_height + 0.5,
                                ) {
                                    let _ = self
                                        .world_clock_commands
                                        .try_send(world_clocks::Request::Open);
                                }
                            } else {
                                let settled =
                                    self.card_morph.as_ref().is_some_and(|m| m.settled(now));
                                cards::show(
                                    ui,
                                    active_card,
                                    card,
                                    card_width,
                                    Palette::for_appearance(&appearance, 1.0),
                                    cards::Data {
                                        status: &self.status_snapshot,
                                        battery: self.battery_snapshot.as_ref(),
                                        media: &self.media_snapshots,
                                        media_selected: &mut self.media_selected,
                                        media_text: self.media_card_visual.text_frame(now),
                                        art: &self.art_cache,
                                        system: &self.snapshot,
                                        telemetry_view: &mut self.telemetry_view,
                                        launch_htop: &mut launch_htop,
                                        status_commands: &self.status_commands,
                                        media_commands: &self.media_commands,
                                    },
                                    card_open
                                        && !dismissed_by_raw
                                        && (active_card == "system_stats" || settled),
                                    settled,
                                );
                            }
                        }
                        glass::rim(
                            ui.painter(),
                            card,
                            card_radius,
                            appearance.border_width,
                            &Palette::for_appearance(&appearance, self.card_progress),
                        );
                    }
                }
                if launch_htop {
                    spawn_htop();
                }
                if let Some((launcher, radius)) = launcher_rect {
                    if self.launcher_open {
                        let pins: Vec<String> = self
                            .dock_apps
                            .iter()
                            .filter(|app| app.pinned)
                            .map(|app| app.id.clone())
                            .collect();
                        let action = cards::show_launcher(
                            ui,
                            launcher,
                            islands
                                .iter()
                                .find(|island| island.id == "dock")
                                .unwrap()
                                .rect,
                            Palette::for_appearance(&appearance, 1.0),
                            &self.launcher_apps,
                            &self.launcher_folders,
                            &mut self.launcher_textures,
                            &mut self.launcher_state,
                            &pins,
                            &self.config.current.modules.launcher,
                        );
                        match action {
                            Some(cards::LauncherAction::Launch(id)) => {
                                if let Some(item) =
                                    self.launcher_apps.iter().find(|item| item.app.id == id)
                                {
                                    if let Err(error) = apps::launch(&item.app) {
                                        eprintln!("khoai-bar: could not launch app: {error}");
                                    }
                                }
                                self.platform.forget_launcher_focus();
                                self.launcher_open = false;
                                ctx.request_repaint();
                            }
                            Some(cards::LauncherAction::TogglePin(id)) => {
                                self.toggle_launcher_pin(&id);
                                ctx.request_repaint();
                            }
                            Some(cards::LauncherAction::PlaceGrid {
                                id,
                                folder,
                                order,
                                pages,
                            }) => {
                                self.place_launcher_item(id, folder, order, pages);
                                ctx.request_repaint();
                            }
                            Some(cards::LauncherAction::RenameFolder { id, name }) => {
                                self.rename_launcher_folder(id, name);
                                ctx.request_repaint();
                            }
                            None => {}
                        }
                        if self.launcher_open {
                            let dock = islands
                                .iter()
                                .find(|island| island.id == "dock")
                                .unwrap()
                                .rect;
                            self.paint_launcher_dock_grid(ctx, ui, dock, screen_width, now);
                        }
                    }
                    glass::rim(
                        ui.painter(),
                        launcher,
                        radius
                            .max(0.0)
                            .min(launcher.width().min(launcher.height()) / 2.0),
                        appearance.border_width,
                        &Palette::for_appearance(&appearance, 1.0),
                    );
                }
                let drag_id = self
                    .launcher_state
                    .dragging
                    .clone()
                    .or_else(|| self.dock_drag.clone());
                if let Some(dock) = islands
                    .iter()
                    .find(|island| island.id == "dock")
                    .map(|island| island.rect)
                {
                    let pointer = ui.input(|input| {
                        input
                            .pointer
                            .hover_pos()
                            .or_else(|| input.pointer.interact_pos())
                    });
                    if let (Some(id), Some(pointer)) = (drag_id.as_deref(), pointer) {
                        let size = self.config.current.modules.dock.icon_size;
                        let pinned = self.dock_pinned_count();
                        if dock.contains(pointer) {
                            let slot = dock_drop_slot(dock, pointer.x, size, pinned);
                            let x = if slot < pinned {
                                dock_icon_left(
                                    dock,
                                    slot,
                                    size,
                                    pinned,
                                    self.dock_separator_width(),
                                ) - DOCK_ICON_GAP / 2.0
                            } else if pinned > 0 {
                                dock_icon_left(
                                    dock,
                                    pinned - 1,
                                    size,
                                    pinned,
                                    self.dock_separator_width(),
                                ) + size
                                    + DOCK_ICON_GAP / 2.0
                            } else {
                                dock.left() + DOCK_INSET + GRID_WIDTH + DOCK_ICON_GAP / 2.0
                            };
                            ui.painter().rect_filled(
                                Rect::from_center_size(
                                    Pos2::new(x, dock.center().y),
                                    Vec2::new(2.0, size * 0.7),
                                ),
                                1.0,
                                accent.linear_multiply(0.8),
                            );
                        }
                        let ghost = Rect::from_center_size(
                            pointer + Vec2::new(9.0, -9.0),
                            Vec2::splat(size),
                        );
                        let ghost_painter = ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::new("launcher-drag-ghost"),
                        ));
                        ghost_painter.rect_filled(
                            ghost.expand(3.0),
                            10.0,
                            Color32::from_rgba_unmultiplied(35, 39, 53, 210),
                        );
                        if let Some(item) = self.launcher_apps.iter().find(|item| item.app.id == id)
                        {
                            cards::paint_launcher_icon_on(
                                ctx,
                                &ghost_painter,
                                item,
                                &mut self.launcher_textures,
                                ghost,
                                text,
                                0.88,
                            );
                        } else if let Some(app) = self.dock_apps.iter().find(|app| app.id == id) {
                            let texture = app.icon.as_ref().and_then(|path| {
                                self.icon_cache
                                    .entry(path.clone())
                                    .or_insert_with(|| load_icon(ctx, path))
                                    .as_ref()
                            });
                            if let Some(texture) = texture {
                                ghost_painter.image(
                                    texture.id(),
                                    ghost,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE.linear_multiply(0.88),
                                );
                            } else {
                                ghost_painter.text(
                                    ghost.center(),
                                    egui::Align2::CENTER_CENTER,
                                    app.name
                                        .chars()
                                        .next()
                                        .unwrap_or('?')
                                        .to_uppercase()
                                        .to_string(),
                                    FontId::proportional(size * 0.6),
                                    text,
                                );
                            }
                        }
                        ctx.request_repaint_after(Duration::from_millis(16));
                    }
                    if ui.input(|input| input.pointer.any_released()) {
                        if let (Some(id), Some(pointer)) = (drag_id, pointer) {
                            if dock.contains(pointer) {
                                let slot = dock_drop_slot(
                                    dock,
                                    pointer.x,
                                    self.config.current.modules.dock.icon_size,
                                    self.dock_pinned_count(),
                                );
                                self.place_dock_pin(&id, slot);
                            }
                        }
                        self.launcher_state.end_drag();
                        self.dock_drag = None;
                        self.dock_press = None;
                    }
                }
                if let Some(osd) = self.volume_osd {
                    if let Some(status) = islands.iter().find(|island| island.id == "system_stats")
                    {
                        if !(active_card == "system_stats"
                            && (card_open || self.card_progress > 0.0))
                        {
                            self.paint_volume_slider(
                                ui,
                                expanded_status_rect(
                                    status.rect,
                                    self.volume_osd_height.value(now),
                                ),
                                status.rect.top(),
                                osd,
                                now,
                                palette,
                            );
                        }
                    }
                }
                let mut card_rects: Vec<Rect> =
                    closing_rects.iter().map(|(_, rect, _)| *rect).collect();
                card_rects.extend(card.filter(|_| self.card_progress > 0.0));
                card_rects.extend(launcher_rect.map(|(rect, _)| rect));
                let (quick_rect, quick_tooltip) =
                    if let Some(dock) = islands.iter().find(|island| island.id == "dock") {
                        self.paint_quick_drawer(
                            ctx,
                            ui,
                            dock.rect,
                            now,
                            screen_width,
                            self.launcher_open || self.launcher_morph.is_some(),
                        )
                    } else {
                        (None, None)
                    };
                card_rects.extend(quick_rect);
                card_rects.extend(quick_tooltip);
                let status_osd_rect = islands
                    .iter()
                    .find(|island| island.id == "system_stats")
                    .filter(|_| self.volume_osd_height.value(now) > 0.0)
                    .map(|island| {
                        expanded_status_rect(island.rect, self.volume_osd_height.value(now))
                    });
                let preview_rect = if self.launcher_open || self.launcher_morph.is_some() {
                    None
                } else {
                    islands
                        .iter()
                        .find(|island| island.id == "dock")
                        .and_then(|dock| {
                            self.paint_dock_preview(
                                ui,
                                dock.rect,
                                now,
                                screen_width,
                                &raw_presses,
                                scale,
                                viewport_height,
                            )
                        })
                };
                let tooltip = if self.quick_open
                    || self.dock_preview.is_some()
                    || self.launcher_open
                    || self.launcher_morph.is_some()
                {
                    None
                } else {
                    islands
                        .iter()
                        .find(|island| island.id == "dock")
                        .and_then(|dock| {
                            let pointer = ctx.input(|input| input.pointer.hover_pos())?;
                            let size = self.config.current.modules.dock.icon_size;
                            let pinned = self.dock_pinned_count();
                            let separator = self.dock_separator_width();
                            let (action_index, action_width) = self.dock_action_geometry(now);
                            if let Some(index) = dock_hover_index(
                                Some(pointer),
                                dock.rect,
                                size,
                                self.dock_visible_count,
                                pinned,
                                action_index,
                                action_width,
                            ) {
                                let left = dock_shifted_icon_left(
                                    dock.rect,
                                    index,
                                    size,
                                    pinned,
                                    separator,
                                    action_index,
                                    action_width,
                                );
                                let icon_rect = Rect::from_center_size(
                                    Pos2::new(left + size / 2.0, dock.rect.center().y),
                                    Vec2::splat(size - 2.0),
                                );
                                Some(dock_tooltip(
                                    ui,
                                    icon_rect,
                                    dock.rect,
                                    &self.dock_apps[self.dock_visible_app_index(index)].name,
                                    screen_width,
                                ))
                            } else if let (Some(index), Some(strip)) =
                                (action_index, self.dock_actions.as_ref())
                            {
                                if !strip.open {
                                    return None;
                                }
                                let app = &self.dock_apps[self.dock_visible_app_index(index)];
                                let icon_right = dock_shifted_icon_left(
                                    dock.rect,
                                    index,
                                    size,
                                    pinned,
                                    separator,
                                    action_index,
                                    action_width,
                                ) + size;
                                dock_actions_for(app).into_iter().enumerate().find_map(
                                    |(slot, action)| {
                                        let button = dock_action_rect(dock.rect, icon_right, slot);
                                        (pointer.x < icon_right + action_width
                                            && button.contains(pointer))
                                        .then(|| {
                                            dock_tooltip(
                                                ui,
                                                button,
                                                dock.rect,
                                                action.label(app.pinned),
                                                screen_width,
                                            )
                                        })
                                    },
                                )
                            } else if dock_grid_rect(dock.rect).contains(pointer) {
                                Some(dock_tooltip(
                                    ui,
                                    dock_grid_rect(dock.rect),
                                    dock.rect,
                                    "Applications",
                                    screen_width,
                                ))
                            } else {
                                None
                            }
                        })
                };
                self.update_input_shape(
                    ctx,
                    &islands,
                    &card_rects,
                    preview_rect.or(tooltip),
                    status_osd_rect,
                    eased * height,
                    viewport_height,
                );
                if ctx.input(|input| input.pointer.any_released()) {
                    self.card_release_suppressed = false;
                }
            });
        if let Err(error) = self.platform.set_launcher_focus(self.launcher_open) {
            eprintln!("khoai-bar: launcher focus update failed: {error}");
        }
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
        let expanded = self
            .dashboard
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .open;
        self.process_view_active.store(
            expanded
                && self.active_card == "telemetry"
                && self.telemetry_view != cards::TelemetryView::Overview,
            Ordering::Relaxed,
        );
        let status_card_open =
            (expanded || self.card_progress > 0.0) && self.active_card == "system_stats";
        if status_card_open != self.status_card_open {
            if self
                .status_commands
                .try_send(status::Request::SetOpen(status_card_open))
                .is_ok()
            {
                self.status_card_open = status_card_open;
            }
        }
        if self.media_pill_visual.active(now) || self.media_card_visual.active(now) {
            ctx.request_repaint();
        }
        let animation_active = self.hidden != target
            || self.launcher_state.animating(now)
            || self.launcher_state.dragging.is_some()
            || self.dock_drag.is_some()
            || self
                .launcher_morph
                .as_ref()
                .is_some_and(|morph| !morph.settled(now))
            || !self.dock_action_width.settled(now)
            || !self.quick_reveal.settled(now)
            || !self.closing_cards.is_empty()
            || !self.volume_osd_height.settled(now)
            || self
                .card_morph
                .as_ref()
                .is_some_and(|morph| !morph.settled(now));
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos();
        let mut next_repaint = Duration::from_secs(1) - Duration::from_nanos(u64::from(nanos));
        if should_hide {
            if let Some(left_at) = self.left_keep_open_at {
                let hide_delay = Duration::from_millis(self.config.current.behavior.hide_delay_ms)
                    .saturating_sub(now.saturating_duration_since(left_at));
                next_repaint = next_repaint.min(hide_delay);
            }
        }
        if let Some(osd) = self.volume_osd {
            let age = now.saturating_duration_since(osd.changed_at);
            if age < STATUS_OSD_HOLD {
                next_repaint = next_repaint.min(STATUS_OSD_HOLD - age);
            }
        }
        ctx.request_repaint_after(if animation_active {
            Duration::from_millis(16)
        } else {
            next_repaint
        });
    }
}

fn clock_galley(ui: &egui::Ui, text: &str, palette: Palette) -> Arc<egui::Galley> {
    let (date, time) = text.split_once("  ").unwrap_or(("", text));
    let mut job = egui::text::LayoutJob::default();
    job.append(
        date,
        0.0,
        egui::TextFormat::simple(FontId::proportional(theme::BODY), palette.dim),
    );
    job.append(
        time,
        7.0,
        egui::TextFormat::simple(FontId::proportional(CLOCK_FONT_SIZE), palette.text),
    );
    ui.painter().layout_job(job)
}

fn dock_grid_rect(rect: Rect) -> Rect {
    Rect::from_min_size(
        Pos2::new(rect.left() + DOCK_INSET, rect.center().y - GRID_WIDTH / 2.0),
        Vec2::splat(GRID_WIDTH),
    )
}

fn centered_dock_left(screen_left: f32, screen_width: f32, dock_width: f32) -> f32 {
    screen_left + screen_width / 2.0 - dock_width / 2.0
}

fn expanded_card_target(anchor: Rect, expanded: Rect, card_height: f32) -> Rect {
    Rect::from_min_max(
        Pos2::new(expanded.left(), anchor.bottom() - card_height),
        Pos2::new(expanded.right(), anchor.bottom()),
    )
}

fn card_pill_click_rect(pill: Rect, bottom_strip: Option<Rect>) -> Rect {
    bottom_strip.map_or(pill, |strip| {
        Rect::from_min_max(
            pill.min,
            Pos2::new(pill.right(), pill.bottom().min(strip.top())),
        )
    })
}

fn bounded_card_height(
    content_height: f32,
    bar_height: f32,
    monitor_height: f32,
    bottom_margin: f32,
) -> f32 {
    content_height
        .max(bar_height)
        .min((monitor_height - 2.0 * bottom_margin - 8.0).max(bar_height))
}

fn morph_islands(
    islands: &mut [Island],
    expanded_id: &str,
    card_width: f32,
    extra_height: f32,
    progress: f32,
    screen_width: f32,
    edge: f32,
    gap: f32,
) -> Option<Rect> {
    let anchor_index = islands.iter().position(|island| island.id == expanded_id)?;
    let anchor = islands[anchor_index].rect;
    let mut order: Vec<usize> = (0..islands.len()).collect();
    order.sort_by(|a, b| {
        islands[*a]
            .rect
            .center()
            .x
            .total_cmp(&islands[*b].rect.center().x)
    });
    let anchor_order = order.iter().position(|index| *index == anchor_index)?;
    let card_width = card_width.min((screen_width - 2.0 * edge).max(1.0));
    let expands_left = anchor.center().x >= screen_width / 2.0;
    let (target_left, target_width) = if expands_left {
        let left =
            (anchor.right() - card_width).clamp(edge, (screen_width - edge - card_width).max(edge));
        (left, card_width)
    } else {
        let left = anchor
            .left()
            .clamp(edge, (screen_width - edge - card_width).max(edge));
        (left, card_width)
    };
    if expands_left {
        let mut boundary = target_left - gap;
        for index in order[..anchor_order].iter().rev() {
            let original = islands[*index].rect;
            let left = original.left().min(boundary - original.width());
            islands[*index].rect =
                original.translate(Vec2::new((left - original.left()) * progress, 0.0));
            boundary = left - gap;
        }
    } else {
        let mut boundary = target_left + target_width + gap;
        for index in &order[anchor_order + 1..] {
            let original = islands[*index].rect;
            let left = original.left().max(boundary);
            islands[*index].rect =
                original.translate(Vec2::new((left - original.left()) * progress, 0.0));
            boundary = left + original.width() + gap;
        }
    }
    let left = anchor.left() + (target_left - anchor.left()) * progress;
    let width = anchor.width() + (target_width - anchor.width()) * progress;
    let height = anchor.height() + extra_height;
    Some(Rect::from_min_size(
        Pos2::new(left, anchor.bottom() - height),
        Vec2::new(width, height),
    ))
}

fn move_card_neighbors(islands: &mut [Island], id: &str, card: Rect, screen_width: f32, gap: f32) {
    let Some(anchor) = islands
        .iter()
        .find(|island| island.id == id)
        .map(|island| island.rect)
    else {
        return;
    };
    let mut order: Vec<_> = (0..islands.len()).collect();
    order.sort_by(|a, b| {
        islands[*a]
            .rect
            .center()
            .x
            .total_cmp(&islands[*b].rect.center().x)
    });
    if anchor.center().x >= screen_width / 2.0 {
        let mut boundary = card.left() - gap;
        for index in order
            .into_iter()
            .rev()
            .filter(|i| islands[*i].rect.center().x < anchor.center().x)
            .collect::<Vec<_>>()
        {
            let original = islands[index].rect;
            let left = original.left().min(boundary - original.width());
            islands[index].rect = original.translate(Vec2::new(left - original.left(), 0.0));
            boundary = left - gap;
        }
    } else {
        let mut boundary = card.right() + gap;
        for index in order
            .into_iter()
            .filter(|i| islands[*i].rect.center().x > anchor.center().x)
            .collect::<Vec<_>>()
        {
            let original = islands[index].rect;
            let left = original.left().max(boundary);
            islands[index].rect = original.translate(Vec2::new(left - original.left(), 0.0));
            boundary = left + original.width() + gap;
        }
    }
}

fn outside_all_cards(
    point: Pos2,
    card: Rect,
    islands: &[Island],
    closing: &[(&str, Rect, f32)],
) -> bool {
    !card.contains(point)
        && islands.iter().all(|island| !island.rect.contains(point))
        && closing.iter().all(|(_, rect, _)| !rect.contains(point))
}

fn dock_width_for(icon_size: f32, count: usize, separator: f32) -> f32 {
    let icons_width = if count == 0 {
        0.0
    } else {
        DOCK_ICON_GAP + icon_size * count as f32 + DOCK_ICON_GAP * (count - 1) as f32 + separator
    };
    DOCK_INSET * 2.0 + GRID_WIDTH + icons_width + DOCK_ICON_GAP + QUICK_TRIGGER_WIDTH
}

fn dock_row_counts(
    icon_size: f32,
    max_width: f32,
    action_width: f32,
    pinned_total: usize,
    running_total: usize,
) -> (usize, usize) {
    let mut pinned = 0;
    let mut running = usize::from(running_total > 0);
    let fits = |pins: usize, apps: usize| {
        let separator = if apps > 0 { DOCK_ICON_GAP + 1.0 } else { 0.0 };
        dock_width_for(icon_size, pins + apps, separator) + action_width <= max_width
    };
    while pinned < pinned_total.min(6) && fits(pinned + 1, running) {
        pinned += 1;
    }
    while running < running_total.min(3) && fits(pinned, running + 1) {
        running += 1;
    }
    (pinned, running)
}

fn quick_trigger_rect(rect: Rect) -> Rect {
    Rect::from_center_size(
        Pos2::new(
            rect.right() - DOCK_INSET - QUICK_TRIGGER_WIDTH / 2.0,
            rect.center().y,
        ),
        Vec2::new(QUICK_TRIGGER_WIDTH, QUICK_TRIGGER_WIDTH),
    )
}

fn dock_actions_for(app: &apps::App) -> Vec<DockAction> {
    let mut actions = vec![DockAction::Pin];
    if app.id.ends_with(".desktop") {
        actions.push(DockAction::NewWindow);
    }
    if !app.windows.is_empty() {
        actions.push(DockAction::Close);
    }
    actions
}

fn dock_action_extent(count: usize) -> f32 {
    2.0 * DOCK_ACTION_INSET
        + count as f32 * DOCK_ACTION_SIZE
        + count.saturating_sub(1) as f32 * DOCK_ACTION_GAP
}

fn dock_action_rect(pill: Rect, icon_right: f32, slot: usize) -> Rect {
    Rect::from_center_size(
        Pos2::new(
            icon_right
                + DOCK_ACTION_INSET
                + DOCK_ACTION_SIZE * (slot as f32 + 0.5)
                + DOCK_ACTION_GAP * slot as f32,
            pill.center().y,
        ),
        Vec2::splat(DOCK_ACTION_SIZE),
    )
}

fn dock_icon_left(rect: Rect, index: usize, icon_size: f32, pinned: usize, separator: f32) -> f32 {
    rect.left()
        + DOCK_INSET
        + GRID_WIDTH
        + DOCK_ICON_GAP
        + (icon_size + DOCK_ICON_GAP) * index as f32
        + if index >= pinned { separator } else { 0.0 }
}

fn dock_drop_slot(rect: Rect, x: f32, icon_size: f32, pinned: usize) -> usize {
    (0..pinned)
        .find(|&index| x < dock_icon_left(rect, index, icon_size, pinned, 0.0) + icon_size / 2.0)
        .unwrap_or(pinned)
}

fn dock_shifted_icon_left(
    rect: Rect,
    index: usize,
    icon_size: f32,
    pinned: usize,
    separator: f32,
    action_index: Option<usize>,
    action_width: f32,
) -> f32 {
    dock_icon_left(rect, index, icon_size, pinned, separator)
        + if action_index.is_some_and(|open| index > open) {
            action_width
        } else {
            0.0
        }
}

fn dock_separator_x(rect: Rect, pinned: usize, icon_size: f32, separator: f32) -> f32 {
    let last_pinned_right =
        dock_icon_left(rect, pinned - 1, icon_size, pinned, separator) + icon_size;
    let first_unpinned_left = dock_icon_left(rect, pinned, icon_size, pinned, separator);
    (last_pinned_right + first_unpinned_left) / 2.0
}

fn dock_hover_index(
    pos: Option<Pos2>,
    rect: Rect,
    icon_size: f32,
    count: usize,
    pinned: usize,
    action_index: Option<usize>,
    action_width: f32,
) -> Option<usize> {
    let pos = pos?;
    if !rect.contains(pos) {
        return None;
    }
    let separator = if pinned < count {
        DOCK_ICON_GAP + 1.0
    } else {
        0.0
    };
    (0..count).find(|&index| {
        let left = dock_shifted_icon_left(
            rect,
            index,
            icon_size,
            pinned,
            separator,
            action_index,
            action_width,
        );
        pos.x >= left && pos.x < left + icon_size
    })
}

fn dock_tooltip(ui: &egui::Ui, anchor: Rect, pill: Rect, label: &str, screen_width: f32) -> Rect {
    let font = FontId::proportional(13.0);
    let painter = ui.painter();
    let mut chars: Vec<char> = label.chars().collect();
    let max_width = (screen_width - 8.0).max(32.0);
    let galley = loop {
        let text = if chars.len() == label.chars().count() {
            chars.iter().collect::<String>()
        } else {
            format!("{}…", chars.iter().collect::<String>())
        };
        let galley = painter.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
        if galley.size().x + 16.0 <= max_width || chars.is_empty() {
            break galley;
        }
        chars.pop();
    };
    let size = galley.size() + Vec2::new(16.0, 10.0);
    let left =
        (anchor.center().x - size.x / 2.0).clamp(4.0, (screen_width - size.x - 4.0).max(4.0));
    let rect = Rect::from_min_size(Pos2::new(left, pill.top() - size.y - 6.0), size);
    painter.rect_filled(rect, 8.0, Color32::from_rgba_unmultiplied(25, 27, 39, 245));
    painter.rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 35)),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + Vec2::new(8.0, 5.0), galley, Color32::WHITE);
    rect
}

fn dock_preview_rect(icon: Rect, pill: Rect, windows: usize, screen_width: f32) -> Rect {
    let width = 264.0_f32.min((screen_width - 8.0).max(1.0));
    let height = (12.0 + windows as f32 * 32.0).min(pill.top().max(32.0));
    let left = (icon.center().x - width / 2.0).clamp(4.0, (screen_width - width - 4.0).max(4.0));
    Rect::from_min_size(
        Pos2::new(left, pill.top() - height),
        Vec2::new(width, height),
    )
}

fn truncated_dock_title(ui: &egui::Ui, label: &str, max_width: f32) -> Arc<egui::Galley> {
    let font = FontId::proportional(12.5);
    let mut chars: Vec<char> = label.chars().collect();
    loop {
        let text = if chars.len() == label.chars().count() {
            chars.iter().collect::<String>()
        } else {
            format!("{}…", chars.iter().collect::<String>())
        };
        let galley = ui
            .painter()
            .layout_no_wrap(text, font.clone(), Color32::WHITE);
        if galley.size().x <= max_width || chars.is_empty() {
            return galley;
        }
        chars.pop();
    }
}

fn spawn_htop() {
    std::thread::spawn(|| {
        for (terminal, args) in [
            ("gnome-terminal", &["--", "htop"][..]),
            ("x-terminal-emulator", &["-e", "htop"][..]),
        ] {
            let mut command = Command::new(terminal);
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
            if let Ok(mut child) = command.spawn() {
                let _ = child.wait();
                return;
            }
        }
        eprintln!("khoai-bar: could not launch htop terminal");
    });
}

fn load_icon(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let bytes = if path.extension().is_some_and(|ext| ext == "svg") {
        Command::new("rsvg-convert")
            .args(["-w", "128", "-h", "128"])
            .arg(path)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .or_else(|| {
                Command::new("convert")
                    .arg(path)
                    .args(["-resize", "128x128", "png:-"])
                    .output()
                    .ok()
                    .filter(|output| output.status.success())
            })?
            .stdout
    } else {
        std::fs::read(path).ok()?
    };
    let mut rgba = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let longest = rgba.width().max(rgba.height());
    if longest > 128 {
        let fit = 128.0 / longest as f32;
        rgba = image::imageops::resize(
            &rgba,
            (rgba.width() as f32 * fit).round().max(1.0) as u32,
            (rgba.height() as f32 * fit).round().max(1.0) as u32,
            image::imageops::FilterType::Lanczos3,
        );
    }
    round_icon_alpha(&mut rgba);
    let size = [rgba.width() as usize, rgba.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    Some(ctx.load_texture(
        path.display().to_string(),
        image,
        egui::TextureOptions::LINEAR,
    ))
}

fn round_icon_alpha(rgba: &mut image::RgbaImage) {
    let width = rgba.width() as f32;
    let height = rgba.height() as f32;
    let radius = width.min(height) * 0.18;
    for (x, y, pixel) in rgba.enumerate_pixels_mut() {
        let dx = ((x as f32 + 0.5 - width / 2.0).abs() - (width / 2.0 - radius)).max(0.0);
        let dy = ((y as f32 + 0.5 - height / 2.0).abs() - (height / 2.0 - radius)).max(0.0);
        let coverage = (0.5 - ((dx * dx + dy * dy).sqrt() - radius)).clamp(0.0, 1.0);
        pixel.0[3] = (pixel.0[3] as f32 * coverage).round() as u8;
    }
}

fn media_is_visible(
    track: &media::Snapshot,
    art: &HashMap<String, Option<egui::TextureHandle>>,
) -> bool {
    !track.title.trim().is_empty()
        && track
            .art_url
            .as_ref()
            .is_some_and(|url| !url.is_empty() && art.get(url).is_some_and(Option::is_some))
}

fn media_visual(
    track: &media::Snapshot,
    art: &HashMap<String, Option<egui::TextureHandle>>,
) -> Option<MediaVisual> {
    let url = track.art_url.as_ref()?;
    let texture = art.get(url)?.as_ref()?.clone();
    Some(MediaVisual {
        key: format!(
            "{}\0{}\0{}\0{}",
            track.player, track.title, track.artist, url
        ),
        player: track.player.clone(),
        title: track.title.clone(),
        artist: track.artist.clone(),
        texture,
    })
}

fn truncate_title(title: &str, max_len: usize) -> String {
    let mut chars = title.chars();
    let mut short: String = chars.by_ref().take(max_len).collect();
    if chars.next().is_none() {
        return short;
    }
    short.pop();
    short.push('…');
    short
}

fn paint_app_grid(painter: &egui::Painter, rect: Rect, color: Color32) {
    let start = rect.center() - Vec2::splat(9.0);
    for row in 0..2 {
        for column in 0..2 {
            painter.rect_filled(
                Rect::from_min_size(
                    start + Vec2::new(column as f32 * 11.0, row as f32 * 11.0),
                    Vec2::splat(7.0),
                ),
                1.8,
                color,
            );
        }
    }
}

fn paint_cpu(painter: &egui::Painter, center: Pos2, color: Color32) {
    painter.rect_stroke(
        Rect::from_center_size(center, Vec2::splat(11.0)),
        2.0,
        Stroke::new(1.3_f32, color),
        StrokeKind::Inside,
    );
    for offset in [-3.0, 3.0] {
        painter.line_segment(
            [
                center + Vec2::new(offset, -8.0),
                center + Vec2::new(offset, -5.5),
            ],
            Stroke::new(1.2_f32, color),
        );
        painter.line_segment(
            [
                center + Vec2::new(offset, 5.5),
                center + Vec2::new(offset, 8.0),
            ],
            Stroke::new(1.2_f32, color),
        );
    }
}

fn expanded_status_rect(status: Rect, extra_height: f32) -> Rect {
    Rect::from_min_max(
        Pos2::new(
            status.left(),
            (status.top() - extra_height.max(0.0)).max(0.0),
        ),
        status.max,
    )
}

fn paint_gear(painter: &egui::Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let radius = (rect.height() * 0.30).clamp(8.0, 18.0);
    let base_radius = radius * 0.78;
    let stroke = Stroke::new(1.9_f32, color);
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

fn paint_manual_toggle(painter: &egui::Painter, rect: Rect, hidden: bool, color: Color32) {
    let center = rect.center();
    let direction = if hidden { -1.0 } else { 1.0 };
    let tip = Pos2::new(center.x, center.y + direction);
    let stroke = Stroke::new(2.0_f32, color);
    painter.line_segment(
        [Pos2::new(center.x - 7.0, center.y - direction * 7.0), tip],
        stroke,
    );
    painter.line_segment(
        [tip, Pos2::new(center.x + 7.0, center.y - direction * 7.0)],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x - 7.0, center.y + direction * 7.0),
            Pos2::new(center.x + 7.0, center.y + direction * 7.0),
        ],
        Stroke::new(1.5_f32, color.gamma_multiply(0.65)),
    );
}

fn paint_media_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let center = rect.center();
    match icon {
        Icon::Play => {
            let points = vec![
                Pos2::new(center.x - 5.0, center.y - 7.0),
                Pos2::new(center.x + 6.0, center.y),
                Pos2::new(center.x - 5.0, center.y + 7.0),
            ];
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
        }
        Icon::Pause => {
            for offset in [-5.0, 2.0] {
                painter.rect_filled(
                    Rect::from_min_size(
                        Pos2::new(center.x + offset, center.y - 7.0),
                        Vec2::new(3.5, 14.0),
                    ),
                    1.0,
                    color,
                );
            }
        }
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
    bar_height + 2.0 * bottom_margin
}

fn row_top(viewport_height: f32, bar_height: f32, bottom_margin: f32, slide: f32) -> f32 {
    viewport_height - bottom_margin - bar_height + slide
}

fn position_window(ctx: &egui::Context, monitor: Monitor, config: &Config, extra_height: f32) {
    let scale = ctx.pixels_per_point();
    let height = window_height(config) + extra_height;
    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
        monitor.x as f32 / scale,
        (monitor.y as f32 + monitor.height as f32) / scale - height,
    )));
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
        monitor.width as f32 / scale,
        height,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_target_uses_measured_height_before_viewport_resize() {
        let context = egui::Context::default();
        let state = Arc::new(Mutex::new(DashboardState::new()));
        let mut measured = 0.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 76.0))),
            ..Default::default()
        };
        let _ = context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                measured = dashboard::measure_height(ui, &state, &Appearance::default(), 420.0);
            });
        });
        let anchor = Rect::from_min_size(Pos2::new(1200.0, 10.0), Vec2::new(150.0, 56.0));
        let expanded = Rect::from_min_size(Pos2::new(930.0, 10.0), Vec2::new(420.0, 56.0));
        let height = bounded_card_height(measured, 56.0, 900.0, 10.0);
        let target_rect = expanded_card_target(anchor, expanded, height);
        assert!(target_rect.height() > 300.0);
        assert_eq!(target_rect.height(), measured);
        assert_eq!(target_rect.bottom(), anchor.bottom());
        assert_eq!(target_rect.top(), anchor.bottom() - measured);
    }

    #[test]
    fn clock_pill_click_opens_without_painted_text_consuming_input() {
        let context = egui::Context::default();
        let pill = Rect::from_min_size(Pos2::new(100.0, 20.0), Vec2::new(180.0, 56.0));
        let point = pill.center();
        let mut open = false;
        for pressed in [None, Some(true), Some(false)] {
            let mut events = vec![egui::Event::PointerMoved(point)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 100.0))),
                events,
                ..Default::default()
            };
            let _ = context.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let response = ui.interact(pill, Id::new(("clock", 100)), Sense::click());
                    let palette = Palette::for_appearance(&Appearance::default(), 0.0);
                    let galley = clock_galley(ui, "Fri 01 Jan  13:19", palette);
                    let pos = pill.center() - galley.mesh_bounds.center().to_vec2();
                    ctx.layer_painter(ui.layer_id())
                        .with_clip_rect(pill.shrink2(Vec2::new(4.0, 3.0)))
                        .galley(pos, galley, palette.text);
                    if response.clicked() {
                        open = !open;
                    }
                });
            });
        }
        assert!(open);
    }

    #[test]
    fn bottom_strip_click_closes_once_and_next_pill_click_reopens() {
        let context = egui::Context::default();
        let pill = Rect::from_min_size(Pos2::new(100.0, 800.0), Vec2::new(180.0, 56.0));
        let card = Rect::from_min_size(Pos2::new(20.0, 450.0), Vec2::new(260.0, 406.0));
        let strip = dashboard::bottom_click_rect(card);
        let strip_point = Pos2::new(pill.center().x, pill.bottom() - 6.0);
        assert!(strip.contains(strip_point));
        assert!(!outside_all_cards(
            strip_point,
            card,
            &[Island {
                id: "clock".into(),
                text: String::new(),
                rect: pill,
            }],
            &[]
        ));
        assert!(!card_pill_click_rect(pill, Some(strip)).contains(strip_point));
        let mut open = true;
        for (index, (point, pressed)) in [
            (strip_point, None),
            (strip_point, Some(true)),
            (strip_point, Some(false)),
            (strip_point, None),
            (pill.center(), None),
            (pill.center(), Some(true)),
            (pill.center(), Some(false)),
        ]
        .into_iter()
        .enumerate()
        {
            let mut events = vec![egui::Event::PointerMoved(point)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 900.0))),
                events,
                ..Default::default()
            };
            let _ = context.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let strip = open.then(|| dashboard::bottom_click_rect(card));
                    let pill_response = ui.interact(
                        card_pill_click_rect(pill, strip),
                        Id::new("clock-pill"),
                        Sense::click(),
                    );
                    let strip_clicked = strip.is_some_and(|strip| {
                        ui.interact(strip, Id::new("clock-strip"), Sense::click())
                            .clicked()
                    });
                    if pill_response.clicked() || strip_clicked {
                        open = !open;
                    }
                });
            });
            assert_eq!(open, index < 2 || index == 6);
        }
    }

    #[test]
    fn collapsed_clock_text_fits_its_pill_clip() {
        let context = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 100.0))),
            ..Default::default()
        };
        let pill = Rect::from_min_size(Pos2::new(100.0, 20.0), Vec2::new(180.0, 56.0));
        let output = context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let palette = Palette::for_appearance(&Appearance::default(), 0.0);
                let galley = clock_galley(ui, "Fri 01 Jan  12:34", palette);
                assert_eq!(galley.rows.len(), 1);
                let bounds = galley.mesh_bounds;
                let pos = pill.center() - bounds.center().to_vec2();
                ctx.layer_painter(ui.layer_id())
                    .with_clip_rect(pill.shrink2(Vec2::new(4.0, 3.0)))
                    .galley(pos, galley, palette.text);
            });
        });
        let shape = output
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    (text.galley.text() == "Fri 01 Jan12:34")
                        .then_some((shape.clip_rect, text.visual_bounding_rect()))
                } else {
                    None
                }
            })
            .unwrap();
        assert!(
            shape.0.contains_rect(shape.1),
            "clock glyphs exceeded the clip: {shape:?}"
        );
        assert!(pill.contains_rect(shape.1));
    }

    #[test]
    fn spring_neighbors_preserve_edges_and_baseline_through_reversal() {
        let start = Instant::now();
        for expands_left in [false, true] {
            let anchor = Rect::from_min_size(
                Pos2::new(if expands_left { 1000.0 } else { 200.0 }, 800.0),
                Vec2::new(150.0, 56.0),
            );
            let neighbor = Rect::from_min_size(
                Pos2::new(if expands_left { 800.0 } else { 400.0 }, 800.0),
                Vec2::new(150.0, 56.0),
            );
            let collapsed = [0.0, 0.0, 150.0, 56.0, 24.0];
            let mut morph = Morph::new(collapsed);
            morph.go(
                start,
                [
                    if expands_left { -250.0 } else { 0.0 },
                    -400.0,
                    400.0,
                    456.0,
                    24.0,
                ],
                Some(motion::PANEL),
            );
            for ms in (0..1200).step_by(4) {
                let now = start + Duration::from_millis(ms);
                if ms == 400 {
                    morph.go(now, collapsed, Some(motion::RETREAT));
                }
                let [x, y, w, h, _] = morph.sample(now);
                let card = Rect::from_min_size(anchor.min + Vec2::new(x, y), Vec2::new(w, h));
                let mut islands = [
                    Island {
                        id: "clock".into(),
                        text: String::new(),
                        rect: anchor,
                    },
                    Island {
                        id: "neighbor".into(),
                        text: String::new(),
                        rect: neighbor,
                    },
                ];
                move_card_neighbors(&mut islands, "clock", card, 1400.0, 14.0);
                assert!((card.bottom() - anchor.bottom()).abs() < 0.001);
                assert_eq!(islands[1].rect.top(), neighbor.top());
                assert_eq!(islands[1].rect.height(), neighbor.height());
                if expands_left {
                    assert!((card.right() - anchor.right()).abs() < 0.001);
                    assert!(islands[1].rect.right() <= card.left() - 13.999);
                } else {
                    assert_eq!(card.left(), anchor.left());
                    assert!(islands[1].rect.left() >= card.right() + 13.999);
                }
                if ms > 1000 {
                    assert_eq!(islands[1].rect, neighbor);
                }
            }
        }
    }

    #[test]
    fn icon_mask_clears_square_corners_without_changing_center() {
        let mut icon = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 255, 255, 255]));
        round_icon_alpha(&mut icon);
        assert_eq!(icon.get_pixel(0, 0).0[3], 0);
        assert_eq!(icon.get_pixel(63, 63).0[3], 0);
        assert_eq!(icon.get_pixel(32, 32).0[3], 255);
    }

    #[test]
    fn reserved_band_has_equal_top_and_bottom_margins() {
        let config = Config::default();
        assert_eq!(window_height(&config), 76.0);
        assert_eq!(
            window_height(&config) - config.appearance.bar_height,
            2.0 * config.appearance.bottom_margin
        );
    }

    #[test]
    fn row_keeps_its_height_and_bottom_margin_as_viewport_grows() {
        for viewport_height in [76.0, 320.0, 620.0] {
            let top = row_top(viewport_height, 56.0, 10.0, 0.0);
            assert_eq!(top + 56.0, viewport_height - 10.0);
        }
    }

    #[test]
    fn dock_stays_centered_with_balanced_outer_padding() {
        let screen_left = 17.0;
        let screen_width = 1366.0;
        for (count, pinned) in [(0, 0), (1, 1), (3, 2)] {
            let separator = if pinned > 0 && pinned < count {
                DOCK_ICON_GAP + 1.0
            } else {
                0.0
            };
            let width = dock_width_for(40.0, count, separator);
            let left = centered_dock_left(screen_left, screen_width, width);
            assert_eq!(left + width / 2.0, screen_left + screen_width / 2.0);
            let rect = Rect::from_min_size(Pos2::new(left, 0.0), Vec2::new(width, 56.0));
            assert_eq!(dock_grid_rect(rect).left() - rect.left(), DOCK_INSET);
            if count > 0 {
                let last_right = dock_icon_left(rect, count - 1, 40.0, pinned, separator) + 40.0;
                assert_eq!(
                    rect.right() - last_right,
                    DOCK_INSET + DOCK_ICON_GAP + QUICK_TRIGGER_WIDTH
                );
            } else {
                assert_eq!(
                    rect.right() - dock_grid_rect(rect).right(),
                    DOCK_INSET + DOCK_ICON_GAP + QUICK_TRIGGER_WIDTH
                );
            }
            assert_eq!(rect.right() - quick_trigger_rect(rect).right(), DOCK_INSET);
        }
    }

    #[test]
    fn dock_separator_has_equal_spacing_from_adjacent_app_boxes() {
        let separator = DOCK_ICON_GAP + 1.0;
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 56.0));
        let last_pinned_right = dock_icon_left(rect, 1, 40.0, 2, separator) + 40.0;
        let first_unpinned_left = dock_icon_left(rect, 2, 40.0, 2, separator);
        let divider = dock_separator_x(rect, 2, 40.0, separator);
        assert_eq!(divider - last_pinned_right, first_unpinned_left - divider);
    }

    #[test]
    fn dock_row_reserves_running_columns_after_pins_overflow() {
        let separator = DOCK_ICON_GAP + 1.0;
        assert_eq!(dock_row_counts(40.0, 640.0, 0.0, 8, 5), (6, 3));
        assert_eq!(
            dock_row_counts(40.0, dock_width_for(40.0, 4, separator), 0.0, 8, 5),
            (3, 1)
        );
        assert_eq!(dock_row_counts(40.0, 640.0, 0.0, 8, 0), (6, 0));
    }

    #[test]
    fn running_only_dock_places_divider_between_grid_and_icon() {
        let separator = DOCK_ICON_GAP + 1.0;
        let rect = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(dock_width_for(40.0, 1, separator), 56.0),
        );
        let icon_left = dock_icon_left(rect, 0, 40.0, 0, separator);
        let divider = icon_left - DOCK_ICON_GAP - 0.5;
        assert_eq!(divider - dock_grid_rect(rect).right(), icon_left - divider);
        assert_eq!(
            dock_hover_index(
                Some(Pos2::new(icon_left + 20.0, rect.center().y)),
                rect,
                40.0,
                1,
                0,
                None,
                0.0,
            ),
            Some(0)
        );
    }

    #[test]
    fn dock_strip_reserves_space_after_its_icon() {
        let separator = DOCK_ICON_GAP + 1.0;
        let width = dock_action_extent(3);
        let rect = Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(dock_width_for(40.0, 3, separator) + width, 56.0),
        );
        let first = dock_shifted_icon_left(rect, 0, 40.0, 2, separator, Some(1), width);
        let anchor = dock_shifted_icon_left(rect, 1, 40.0, 2, separator, Some(1), width);
        let last = dock_shifted_icon_left(rect, 2, 40.0, 2, separator, Some(1), width);
        assert_eq!(first, dock_icon_left(rect, 0, 40.0, 2, separator));
        assert_eq!(anchor, dock_icon_left(rect, 1, 40.0, 2, separator));
        assert_eq!(last, dock_icon_left(rect, 2, 40.0, 2, separator) + width);
        assert_eq!(
            rect.right() - (last + 40.0),
            DOCK_INSET + DOCK_ICON_GAP + QUICK_TRIGGER_WIDTH
        );
        let button = dock_action_rect(rect, anchor + 40.0, 2);
        assert!(button.right() < last);
    }

    #[test]
    fn dock_preview_expands_above_icon_and_clamps_to_screen() {
        let pill = Rect::from_min_size(Pos2::new(0.0, 800.0), Vec2::new(400.0, 56.0));
        for x in [12.0, 400.0, 788.0] {
            let icon = Rect::from_center_size(Pos2::new(x, 828.0), Vec2::splat(40.0));
            let preview = dock_preview_rect(icon, pill, 3, 800.0);
            assert_eq!(preview.bottom(), pill.top());
            assert!(preview.left() >= 4.0);
            assert!(preview.right() <= 796.0);
            assert_eq!(preview.height(), 108.0);
        }
    }

    #[test]
    fn card_morph_moves_neighbors_without_overlap() {
        let make_islands = || {
            [
                ("media", 20.0, 80.0),
                ("dock", 400.0, 300.0),
                ("status", 800.0, 160.0),
                ("clock", 1040.0, 180.0),
                ("manual_toggle", 1290.0, 56.0),
            ]
            .into_iter()
            .map(|(id, x, width)| Island {
                id: id.into(),
                text: String::new(),
                rect: Rect::from_min_size(Pos2::new(x, 10.0), Vec2::new(width, 56.0)),
            })
            .collect::<Vec<_>>()
        };
        for progress in [0.5, 1.0] {
            let mut islands = make_islands();
            let card = morph_islands(
                &mut islands,
                "clock",
                340.0,
                544.0 * progress,
                progress,
                1400.0,
                20.0,
                14.0,
            )
            .unwrap();
            for island in islands.iter().filter(|island| island.id != "clock") {
                assert!(island.rect.right() <= card.left() || island.rect.left() >= card.right());
                assert!(island.rect.left() >= 20.0);
                assert!(island.rect.right() <= 1380.0);
            }
            assert_eq!(card.bottom(), 66.0);
            assert_eq!(card.right(), 1220.0);
            assert_eq!(islands[4].rect.left(), 1290.0);
        }
    }

    #[test]
    fn left_half_card_keeps_left_edge_and_pushes_right_neighbors() {
        let mut islands = [
            Island {
                id: "media".into(),
                text: String::new(),
                rect: Rect::from_min_size(Pos2::new(40.0, 10.0), Vec2::new(140.0, 56.0)),
            },
            Island {
                id: "telemetry".into(),
                text: String::new(),
                rect: Rect::from_min_size(Pos2::new(200.0, 10.0), Vec2::new(130.0, 56.0)),
            },
            Island {
                id: "dock".into(),
                text: String::new(),
                rect: Rect::from_min_size(Pos2::new(400.0, 10.0), Vec2::new(300.0, 56.0)),
            },
        ];
        let card =
            morph_islands(&mut islands, "media", 340.0, 544.0, 1.0, 1400.0, 20.0, 14.0).unwrap();
        assert_eq!(card.left(), 40.0);
        assert_eq!(card.width(), 340.0);
        assert!(islands[1].rect.left() >= card.right() + 14.0);
        assert_eq!(islands[0].rect.height(), 56.0);
        assert_eq!(islands[1].rect.top(), 10.0);
        assert_eq!(islands[2].rect.top(), 10.0);
    }

    #[test]
    fn outside_press_preserves_other_pill_during_switch() {
        let card = Rect::from_min_size(Pos2::new(900.0, 10.0), Vec2::new(340.0, 600.0));
        let islands = vec![
            Island {
                id: "clock".into(),
                text: String::new(),
                rect: Rect::from_min_size(Pos2::new(1040.0, 554.0), Vec2::new(180.0, 56.0)),
            },
            Island {
                id: "media".into(),
                text: String::new(),
                rect: Rect::from_min_size(Pos2::new(40.0, 554.0), Vec2::new(180.0, 56.0)),
            },
        ];
        assert!(!outside_all_cards(
            Pos2::new(1000.0, 100.0),
            card,
            &islands,
            &[]
        ));
        assert!(!outside_all_cards(
            Pos2::new(1100.0, 580.0),
            card,
            &islands,
            &[]
        ));
        assert!(!outside_all_cards(
            Pos2::new(100.0, 580.0),
            card,
            &islands,
            &[]
        ));
        assert!(outside_all_cards(
            Pos2::new(500.0, 100.0),
            card,
            &islands,
            &[]
        ));
    }

    #[test]
    fn media_title_fits_limit_with_single_ellipsis() {
        assert_eq!(
            truncate_title("Long YouTube movie title", 20),
            "Long YouTube movie …"
        );
        assert_eq!(truncate_title("short", 20), "short");
        assert_eq!(truncate_title("áéíóú", 4), "áéí…");
    }

    #[test]
    fn media_requires_title_and_loaded_artwork() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "media-test",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[255, 255, 255, 255]),
            egui::TextureOptions::LINEAR,
        );
        let mut art = HashMap::new();
        art.insert("file:///cover.png".to_owned(), Some(texture));
        art.insert("file:///pending.png".to_owned(), None);
        let mut track = media::Snapshot {
            player: "org.mpris.MediaPlayer2.test".into(),
            title: "Track".into(),
            artist: String::new(),
            status: media::PlaybackStatus::Paused,
            art_url: Some("file:///cover.png".into()),
            volume_percent: None,
            volume_target: None,
            can_play_pause: true,
            can_previous: false,
            can_next: false,
            position_us: None,
            length_us: None,
            track_id: None,
            can_seek: false,
        };
        assert!(media_is_visible(&track, &art));
        track.title = "  ".into();
        assert!(!media_is_visible(&track, &art));
        track.title = "Track".into();
        track.art_url = Some("file:///pending.png".into());
        assert!(!media_is_visible(&track, &art));
        track.art_url = None;
        assert!(!media_is_visible(&track, &art));
    }

    #[test]
    fn media_switch_retains_old_texture_for_280_ms() {
        let ctx = egui::Context::default();
        let texture = ctx.load_texture(
            "media-switch-test",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[255, 255, 255, 255]),
            egui::TextureOptions::LINEAR,
        );
        let start = Instant::now();
        let mut transition = MediaSwitch::new(start);
        let old = MediaVisual {
            key: "old".into(),
            player: "player".into(),
            title: "Old".into(),
            artist: "Artist".into(),
            texture: texture.clone(),
        };
        let new = MediaVisual {
            key: "new".into(),
            title: "New".into(),
            ..old.clone()
        };
        transition.update(start, Some(old));
        let switch_at = start + motion::MEDIA_SWITCH;
        transition.update(switch_at, Some(new.clone()));
        assert_eq!(
            transition
                .previous
                .as_ref()
                .map(|visual| visual.title.as_str()),
            Some("Old")
        );
        assert!(transition.active(switch_at + Duration::from_millis(140)));
        assert!(transition.progress(switch_at + Duration::from_millis(140)) > 0.5);
        transition.update(switch_at + motion::MEDIA_SWITCH, Some(new));
        assert!(!transition.active(switch_at + motion::MEDIA_SWITCH));
        assert!(transition.previous.is_none());
    }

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
