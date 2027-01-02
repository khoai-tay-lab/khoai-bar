use crate::collectors::{launcher, media, power, status, system};
use crate::config::Launcher as LauncherConfig;
use crate::theme::{self, palette::Palette};
use crate::ui::{dashboard, icons};
use egui::{self, text::LayoutJob, Align2, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::sync::mpsc::{Sender, SyncSender};
use std::time::{Duration, Instant};

const QUICK_BODY: f32 = 12.25;
const QUICK_CAPTION: f32 = 10.75;
const QUICK_BASE_HEIGHT: f32 = 352.0;
const QUICK_VIEW_ID: &str = "quick-view";
const AIRPLANE_PENDING_ID: &str = "quick-airplane-pending";
const AIRPLANE_CONFIRM_TIMEOUT: Duration = Duration::from_secs(20);
pub const LAUNCHER_WIDTH: f32 = 720.0;
pub const LAUNCHER_HEIGHT: f32 = 686.0;
pub const LAUNCHER_DOCK_HEIGHT: f32 = 230.0;
const PAGE_MOVE: Duration = Duration::from_millis(220);
const FOLDER_MOVE: Duration = Duration::from_millis(180);
const EDGE_HOVER: Duration = Duration::from_millis(400);
const EDGE_COOLDOWN: Duration = Duration::from_millis(600);

pub const QUICK_PIN_PAGE: usize = 12;
pub const QUICK_RUNNING_PAGE: usize = 6;

pub struct QuickAppsLayout {
    pub rect: Rect,
    pub pinned_cells: Vec<Rect>,
    pub running_cells: Vec<Rect>,
    pub pinned_back: Rect,
    pub pinned_next: Rect,
    pub running_back: Rect,
    pub running_next: Rect,
    pub actions: Option<Rect>,
    divider: Option<(Pos2, Pos2)>,
}

pub fn quick_apps_layout(
    dock: Rect,
    screen_width: f32,
    pinned: usize,
    running: usize,
    divider_x: f32,
    icon_size: f32,
    icon_gap: f32,
    show_divider: bool,
    actions: bool,
) -> QuickAppsLayout {
    let pinned_rows = pinned.min(QUICK_PIN_PAGE).div_ceil(6);
    let running_rows = running.min(QUICK_RUNNING_PAGE).div_ceil(3);
    let visible_rows = pinned_rows.max(running_rows);
    let pitch = icon_size + icon_gap;
    let zone_gap = icon_gap * 2.0 + 1.0;
    let pinned_right = divider_x - zone_gap / 2.0;
    let running_left = divider_x + zone_gap / 2.0;
    let pinned_zone_left = pinned_right - 6.0 * icon_size - 5.0 * icon_gap;
    let running_zone_right = running_left + 3.0 * icon_size + 2.0 * icon_gap;
    let row0_top = dock.center().y - icon_size / 2.0;
    let row0_bottom = dock.center().y + icon_size / 2.0;
    let highest_top = row0_top - visible_rows as f32 * pitch;
    let pinned_zone_rect = Rect::from_min_max(
        Pos2::new(pinned_zone_left, highest_top),
        Pos2::new(pinned_right, row0_bottom),
    );
    let top_space = if visible_rows > 0 { 22.0 } else { 0.0 } + if actions { 42.0 } else { 0.0 };
    let left = if visible_rows == 0 || pinned == 0 {
        dock.left()
    } else {
        dock.left().min(pinned_zone_rect.left() - 12.0)
    }
    .max(4.0);
    let right = if visible_rows == 0 || running == 0 {
        dock.right()
    } else {
        dock.right().max(running_zone_right + 12.0)
    }
    .min(screen_width - 4.0);
    let rect = Rect::from_min_max(
        Pos2::new(left, (highest_top - top_space).min(dock.top())),
        Pos2::new(right, dock.bottom()),
    );
    let empty = Rect::NOTHING;
    let mut pinned_cells = Vec::new();
    let mut running_cells = Vec::new();
    let mut pinned_back = empty;
    let mut pinned_next = empty;
    let mut running_back = empty;
    let mut running_next = empty;
    if pinned > 0 {
        for index in 0..pinned.min(QUICK_PIN_PAGE) {
            let row_count = (pinned - index / 6 * 6).min(6);
            let row_left = pinned_zone_rect.right()
                - row_count as f32 * icon_size
                - (row_count - 1) as f32 * icon_gap;
            pinned_cells.push(Rect::from_min_size(
                Pos2::new(
                    row_left + (index % 6) as f32 * pitch,
                    row0_top - ((index / 6) + 1) as f32 * pitch,
                ),
                Vec2::splat(icon_size),
            ));
        }
        pinned_back = Rect::from_center_size(
            Pos2::new(pinned_zone_rect.left() + 9.0, highest_top - 11.0),
            Vec2::new(18.0, 18.0),
        );
        pinned_next = pinned_back.translate(Vec2::new(24.0, 0.0));
    }
    if running > 0 {
        for index in 0..running.min(QUICK_RUNNING_PAGE) {
            running_cells.push(Rect::from_min_size(
                Pos2::new(
                    running_left + (index % 3) as f32 * pitch,
                    row0_top - ((index / 3) + 1) as f32 * pitch,
                ),
                Vec2::splat(icon_size),
            ));
        }
        running_back = Rect::from_center_size(
            Pos2::new(running_left + 9.0, highest_top - 11.0),
            Vec2::new(18.0, 18.0),
        );
        running_next = running_back.translate(Vec2::new(24.0, 0.0));
    }
    let divider = show_divider.then(|| {
        (
            Pos2::new(divider_x, highest_top),
            Pos2::new(divider_x, row0_bottom),
        )
    });
    let actions = actions.then(|| {
        Rect::from_min_size(
            Pos2::new(left + 12.0, rect.top() + 4.0),
            Vec2::new(rect.width() - 24.0, 34.0),
        )
    });
    QuickAppsLayout {
        rect,
        pinned_cells,
        running_cells,
        pinned_back,
        pinned_next,
        running_back,
        running_next,
        actions,
        divider,
    }
}

pub fn paint_quick_apps(
    ui: &egui::Ui,
    layout: &QuickAppsLayout,
    pinned_pages: usize,
    running_pages: usize,
) {
    let painter = ui.painter();
    if let Some((top, bottom)) = layout.divider {
        painter.line_segment(
            [top, bottom],
            Stroke::new(1.0_f32, egui::Color32::from_white_alpha(30)),
        );
    }
    for (pages, back, next) in [
        (pinned_pages, layout.pinned_back, layout.pinned_next),
        (running_pages, layout.running_back, layout.running_next),
    ] {
        if pages > 1 {
            icons::paint(
                painter,
                icons::Glyph::ChevronLeft,
                back.center(),
                15.0,
                egui::Color32::LIGHT_GRAY,
            );
            icons::paint(
                painter,
                icons::Glyph::Chevron,
                next.center(),
                15.0,
                egui::Color32::LIGHT_GRAY,
            );
        }
    }
}

struct PageMove {
    from: usize,
    started: Instant,
    direction: f32,
}

struct FolderMove {
    started: Instant,
    closing: bool,
    main_page: usize,
}

#[derive(Default)]
pub struct LauncherState {
    pub query: String,
    pub page: usize,
    pub focus_search: bool,
    pub folder: Option<usize>,
    pub folder_editing: bool,
    pub folder_title: String,
    page_move: Option<PageMove>,
    folder_move: Option<FolderMove>,
    pub dragging: Option<String>,
    press: Option<(String, Instant)>,
    edge_hover: Option<(i8, Instant)>,
    edge_cooldown_until: Option<Instant>,
    edge_needs_exit: bool,
    temporary_pages: usize,
}

impl LauncherState {
    fn page_to(&mut self, page: usize, now: Instant) {
        if page != self.page {
            self.page_move = Some(PageMove {
                from: self.page,
                started: now,
                direction: if page > self.page { 1.0 } else { -1.0 },
            });
            self.page = page;
        }
    }

    pub fn close_folder(&mut self, now: Instant) {
        if self.folder.is_some() && self.folder_move.as_ref().is_none_or(|m| !m.closing) {
            self.folder_move = Some(FolderMove {
                started: now,
                closing: true,
                main_page: self
                    .folder_move
                    .as_ref()
                    .map_or(0, |movement| movement.main_page),
            });
            self.folder_editing = false;
        }
    }

    pub fn reset_visuals(&mut self) {
        self.page_move = None;
        self.folder_move = None;
        self.dragging = None;
        self.press = None;
        self.edge_hover = None;
        self.edge_cooldown_until = None;
        self.edge_needs_exit = false;
        self.temporary_pages = 0;
    }

    pub fn end_drag(&mut self) {
        self.dragging = None;
        self.press = None;
        self.edge_hover = None;
        self.edge_cooldown_until = None;
        self.edge_needs_exit = false;
        self.temporary_pages = 0;
    }

    pub fn animating(&self, now: Instant) -> bool {
        self.page_move
            .as_ref()
            .is_some_and(|m| now.duration_since(m.started) < PAGE_MOVE)
            || self
                .folder_move
                .as_ref()
                .is_some_and(|m| now.duration_since(m.started) < FOLDER_MOVE)
    }
}

pub enum LauncherAction {
    Launch(String),
    TogglePin(String),
    PlaceGrid {
        id: String,
        folder: Option<String>,
        order: Vec<String>,
        pages: Option<Vec<Vec<String>>>,
    },
    RenameFolder {
        id: String,
        name: String,
    },
}

#[derive(Clone, Copy)]
enum LauncherCell {
    App(usize),
    Folder(usize),
}

pub fn show_launcher(
    ui: &mut egui::Ui,
    card: Rect,
    dock: Rect,
    p: Palette,
    apps: &[launcher::Item],
    folders: &[launcher::Folder],
    textures: &mut HashMap<String, egui::TextureHandle>,
    state: &mut LauncherState,
    pinned: &[String],
    prefs: &LauncherConfig,
) -> Option<LauncherAction> {
    if card.width() < 200.0 || card.height() < 210.0 {
        return None;
    }
    let now = Instant::now();
    if state
        .folder_move
        .as_ref()
        .is_some_and(|m| m.closing && now.duration_since(m.started) >= FOLDER_MOVE)
    {
        state.page = state
            .folder_move
            .as_ref()
            .map_or(0, |movement| movement.main_page);
        state.folder = None;
        state.folder_move = None;
    }
    if state
        .page_move
        .as_ref()
        .is_some_and(|m| now.duration_since(m.started) >= PAGE_MOVE)
    {
        state.page_move = None;
    }
    if state.animating(now) || state.dragging.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(16));
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("app-launcher")
            .max_rect(card),
    );
    child.set_clip_rect(card.shrink(3.0).intersect(ui.clip_rect()));
    let body_bottom = (dock.top() - LAUNCHER_DOCK_HEIGHT).min(card.bottom());
    child.painter().text(
        Pos2::new(card.center().x, card.top() + 25.0),
        Align2::CENTER_CENTER,
        "Applications",
        FontId::proportional(19.0),
        p.text,
    );
    let pill_rect = Rect::from_min_max(
        Pos2::new(card.left() + 28.0, card.top() + 49.0),
        Pos2::new(card.right() - 28.0, card.top() + 93.0),
    );
    child
        .painter()
        .rect_filled(pill_rect, 17.0, egui::Color32::from_rgb(0x25, 0x29, 0x36));
    icons::paint(
        child.painter(),
        icons::Glyph::Search,
        Pos2::new(pill_rect.left() + 23.0, pill_rect.center().y),
        18.0,
        p.dim,
    );
    let old_query = state.query.clone();
    let search_id = egui::Id::new("launcher-search-text");
    let text_rect = Rect::from_min_max(
        Pos2::new(pill_rect.left() + 43.0, pill_rect.top()),
        Pos2::new(pill_rect.right() - 38.0, pill_rect.bottom()),
    );
    let response = child.put(
        text_rect,
        egui::TextEdit::singleline(&mut state.query)
            .id(search_id)
            .frame(false)
            .margin(egui::Margin::ZERO)
            .min_size(text_rect.size())
            .vertical_align(egui::Align::Center)
            .hint_text(
                egui::RichText::new("Search apps").color(egui::Color32::from_rgb(0xc5, 0xcb, 0xdc)),
            )
            .text_color(p.text),
    );
    let search_icon = Rect::from_min_max(
        pill_rect.min,
        Pos2::new(text_rect.left(), pill_rect.bottom()),
    );
    let icon_clicked = child
        .interact(search_icon, child.id().with("search-icon"), Sense::click())
        .clicked();
    let clear_rect = Rect::from_center_size(
        Pos2::new(pill_rect.right() - 20.0, pill_rect.center().y),
        Vec2::splat(30.0),
    );
    let clear_clicked = if state.query.is_empty() {
        false
    } else {
        let clear = child.interact(clear_rect, child.id().with("search-clear"), Sense::click());
        if clear.hovered() {
            child
                .painter()
                .rect_filled(clear_rect, 15.0, egui::Color32::from_white_alpha(13));
        }
        icons::paint(
            child.painter(),
            icons::Glyph::Close,
            clear_rect.center(),
            16.0,
            p.dim,
        );
        clear.clicked()
    };
    if clear_clicked {
        state.query.clear();
    }
    if state.focus_search || response.clicked() || icon_clicked || clear_clicked {
        response.request_focus();
        state.focus_search = false;
    }
    if state.query != old_query {
        state.page = 0;
        state.folder = None;
        state.folder_editing = false;
        state.reset_visuals();
    }
    let query = state.query.to_lowercase();
    let folder = state.folder.and_then(|index| folders.get(index));
    let folder_progress = state.folder_move.as_ref().map_or(1.0, |movement| {
        let t = (now.duration_since(movement.started).as_secs_f32() / FOLDER_MOVE.as_secs_f32())
            .clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        if movement.closing {
            1.0 - eased
        } else {
            eased
        }
    });
    let inner = folder.map(|_| {
        Rect::from_min_max(
            Pos2::new(
                card.center().x - (card.width() - 36.0).min(570.0) / 2.0,
                pill_rect.bottom() + 9.0,
            ),
            Pos2::new(
                card.center().x + (card.width() - 36.0).min(570.0) / 2.0,
                body_bottom - 7.0,
            ),
        )
    });
    let inner = inner.map(|rect| {
        Rect::from_center_size(rect.center(), rect.size() * (0.96 + 0.04 * folder_progress))
    });
    if folder.is_some() {
        paint_main_backdrop(
            &mut child,
            card,
            pill_rect.bottom(),
            body_bottom,
            apps,
            folders,
            textures,
            state
                .folder_move
                .as_ref()
                .map_or(0, |movement| movement.main_page),
            p,
            1.0 - 0.45 * folder_progress,
            prefs,
        );
        child.painter().rect_filled(
            Rect::from_min_max(
                Pos2::new(card.left() + 3.0, pill_rect.bottom() + 3.0),
                Pos2::new(card.right() - 3.0, body_bottom),
            ),
            0.0,
            egui::Color32::from_black_alpha((95.0 * folder_progress) as u8),
        );
    }
    if let Some(inner) = inner {
        if child.input(|input| {
            input.pointer.any_pressed()
                && input.pointer.interact_pos().is_some_and(|pos| {
                    card.contains(pos) && !dock.contains(pos) && !inner.contains(pos)
                })
        }) {
            state.close_folder(now);
        }
    }
    let folder = state.folder.and_then(|index| folders.get(index));
    let inner = folder.map(|_| inner.unwrap());
    let mut cells = Vec::new();
    if !query.is_empty() {
        cells.extend(apps.iter().enumerate().filter_map(|(index, item)| {
            (item.app.name.to_lowercase().contains(&query)
                || item.keywords.to_lowercase().contains(&query)
                || item.app.id.to_lowercase().contains(&query))
            .then_some(LauncherCell::App(index))
        }));
    } else if let Some(folder) = folder {
        cells.extend(folder.apps.iter().copied().map(LauncherCell::App));
    } else {
        let grouped: std::collections::HashSet<_> = folders
            .iter()
            .flat_map(|folder| folder.apps.iter().copied())
            .collect();
        cells.extend(
            (0..apps.len())
                .filter(|index| !grouped.contains(index))
                .map(LauncherCell::App),
        );
        cells.extend((0..folders.len()).map(LauncherCell::Folder));
        sort_main_cells(&mut cells, apps, folders, prefs);
    }
    let columns = if let Some(inner) = inner {
        if inner.width() < 520.0 {
            4
        } else {
            5
        }
    } else {
        8
    };
    let rows_per_page = if folder.is_some() { 2 } else { 3 };
    let page_size = columns * rows_per_page;
    let mut page_cells = if folder.is_none() && query.is_empty() {
        main_cell_pages(&cells, apps, folders, prefs)
    } else {
        cells
            .chunks(page_size)
            .map(|chunk| chunk.to_vec())
            .collect::<Vec<_>>()
    };
    if page_cells.is_empty() {
        page_cells.push(Vec::new());
    }
    if folder.is_none() && query.is_empty() && state.dragging.is_some() {
        page_cells.extend((0..state.temporary_pages).map(|_| Vec::new()));
    } else {
        state.temporary_pages = 0;
    }
    let mut pages = page_cells.len();
    state.page = state.page.min(pages - 1);
    let input_action = child.input(|input| {
        (
            input.key_pressed(egui::Key::ArrowLeft),
            input.key_pressed(egui::Key::ArrowRight),
            input.key_pressed(egui::Key::Enter),
            input.smooth_scroll_delta,
            input.pointer.hover_pos(),
        )
    });
    let (left_key, right_key, enter, scroll, pointer) = input_action;
    if enter && !state.folder_editing {
        return cells.first().and_then(|cell| match cell {
            LauncherCell::App(index) => Some(LauncherAction::Launch(apps[*index].app.id.clone())),
            LauncherCell::Folder(_) => None,
        });
    }
    if let Some((folder, inner)) = folder.zip(inner) {
        child.painter().rect_filled(
            inner,
            22.0,
            egui::Color32::from_rgb(0x29, 0x2e, 0x3b).linear_multiply(folder_progress),
        );
        if state.folder_editing {
            let title_rect = Rect::from_center_size(
                Pos2::new(inner.center().x, inner.top() + 25.0),
                Vec2::new(250.0_f32.min(inner.width() - 110.0), 30.0),
            );
            let title_response = child.put(
                title_rect,
                egui::TextEdit::singleline(&mut state.folder_title)
                    .id(child.id().with("folder-title"))
                    .desired_width(title_rect.width())
                    .horizontal_align(egui::Align::Center),
            );
            if title_response.lost_focus() || enter {
                state.folder_editing = false;
                let name = state.folder_title.trim();
                if !name.is_empty() && name != folder.name {
                    return Some(LauncherAction::RenameFolder {
                        id: folder.id.clone(),
                        name: name.to_string(),
                    });
                }
            }
        } else {
            child.painter().text(
                Pos2::new(inner.center().x, inner.top() + 25.0),
                Align2::CENTER_CENTER,
                &folder.name,
                FontId::proportional(17.0),
                p.text.linear_multiply(folder_progress),
            );
        }
        let back = Rect::from_min_size(inner.min + Vec2::new(16.0, 9.0), Vec2::splat(32.0));
        let back_response = child
            .interact(back, child.id().with("folder-back"), Sense::click())
            .on_hover_text("Back to Applications");
        if back_response.hovered() {
            child
                .painter()
                .rect_filled(back, 16.0, egui::Color32::from_white_alpha(13));
        }
        icons::paint(
            child.painter(),
            icons::Glyph::ChevronLeft,
            back.center(),
            17.0,
            p.text.linear_multiply(folder_progress),
        );
        if back_response.clicked() {
            state.close_folder(now);
            return None;
        }
        let edit = Rect::from_min_size(
            Pos2::new(inner.right() - 48.0, inner.top() + 9.0),
            Vec2::splat(32.0),
        );
        let edit_response = child
            .interact(edit, child.id().with("folder-edit"), Sense::click())
            .on_hover_text(if state.folder_editing {
                "Save folder name"
            } else {
                "Rename folder"
            });
        if edit_response.hovered() {
            child
                .painter()
                .rect_filled(edit, 16.0, egui::Color32::from_white_alpha(13));
        }
        icons::paint(
            child.painter(),
            icons::Glyph::Pencil,
            edit.center(),
            17.0,
            p.text.linear_multiply(folder_progress),
        );
        if edit_response.clicked() {
            if state.folder_editing {
                state.folder_editing = false;
                let name = state.folder_title.trim();
                if !name.is_empty() && name != folder.name {
                    return Some(LauncherAction::RenameFolder {
                        id: folder.id.clone(),
                        name: name.to_string(),
                    });
                }
            } else {
                state.folder_title = folder.name.clone();
                state.folder_editing = true;
                child.memory_mut(|memory| memory.request_focus(child.id().with("folder-title")));
            }
        }
    }
    let grid = if let Some(inner) = inner {
        Rect::from_min_max(
            Pos2::new(inner.left() + 39.0, inner.top() + 49.0),
            Pos2::new(inner.right() - 39.0, inner.bottom() - 24.0),
        )
    } else {
        Rect::from_min_max(
            Pos2::new(card.left() + 49.0, pill_rect.bottom() + 12.0),
            Pos2::new(card.right() - 49.0, body_bottom - 31.0),
        )
    };
    if grid.height() < 190.0 {
        return None;
    }
    let scroll_step = if pointer.is_some_and(|pos| card.contains(pos)) {
        scroll.x + scroll.y
    } else {
        0.0
    };
    if (left_key || scroll_step > 5.0) && state.page > 0 {
        state.page_to(state.page - 1, now);
    } else if (right_key || scroll_step < -5.0) && state.page + 1 < pages {
        state.page_to(state.page + 1, now);
    }
    let edge = if state.dragging.is_some() && inner.is_none() && query.is_empty() {
        pointer
            .filter(|pos| pos.y >= grid.top() && pos.y <= grid.bottom())
            .and_then(|pos| {
                if pos.x >= card.left() && pos.x < grid.left() && state.page > 0 {
                    Some(-1)
                } else if pos.x > grid.right() && pos.x <= card.right() {
                    Some(1)
                } else {
                    None
                }
            })
    } else {
        None
    };
    if let Some(direction) = edge {
        let cooling = state.edge_cooldown_until.is_some_and(|until| now < until);
        if !cooling && !state.edge_needs_exit && state.page_move.is_none() {
            let started = match state.edge_hover {
                Some((previous, started)) if previous == direction => started,
                _ => now,
            };
            if now.duration_since(started) >= EDGE_HOVER {
                if direction > 0 && state.page + 1 == pages {
                    state.temporary_pages += 1;
                    page_cells.push(Vec::new());
                    pages += 1;
                }
                state.page_to((state.page as isize + direction as isize) as usize, now);
                state.edge_cooldown_until = Some(now + EDGE_COOLDOWN);
                state.edge_needs_exit = true;
                state.edge_hover = None;
            } else {
                state.edge_hover = Some((direction, started));
            }
        } else {
            state.edge_hover = None;
        }
        child.ctx().request_repaint_after(Duration::from_millis(16));
    } else {
        state.edge_hover = None;
        state.edge_needs_exit = false;
    }
    for (left, glyph, enabled) in [
        (true, icons::Glyph::ChevronLeft, state.page > 0),
        (false, icons::Glyph::Chevron, state.page + 1 < pages),
    ] {
        let highlighted = edge == Some(if left { -1 } else { 1 });
        if (!enabled && !highlighted) || inner.is_some() {
            continue;
        }
        let center = Pos2::new(
            if left {
                if let Some(inner) = inner {
                    inner.left() + 17.0
                } else {
                    card.left() + 25.0
                }
            } else {
                if let Some(inner) = inner {
                    inner.right() - 17.0
                } else {
                    card.right() - 25.0
                }
            },
            grid.center().y,
        );
        let rect = Rect::from_center_size(center, Vec2::splat(32.0));
        let response = child.interact(
            rect,
            child.id().with(("launcher-page", left)),
            Sense::click(),
        );
        if response.hovered() || highlighted {
            child.painter().rect_filled(
                rect,
                16.0,
                egui::Color32::from_white_alpha(if highlighted { 22 } else { 13 }),
            );
        }
        icons::paint(child.painter(), glyph, center, 20.0, p.text);
        if enabled && response.clicked() {
            if left {
                state.page_to(state.page - 1, now);
            } else {
                state.page_to(state.page + 1, now);
            }
        }
    }
    if cells.is_empty() {
        child.painter().text(
            grid.center(),
            Align2::CENTER_CENTER,
            "No apps found",
            FontId::proportional(13.0),
            p.dim,
        );
    }
    let cell = Vec2::new(
        grid.width() / columns as f32,
        grid.height() / rows_per_page as f32,
    );
    let drop_slot = pointer
        .and_then(|pos| grid_slot_at(pos, grid, &page_cells[state.page], columns, page_size));
    let drop_folder = if folder.is_none() {
        drop_slot.and_then(|slot| match page_cells[state.page].get(slot) {
            Some(LauncherCell::Folder(index)) => Some(folders[*index].id.clone()),
            _ => None,
        })
    } else {
        None
    };
    let mut display_pages = page_cells.clone();
    if let (Some(id), Some(slot)) = (state.dragging.as_ref(), drop_slot) {
        if drop_folder.is_none() {
            if folder.is_none() && query.is_empty() {
                display_pages = preview_main_pages(&page_cells, apps, id, Some((state.page, slot)));
            } else {
                let flat = preview_grid_order(&cells, apps, id, state.page * page_size + slot);
                display_pages = flat.chunks(page_size).map(|chunk| chunk.to_vec()).collect();
            }
        }
    }
    let mut passes = Vec::with_capacity(2);
    if let Some(movement) = &state.page_move {
        let t = (now.duration_since(movement.started).as_secs_f32() / PAGE_MOVE.as_secs_f32())
            .clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - t).powi(3);
        passes.push((
            movement.from,
            -movement.direction * grid.width() * eased,
            1.0,
            false,
        ));
        passes.push((
            state.page,
            movement.direction * grid.width() * (1.0 - eased),
            1.0,
            true,
        ));
    } else {
        passes.push((state.page, 0.0, 1.0, true));
    }
    for (paint_page, slide, alpha, interactive) in passes {
        let mut page_child = child.new_child(
            egui::UiBuilder::new()
                .id_salt(("launcher-page-content", interactive))
                .max_rect(grid),
        );
        page_child.set_clip_rect(grid.intersect(child.clip_rect()));
        let visible = display_pages.get(paint_page).map_or(0, Vec::len);
        let rows = visible.div_ceil(columns);
        let first_row_y = grid.center().y - rows as f32 * cell.y / 2.0;
        for (slot, entry) in display_pages
            .get(paint_page)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let row = slot / columns;
            let col = slot % columns;
            let row_count = (visible - row * columns).min(columns);
            let row_start = grid.center().x - row_count as f32 * cell.x / 2.0 + slide;
            let mut rect = Rect::from_min_size(
                Pos2::new(
                    row_start + col as f32 * cell.x,
                    first_row_y + row as f32 * cell.y,
                ),
                cell,
            );
            let cell_id = match entry {
                LauncherCell::App(index) => {
                    format!("app:{}:{}", index, apps[*index].path.display())
                }
                LauncherCell::Folder(index) => format!("folder:{}", folders[*index].id),
            };
            if state.page_move.is_none() {
                let x = child.ctx().animate_value_with_time(
                    egui::Id::new(("launcher-drag-x", &cell_id)),
                    rect.min.x,
                    0.16,
                );
                let y = child.ctx().animate_value_with_time(
                    egui::Id::new(("launcher-drag-y", &cell_id)),
                    rect.min.y,
                    0.16,
                );
                rect = Rect::from_min_size(Pos2::new(x, y), cell);
            }
            let action = page_child.push_id(cell_id, |child| {
                let hit = rect.shrink2(Vec2::new(3.0, 5.0));
                let dragged = matches!(entry, LauncherCell::App(index)
                    if state.dragging.as_deref() == Some(apps[*index].app.id.as_str()));
                let response = child.interact(
                    hit,
                    child.id().with("app"),
                    if interactive {
                        Sense::click_and_drag()
                    } else {
                        Sense::hover()
                    },
                );
                if dragged {
                    child.painter().rect_filled(
                        hit.shrink(7.0), 12.0, egui::Color32::from_white_alpha(18),
                    );
                    return None;
                }
                if interactive && state.dragging.is_some() && matches!(entry,
                    LauncherCell::Folder(index) if drop_folder.as_deref() == Some(folders[*index].id.as_str())) {
                    child.painter().rect_filled(
                        hit, 13.0, p.accent.linear_multiply(0.35),
                    );
                } else if interactive && response.hovered() && state.dragging.is_none() {
                    child
                        .painter()
                        .rect_filled(hit, 13.0, egui::Color32::from_white_alpha(13));
                }
                let icon = Rect::from_center_size(
                    Pos2::new(rect.center().x, rect.top() + 30.0),
                    Vec2::splat(42.0),
                );
                let label = match entry {
                    LauncherCell::App(index) => {
                        let item = &apps[*index];
                        paint_launcher_icon(
                            child,
                            item,
                            textures,
                            icon,
                            p.text,
                            alpha * folder_progress,
                        );
                        if pinned.iter().any(|id| id == &item.app.id) {
                            child.painter().circle_filled(
                                Pos2::new(icon.right() - 2.0, icon.bottom() - 2.0),
                                3.0,
                                p.accent.linear_multiply(alpha * folder_progress),
                            );
                        }
                        &item.app.name
                    }
                    LauncherCell::Folder(index) => {
                        let folder = &folders[*index];
                        child.painter().rect_filled(
                            icon.expand(4.0),
                            13.0,
                            egui::Color32::from_rgb(0x3b, 0x42, 0x55)
                                .linear_multiply(alpha * folder_progress),
                        );
                        for (preview, app_index) in folder.apps.iter().take(4).enumerate() {
                            let x = preview % 2;
                            let y = preview / 2;
                            let mini = Rect::from_min_size(
                                Pos2::new(
                                    icon.left() + x as f32 * 22.0,
                                    icon.top() + y as f32 * 22.0,
                                ),
                                Vec2::splat(19.0),
                            );
                            paint_launcher_icon(
                                child,
                                &apps[*app_index],
                                textures,
                                mini,
                                p.text,
                                alpha * folder_progress,
                            );
                        }
                        &folder.name
                    }
                };
                let caption = Rect::from_min_max(
                    Pos2::new(rect.left() + 3.0, rect.top() + 58.0),
                    Pos2::new(rect.right() - 3.0, rect.bottom() - 5.0),
                );
                let mut job = LayoutJob::simple(
                    label.clone(),
                    FontId::proportional(11.5),
                    p.text.linear_multiply(alpha * folder_progress),
                    caption.width(),
                );
                job.wrap.max_rows = 2;
                let galley = child.painter().layout_job(job);
                child.painter().with_clip_rect(caption).galley(
                    Pos2::new(
                        caption.center().x - galley.size().x / 2.0,
                        caption.top() + (caption.height() - galley.size().y).max(0.0) / 2.0,
                    ),
                    galley,
                    p.text.linear_multiply(alpha * folder_progress),
                );
                if interactive {
                    if let LauncherCell::App(index) = entry {
                        let id = &apps[*index].app.id;
                        if response.is_pointer_button_down_on() {
                            let pressed = state.press.get_or_insert_with(|| (id.clone(), now));
                            if pressed.0 == *id
                                && (response.drag_started()
                                    || now.duration_since(pressed.1) >= Duration::from_millis(350))
                            {
                                state.dragging = Some(id.clone());
                            } else {
                                child
                                    .ctx()
                                    .request_repaint_after(Duration::from_millis(350));
                            }
                        }
                    }
                }
                if interactive && response.clicked() && state.dragging.is_none() {
                    match entry {
                        LauncherCell::App(index) => {
                            return Some(LauncherAction::Launch(apps[*index].app.id.clone()));
                        }
                        LauncherCell::Folder(index) => {
                            let main_page = state.page;
                            state.folder = Some(*index);
                            state.folder_editing = false;
                            state.folder_title = folders[*index].name.clone();
                            state.page = 0;
                            state.page_move = None;
                            state.folder_move = Some(FolderMove {
                                started: now,
                                closing: false,
                                main_page,
                            });
                            return None;
                        }
                    }
                }
                if interactive && response.secondary_clicked() {
                    if let LauncherCell::App(index) = entry {
                        return Some(LauncherAction::TogglePin(apps[*index].app.id.clone()));
                    }
                }
                None
            });
            if action.inner.is_some() {
                return action.inner;
            }
        }
        if interactive && state.page_move.is_none() && state.dragging.is_some() {
            if let Some(target_idx) = drop_slot.filter(|_| drop_folder.is_none()) {
                if target_idx <= visible {
                    let local_slot = target_idx.min(visible.saturating_sub(1));
                    let row = local_slot / columns;
                    let col = local_slot % columns;
                    let row_count = visible.saturating_sub(row * columns).min(columns).max(1);
                    let slot_rect = Rect::from_min_size(
                        Pos2::new(
                            grid.center().x - row_count as f32 * cell.x / 2.0 + col as f32 * cell.x,
                            first_row_y + row as f32 * cell.y,
                        ),
                        cell,
                    );
                    page_child.painter().rect_stroke(
                        slot_rect.shrink2(Vec2::new(6.0, 8.0)),
                        12.0,
                        Stroke::new(1.5_f32, p.accent.linear_multiply(0.8)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
    }
    let dots_y = inner.map_or(body_bottom - 18.0, |inner| inner.bottom() - 12.0);
    let first = card.center().x - (pages as f32 - 1.0) * 8.0 / 2.0;
    for page in 0..pages {
        let center = Pos2::new(first + page as f32 * 8.0, dots_y);
        let dot = Rect::from_center_size(center, Vec2::splat(8.0));
        let response = child.interact(dot, child.id().with(("launcher-dot", page)), Sense::click());
        if response.clicked() {
            state.page_to(page, now);
        }
        child.painter().circle_filled(
            center,
            if page == state.page { 3.0 } else { 2.5 },
            if page == state.page {
                egui::Color32::from_rgb(0xe3, 0xe5, 0xff)
            } else {
                egui::Color32::from_white_alpha(65)
            },
        );
    }
    if let (Some(id), Some(_)) = (state.dragging.as_ref(), drop_slot) {
        if child.input(|input| input.pointer.any_released()) {
            let destination = drop_folder
                .clone()
                .or_else(|| folder.map(|folder| folder.id.clone()));
            let order = if let Some(folder_id) = &drop_folder {
                folders
                    .iter()
                    .find(|folder| &folder.id == folder_id)
                    .map(|folder| {
                        folder
                            .apps
                            .iter()
                            .map(|index| format!("app:{}", apps[*index].app.id))
                            .chain(std::iter::once(format!("app:{id}")))
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                display_pages
                    .iter()
                    .flatten()
                    .map(|cell| cell_key(*cell, apps, folders))
                    .collect()
            };
            let pages = if folder.is_none() && query.is_empty() {
                let placed = if drop_folder.is_some() {
                    preview_main_pages(&page_cells, apps, id, None)
                } else {
                    preview_main_pages(
                        &page_cells,
                        apps,
                        id,
                        Some((state.page, drop_slot.unwrap())),
                    )
                };
                Some(
                    placed
                        .iter()
                        .map(|page| {
                            page.iter()
                                .map(|cell| cell_key(*cell, apps, folders))
                                .collect()
                        })
                        .collect(),
                )
            } else {
                None
            };
            return Some(LauncherAction::PlaceGrid {
                id: id.clone(),
                folder: destination,
                order,
                pages,
            });
        }
    }
    None
}

fn grid_slot_at(
    pos: Pos2,
    grid: Rect,
    cells: &[LauncherCell],
    columns: usize,
    page_size: usize,
) -> Option<usize> {
    if !grid.contains(pos) {
        return None;
    }
    let visible = cells.len().min(page_size);
    let rows = visible.div_ceil(columns).max(1);
    let cell = Vec2::new(
        grid.width() / columns as f32,
        grid.height() / (page_size / columns) as f32,
    );
    let first_y = grid.center().y - rows as f32 * cell.y / 2.0;
    let row = ((pos.y - first_y) / cell.y)
        .floor()
        .clamp(0.0, (rows - 1) as f32) as usize;
    let row_count = visible.saturating_sub(row * columns).min(columns);
    let first_x = grid.center().x - row_count as f32 * cell.x / 2.0;
    let column = ((pos.x - first_x) / cell.x)
        .floor()
        .clamp(0.0, row_count as f32) as usize;
    let local_slot = row * columns + column;
    Some(local_slot.min(cells.len()))
}

fn preview_grid_order(
    cells: &[LauncherCell],
    apps: &[launcher::Item],
    id: &str,
    target_idx: usize,
) -> Vec<LauncherCell> {
    let mut preview = cells.to_vec();
    if let Some(from_idx) = preview
        .iter()
        .position(|entry| matches!(entry, LauncherCell::App(index) if apps[*index].app.id == id))
    {
        move_to_target(&mut preview, from_idx, target_idx);
    } else if let Some(index) = apps.iter().position(|item| item.app.id == id) {
        preview.insert(target_idx.min(preview.len()), LauncherCell::App(index));
    }
    preview
}

fn move_to_target<T>(items: &mut Vec<T>, from_idx: usize, target_idx: usize) {
    let entry = items.remove(from_idx);
    let insert_idx = target_idx
        .saturating_sub(usize::from(from_idx < target_idx))
        .min(items.len());
    items.insert(insert_idx, entry);
}

fn cell_key(cell: LauncherCell, apps: &[launcher::Item], folders: &[launcher::Folder]) -> String {
    match cell {
        LauncherCell::App(index) => format!("app:{}", apps[index].app.id),
        LauncherCell::Folder(index) => format!("folder:{}", folders[index].id),
    }
}

fn main_cell_pages(
    cells: &[LauncherCell],
    apps: &[launcher::Item],
    folders: &[launcher::Folder],
    prefs: &LauncherConfig,
) -> Vec<Vec<LauncherCell>> {
    if prefs.item_pages.is_empty() {
        return cells.chunks(24).map(|chunk| chunk.to_vec()).collect();
    }
    let mut remaining = cells.to_vec();
    let mut pages = Vec::new();
    for saved_page in &prefs.item_pages {
        let mut page = Vec::new();
        for key in saved_page.iter().take(24) {
            if let Some(index) = remaining
                .iter()
                .position(|cell| cell_key(*cell, apps, folders) == *key)
            {
                page.push(remaining.remove(index));
            }
        }
        pages.push(page);
    }
    for cell in remaining {
        if pages
            .last()
            .is_none_or(|page: &Vec<LauncherCell>| page.len() == 24)
        {
            pages.push(Vec::new());
        }
        pages.last_mut().unwrap().push(cell);
    }
    while pages.len() > 1 && pages.last().is_some_and(Vec::is_empty) {
        pages.pop();
    }
    pages
}

fn preview_main_pages(
    pages: &[Vec<LauncherCell>],
    apps: &[launcher::Item],
    id: &str,
    target: Option<(usize, usize)>,
) -> Vec<Vec<LauncherCell>> {
    let mut result = pages.to_vec();
    let mut source = None;
    let mut item = None;
    for (page_index, page) in result.iter_mut().enumerate() {
        if let Some(index) = page.iter().position(
            |entry| matches!(entry, LauncherCell::App(app_index) if apps[*app_index].app.id == id),
        ) {
            item = Some(page.remove(index));
            source = Some((page_index, index));
            break;
        }
    }
    if item.is_none() {
        item = apps
            .iter()
            .position(|app| app.app.id == id)
            .map(LauncherCell::App);
    }
    if let (Some((page_index, slot)), Some(item)) = (target, item) {
        if let Some(page) = result.get_mut(page_index) {
            let adjusted =
                slot.saturating_sub(usize::from(source.is_some_and(|(from_page, from_slot)| {
                    from_page == page_index && from_slot < slot
                })));
            page.insert(adjusted.min(page.len()), item);
            if page.len() > 24 {
                let overflow = page.pop().unwrap();
                result.push(vec![overflow]);
            }
        }
    }
    while result.len() > 1 && result.last().is_some_and(Vec::is_empty) {
        result.pop();
    }
    result
}

fn sort_main_cells(
    cells: &mut [LauncherCell],
    apps: &[launcher::Item],
    folders: &[launcher::Folder],
    prefs: &LauncherConfig,
) {
    cells.sort_by_key(|cell| {
        let key = cell_key(*cell, apps, folders);
        let custom = prefs.item_order.iter().position(|item| item == &key);
        let (gnome, name) = match cell {
            LauncherCell::App(index) => (apps[*index].order, apps[*index].app.name.to_lowercase()),
            LauncherCell::Folder(index) => {
                (folders[*index].order, folders[*index].name.to_lowercase())
            }
        };
        (custom.is_none(), custom.unwrap_or(usize::MAX), gnome, name)
    });
}

fn paint_main_backdrop(
    ui: &mut egui::Ui,
    card: Rect,
    search_bottom: f32,
    body_bottom: f32,
    apps: &[launcher::Item],
    folders: &[launcher::Folder],
    textures: &mut HashMap<String, egui::TextureHandle>,
    page: usize,
    palette: Palette,
    alpha: f32,
    prefs: &LauncherConfig,
) {
    let grid = Rect::from_min_max(
        Pos2::new(card.left() + 49.0, search_bottom + 12.0),
        Pos2::new(card.right() - 49.0, body_bottom - 31.0),
    );
    if grid.height() < 190.0 {
        return;
    }
    let grouped: std::collections::HashSet<_> = folders
        .iter()
        .flat_map(|folder| folder.apps.iter().copied())
        .collect();
    let mut cells: Vec<_> = (0..apps.len())
        .filter(|index| !grouped.contains(index))
        .map(LauncherCell::App)
        .chain((0..folders.len()).map(LauncherCell::Folder))
        .collect();
    sort_main_cells(&mut cells, apps, folders, prefs);
    let pages = main_cell_pages(&cells, apps, folders, prefs);
    let page_cells = pages.get(page).map(Vec::as_slice).unwrap_or(&[]);
    let cell_size = Vec2::new(grid.width() / 8.0, grid.height() / 3.0);
    let visible = page_cells.len();
    let rows = visible.div_ceil(8);
    let first_y = grid.center().y - rows as f32 * cell_size.y / 2.0;
    let mut backdrop = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("folder-backdrop")
            .max_rect(grid),
    );
    backdrop.set_clip_rect(grid.intersect(ui.clip_rect()));
    for (slot, entry) in page_cells.iter().enumerate() {
        let row = slot / 8;
        let row_count = (visible - row * 8).min(8);
        let x = grid.center().x - row_count as f32 * cell_size.x / 2.0
            + (slot % 8) as f32 * cell_size.x;
        let rect = Rect::from_min_size(Pos2::new(x, first_y + row as f32 * cell_size.y), cell_size);
        let icon = Rect::from_center_size(
            Pos2::new(rect.center().x, rect.top() + 30.0),
            Vec2::splat(42.0),
        );
        let label = match entry {
            LauncherCell::App(index) => {
                paint_launcher_icon(
                    &backdrop,
                    &apps[*index],
                    textures,
                    icon,
                    palette.text,
                    alpha,
                );
                &apps[*index].app.name
            }
            LauncherCell::Folder(index) => {
                let folder = &folders[*index];
                backdrop.painter().rect_filled(
                    icon.expand(4.0),
                    13.0,
                    egui::Color32::from_rgb(0x3b, 0x42, 0x55).linear_multiply(alpha),
                );
                for (preview, app_index) in folder.apps.iter().take(4).enumerate() {
                    let mini = Rect::from_min_size(
                        icon.min
                            + Vec2::new((preview % 2) as f32 * 22.0, (preview / 2) as f32 * 22.0),
                        Vec2::splat(19.0),
                    );
                    paint_launcher_icon(
                        &backdrop,
                        &apps[*app_index],
                        textures,
                        mini,
                        palette.text,
                        alpha,
                    );
                }
                &folder.name
            }
        };
        let caption = Rect::from_min_max(
            Pos2::new(rect.left() + 3.0, rect.top() + 58.0),
            Pos2::new(rect.right() - 3.0, rect.bottom() - 5.0),
        );
        let mut job = LayoutJob::simple(
            label.clone(),
            FontId::proportional(11.5),
            palette.text.linear_multiply(alpha),
            caption.width(),
        );
        job.wrap.max_rows = 2;
        let galley = backdrop.painter().layout_job(job);
        backdrop.painter().with_clip_rect(caption).galley(
            Pos2::new(
                caption.center().x - galley.size().x / 2.0,
                caption.top() + (caption.height() - galley.size().y).max(0.0) / 2.0,
            ),
            galley,
            palette.text.linear_multiply(alpha),
        );
    }
}

pub(crate) fn paint_launcher_icon(
    ui: &egui::Ui,
    item: &launcher::Item,
    textures: &mut HashMap<String, egui::TextureHandle>,
    rect: Rect,
    color: egui::Color32,
    alpha: f32,
) {
    paint_launcher_icon_on(ui.ctx(), ui.painter(), item, textures, rect, color, alpha);
}

pub(crate) fn paint_launcher_icon_on(
    ctx: &egui::Context,
    painter: &egui::Painter,
    item: &launcher::Item,
    textures: &mut HashMap<String, egui::TextureHandle>,
    rect: Rect,
    color: egui::Color32,
    alpha: f32,
) {
    if let Some(image) = &item.image {
        let texture = textures.entry(item.app.id.clone()).or_insert_with(|| {
            ctx.load_texture(
                format!("launcher-{}", item.app.id),
                image.clone(),
                egui::TextureOptions::LINEAR,
            )
        });
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            egui::Color32::WHITE.linear_multiply(alpha),
        );
    } else {
        painter.rect_filled(
            rect,
            rect.width() / 4.0,
            egui::Color32::from_rgb(0x24, 0x25, 0x2a).linear_multiply(alpha),
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            item.app
                .name
                .chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string(),
            FontId::proportional(rect.width() * 0.5),
            color.linear_multiply(alpha),
        );
    }
}

pub fn airplane_active(ctx: &egui::Context, status: &status::Snapshot) -> bool {
    let id = egui::Id::new(AIRPLANE_PENDING_ID);
    if let Some((target, started)) = ctx.data(|data| data.get_temp::<(bool, Instant)>(id)) {
        let elapsed = started.elapsed();
        if status.airplane == Some(target) || elapsed >= AIRPLANE_CONFIRM_TIMEOUT {
            ctx.data_mut(|data| data.remove::<(bool, Instant)>(id));
        } else {
            ctx.request_repaint_after(AIRPLANE_CONFIRM_TIMEOUT - elapsed);
            return target;
        }
    }
    status.airplane == Some(true)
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
    pub status_commands: &'a SyncSender<status::Request>,
    pub media_commands: &'a Sender<media::Command>,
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
    widgets.hovered.bg_fill = egui::Color32::TRANSPARENT;
    widgets.hovered.weak_bg_fill = egui::Color32::TRANSPARENT;
    widgets.active.bg_fill = egui::Color32::TRANSPARENT;
    widgets.active.weak_bg_fill = egui::Color32::TRANSPARENT;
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
        QuickView::Keyboard => return 62.0,
        QuickView::Overview => return 0.0,
        _ => 1,
    };
    54.0 + 38.0 * rows as f32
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

fn glyph(ui: &egui::Ui, name: &str, center: Pos2, color: egui::Color32) {
    if let Some(glyph) = icons::Glyph::named(name) {
        icons::paint(ui.painter(), glyph, center, 15.5, color);
    }
}

fn circle_button(ui: &mut egui::Ui, r: Rect, id: &str, tooltip: &str, p: Palette) -> bool {
    let response = ui
        .interact(r, ui.id().with(id), Sense::click())
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    ui.painter().circle_filled(
        r.center(),
        r.width() / 2.0,
        egui::Color32::from_rgb(0x2b, 0x2c, 0x31),
    );
    if response.hovered() {
        ui.painter().circle_filled(
            r.center(),
            r.width() / 2.0,
            egui::Color32::from_white_alpha(13),
        );
    }
    glyph(ui, id, r.center(), p.text);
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
    paint_thin_slider(
        ui.painter(),
        track,
        state.value / max.max(1) as f32,
        response.hovered(),
        enabled,
        p,
    );
    (
        state.value,
        send.then_some((rounded, response.drag_stopped() || response.clicked())),
    )
}

pub(crate) fn paint_thin_slider(
    painter: &egui::Painter,
    track: Rect,
    fraction: f32,
    hovered: bool,
    enabled: bool,
    p: Palette,
) {
    painter.rect_filled(track, 2.5, p.track);
    let fill = track.width() * fraction.clamp(0.0, 1.0);
    if fill > 0.0 {
        painter.rect_filled(
            Rect::from_min_size(track.min, Vec2::new(fill, 5.0)),
            2.5,
            p.accent,
        );
    }
    painter.circle_filled(
        Pos2::new(track.left() + fill, track.center().y),
        if hovered { 6.0 } else { 5.0 },
        if enabled { p.text } else { p.faint },
    );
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
    expanded: bool,
    p: Palette,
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
    if response.hovered() && available {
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
            egui::Color32::from_white_alpha(13),
        );
    }
    let fg = if !available {
        p.faint
    } else if active {
        egui::Color32::WHITE
    } else {
        p.text
    };
    glyph(ui, icon, Pos2::new(main.left() + 18.0, main.center().y), fg);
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
        if hit.hovered() && available {
            ui.painter().rect_filled(
                side,
                egui::CornerRadius {
                    nw: 0,
                    sw: 0,
                    ne: radius,
                    se: radius,
                },
                egui::Color32::from_white_alpha(13),
            );
        }
        ui.painter().vline(
            side.left(),
            side.top() + 7.0..=side.bottom() - 7.0,
            Stroke::new(1.0_f32, theme::palette::alpha(fg, 0.34)),
        );
        icons::paint(
            ui.painter(),
            if expanded {
                icons::Glyph::ChevronDown
            } else {
                icons::Glyph::Chevron
            },
            side.center(),
            15.0,
            fg,
        );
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
        icons::paint_battery(
            ui.painter(),
            pill.min + Vec2::new(20.0, 17.0),
            (b.percentage / 100.0) as f32,
            b.charging,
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
        if circle_button(ui, area, id, tip, p) {
            let _ = data.status_commands.try_send(request);
        }
    }
    let volume = &data.status.volume;
    let pct_width = percentage_width(ui, QUICK_BODY, p.text);
    for (y, id, current, max, enabled) in [
        (47.0, "volume", volume.percent, 150, volume.available),
        (
            89.0,
            "brightness",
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
        if hit.clicked() {
            let _ = data.status_commands.try_send(status::Request::ToggleMute);
        }
        let track = Rect::from_min_max(
            Pos2::new(button.right() + 13.0, row.top()),
            Pos2::new(row.right() - pct_width - 12.0, row.bottom()),
        );
        let (value, changed) =
            thin_slider(ui, track, id, current, max, enabled, id == "brightness", p);
        let glyph = if id == "volume" {
            icons::Glyph::Speaker {
                percent: value.round() as u8,
                muted: volume.muted || !volume.available,
            }
        } else {
            icons::Glyph::Sun
        };
        icons::paint(
            ui.painter(),
            glyph,
            button.center(),
            15.5,
            if enabled { p.text } else { p.faint },
        );
        if let Some((value, final_change)) = changed {
            let request = if id == "volume" {
                status::Request::SetVolume(value)
            } else if final_change {
                status::Request::CommitBrightness(value)
            } else {
                status::Request::SetBrightness(value)
            };
            let _ = data.status_commands.try_send(request);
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
    let airplane_active = airplane_active(ui.ctx(), data.status);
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
            match mode {
                "performance" => "performance",
                "power-saver" => "power-saver",
                _ => "mode",
            },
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
            keyboard.is_some_and(|k| k.max > 0),
            true,
            QuickView::Keyboard,
        ),
        (
            "Airplane Mode",
            loading,
            "airplane",
            airplane_active,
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
        let icon = match name {
            "Wi-Fi" if !wifi.enabled => "wifi-off",
            "Bluetooth" if !bt.enabled => "bluetooth-off",
            _ => icon,
        };
        let (clicked, open) = quick_tile(
            ui,
            tile,
            name,
            subtitle,
            icon,
            active,
            available,
            drawer,
            target == view,
            p,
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
                let _ = data.status_commands.try_send(status::Request::ScanWifi);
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
                "Keyboard" => {
                    let Some(keyboard) = keyboard else { continue };
                    status::Request::SetKeyboard {
                        device: keyboard.device.clone(),
                        level: if active { 0 } else { keyboard.max },
                    }
                }
                "Airplane Mode" => status::Request::SetAirplane(!active),
                "Auto Rotate" => status::Request::SetAutoRotate(!active),
                _ => continue,
            };
            if data.status_commands.try_send(request).is_ok() && name == "Airplane Mode" {
                ui.data_mut(|data| {
                    data.insert_temp(
                        egui::Id::new(AIRPLANE_PENDING_ID),
                        (!active, Instant::now()),
                    )
                });
                ui.ctx().request_repaint();
            }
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
    let (list_id, footer) = match view {
        QuickView::Wifi => ("wifi", Some(("All Networks", "wifi"))),
        QuickView::Bluetooth => ("bluetooth", Some(("Bluetooth Settings", "bluetooth"))),
        QuickView::Power => ("power", Some(("Power Settings", "power"))),
        QuickView::Keyboard => ("keyboard", None),
        QuickView::Overview => return,
    };
    ui.painter()
        .rect_filled(r, 18.0, egui::Color32::from_rgb(0x24, 0x25, 0x2a));
    if view == QuickView::Keyboard {
        if let Some(k) = &data.status.keyboard {
            let slider =
                Rect::from_min_max(r.min + Vec2::new(25.0, 11.0), r.max - Vec2::new(25.0, 11.0));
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
                let _ = data.status_commands.try_send(status::Request::SetKeyboard {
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
    let list = Rect::from_min_max(r.min + Vec2::new(9.0, 8.0), r.max - Vec2::new(9.0, 39.0));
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
                .id_salt(("quick-list", list_id))
                .max_rect(list),
        );
        child.set_clip_rect(list.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical()
            .id_salt(("quick-list-scroll", list_id))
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
                            egui::Color32::from_white_alpha(13),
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
                        icon_name,
                        Pos2::new(area.left() + 17.0, area.center().y),
                        p.text,
                    );
                    if entry.secured {
                        let lock = Pos2::new(area.left() + 37.0, area.center().y);
                        icons::paint(ui.painter(), icons::Glyph::Lock, lock, 15.0, p.dim);
                    }
                    let name_left = area.left() + if entry.secured { 49.0 } else { 38.0 };
                    let connected_wifi = view == QuickView::Wifi && entry.active;
                    let name_width = if connected_wifi {
                        ui.painter()
                            .layout_no_wrap(
                                entry.name.replace(['\n', '\r'], " "),
                                FontId::proportional(QUICK_BODY),
                                p.text,
                            )
                            .size()
                            .x
                    } else {
                        0.0
                    };
                    let name_right = if connected_wifi {
                        name_left + name_width.min((area.right() - name_left - 28.0).max(0.0))
                    } else {
                        area.right() - if entry.active { 30.0 } else { 8.0 }
                    };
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
                        icons::paint(
                            ui.painter(),
                            icons::Glyph::Check,
                            Pos2::new(
                                if connected_wifi {
                                    name_right + 10.0
                                } else {
                                    area.right() - 17.0
                                },
                                area.center().y,
                            ),
                            15.0,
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
                        let queued = data.status_commands.try_send(request).is_ok();
                        if queued && view == QuickView::Wifi {
                            ui.data_mut(|d| d.remove::<(String, f64)>(view_id.with("pending")));
                        }
                        if queued && view == QuickView::Bluetooth {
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
                .try_send(status::Request::LaunchSettingsPanel(panel));
        }
    }
    if view == QuickView::Wifi && data.status.wifi_connecting.is_some() {
        paint_pending_spinner(ui, r, p, ui.input(|i| i.time));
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
            paint_pending_spinner(ui, r, p, ui.input(|i| i.time));
        } else {
            ui.data_mut(|d| d.remove::<(String, f64)>(pending_id));
        }
    }
}

fn paint_pending_spinner(ui: &egui::Ui, r: Rect, p: Palette, time: f64) {
    let center = Pos2::new(r.right() - 21.0, r.bottom() - 20.0);
    let phase = time as f32 * 7.0;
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
                ui.painter()
                    .rect_filled(rect, 12.0, egui::Color32::from_rgb(0x24, 0x25, 0x2a));
                if response.hovered() {
                    ui.painter()
                        .rect_filled(rect, 12.0, egui::Color32::from_white_alpha(13));
                }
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
            } else {
                egui::Color32::from_rgb(0x24, 0x25, 0x2a)
            },
        );
        if kind != 1 && response.hovered() {
            ui.painter().rect_filled(
                rect,
                rect.height() / 2.0,
                egui::Color32::from_white_alpha(13),
            );
        }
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
    fn quick_apps_pages_use_side_by_side_grids_in_the_dock() {
        let dock = Rect::from_min_size(Pos2::new(280.0, 480.0), Vec2::new(300.0, 56.0));
        let layout = quick_apps_layout(dock, 800.0, 30, 20, 560.0, 40.0, 8.0, true, true);
        assert_eq!(layout.pinned_cells.len(), 12);
        assert_eq!(layout.running_cells.len(), 6);
        assert_eq!(layout.rect.bottom(), dock.bottom());
        assert!(layout
            .pinned_cells
            .iter()
            .all(|cell| layout.rect.contains_rect(*cell)));
        assert!(layout
            .running_cells
            .iter()
            .all(|cell| layout.rect.contains_rect(*cell)));
        assert!(layout
            .actions
            .is_some_and(|actions| layout.rect.contains_rect(actions)));
        assert_eq!(layout.running_cells[0].top(), layout.pinned_cells[0].top());
        assert!(layout.running_cells[0].left() > 560.0);
        assert!(layout.pinned_cells[5].right() < 560.0);
        assert_eq!(layout.pinned_cells[0].bottom(), dock.center().y - 28.0);
        assert_eq!(
            layout.pinned_cells[6].bottom(),
            layout.pinned_cells[0].top() - 8.0
        );
        let (divider_top, divider_bottom) = layout.divider.unwrap();
        assert_eq!(divider_top.y, layout.pinned_cells[6].top());
        assert_eq!(divider_bottom.y, dock.center().y + 20.0);
    }

    #[test]
    fn quick_apps_stays_compact_without_overflow() {
        let dock = Rect::from_min_size(Pos2::new(280.0, 480.0), Vec2::new(300.0, 56.0));
        let layout = quick_apps_layout(dock, 800.0, 0, 0, 520.0, 40.0, 8.0, true, false);
        assert_eq!(layout.rect, dock);
        assert!(layout.pinned_cells.is_empty());
        assert!(layout.running_cells.is_empty());
        let (top, bottom) = layout.divider.unwrap();
        assert_eq!(top.y, dock.center().y - 20.0);
        assert_eq!(bottom.y, dock.center().y + 20.0);
    }

    #[test]
    fn quick_apps_divider_uses_highest_occupied_row() {
        let dock = Rect::from_min_size(Pos2::new(280.0, 480.0), Vec2::new(300.0, 56.0));
        let layout = quick_apps_layout(dock, 800.0, 2, 4, 520.0, 40.0, 8.0, true, false);
        let (top, bottom) = layout.divider.unwrap();
        assert_eq!(top.y, layout.running_cells[3].top());
        assert_eq!(bottom.y, dock.center().y + 20.0);
        assert_eq!(layout.pinned_cells[0].bottom(), dock.center().y - 28.0);
        assert_eq!(layout.pinned_cells[1].right(), 511.5);
        assert_eq!(
            layout.pinned_cells[1].left() - layout.pinned_cells[0].right(),
            8.0
        );
    }

    #[test]
    fn running_overflow_keeps_the_dock_slot_grid_without_an_empty_pinned_zone() {
        let dock = Rect::from_min_size(Pos2::new(280.0, 480.0), Vec2::new(300.0, 56.0));
        let divider_x = 410.0;
        let layout = quick_apps_layout(dock, 800.0, 0, 4, divider_x, 40.0, 8.0, true, false);
        assert_eq!(layout.rect.left(), dock.left());
        assert!(layout.pinned_cells.is_empty());
        assert!(layout
            .running_cells
            .iter()
            .all(|cell| cell.size() == Vec2::splat(40.0)));
        assert_eq!(layout.running_cells[0].left(), divider_x + 8.5);
        assert_eq!(
            layout.running_cells[1].left() - layout.running_cells[0].left(),
            48.0
        );
        assert_eq!(layout.divider.unwrap().0.x, divider_x);
    }

    #[test]
    fn grid_reorder_keeps_pages_independent() {
        let grid = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 300.0));
        let apps: Vec<_> = (0..26)
            .map(|index| launcher::Item {
                app: crate::collectors::apps::App {
                    id: format!("app-{index}"),
                    name: format!("App {index}"),
                    icon: None,
                    windows: Vec::new(),
                    active: false,
                    pinned: false,
                },
                path: Default::default(),
                keywords: String::new(),
                categories: String::new(),
                desktop_ids: Vec::new(),
                image: None,
                order: None,
            })
            .collect();
        let mut pages: Vec<Vec<LauncherCell>> = vec![
            (0..24).map(LauncherCell::App).collect(),
            (24..26).map(LauncherCell::App).collect(),
        ];
        let target = grid_slot_at(Pos2::new(50.0, 150.0), grid, &pages[1], 8, 24).unwrap();
        assert_eq!(target, 0);
        pages = preview_main_pages(&pages, &apps, "app-2", Some((1, target)));
        assert_eq!(pages[0].len(), 23);
        assert!(matches!(pages[1][0], LauncherCell::App(2)));
        assert!(matches!(pages[1][1], LauncherCell::App(24)));

        let full = vec![
            (0..24).map(LauncherCell::App).collect(),
            (24..26).map(LauncherCell::App).collect(),
        ];
        let result = preview_main_pages(&full, &apps, "app-24", Some((0, 0)));
        assert_eq!(result[0].len(), 24);
        assert_eq!(result[1].len(), 1);
        assert!(matches!(result[2][0], LauncherCell::App(23)));

        let mut prefs = LauncherConfig::default();
        prefs.item_pages = vec![
            (0..23)
                .map(|index| format!("app-{index}"))
                .map(|id| format!("app:{id}"))
                .collect(),
            vec!["app:app-24".into()],
        ];
        let all: Vec<_> = (0..26).map(LauncherCell::App).collect();
        let restored = main_cell_pages(&all, &apps, &[], &prefs);
        assert_eq!(restored[0].len(), 23);
        assert!(matches!(restored[1][0], LauncherCell::App(24)));
        assert!(matches!(restored[1][1], LauncherCell::App(23)));
        assert!(matches!(restored[1][2], LauncherCell::App(25)));
    }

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
                                false,
                                Palette::for_appearance(&Appearance::default(), 1.0),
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
        let (status_tx, _) = std::sync::mpsc::sync_channel(128);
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
        let (status_tx, _) = std::sync::mpsc::sync_channel(128);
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
        let (status_tx, _) = std::sync::mpsc::sync_channel(128);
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
            let (status_tx, status_rx) = std::sync::mpsc::sync_channel(128);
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
            let (status_tx, _) = std::sync::mpsc::sync_channel(128);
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
