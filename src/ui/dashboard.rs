use crate::collectors::world_clocks::Clock;
use crate::config::Appearance;
use crate::theme::{
    self,
    palette::{on_accent, Palette},
};
use crate::ui::icons::{self, Glyph};
use chrono::{Datelike, Local, NaiveDate};
use eframe::egui::{self, Color32, Rect, Sense, Vec2};
use std::sync::{Arc, Mutex};

pub const MIN_WIDTH: f32 = 300.0;
pub const MAX_WIDTH: f32 = 460.0;
const PANEL_INSET: f32 = theme::PANEL_INSET;
pub const BOTTOM_CLICK_STRIP: f32 = 12.0;
const CALENDAR_SPACING: f32 = 8.0;
const DAY_SIZE: f32 = 32.0;
const CALENDAR_ROWS: usize = 6;
const CALENDAR_GRID_RESERVE: f32 = 24.0;
const SCROLLBAR_RESERVE: f32 = 20.0;
const TODAY_INDIGO: Color32 = Color32::from_rgb(0x43, 0x50, 0x80);
const SUBCARD_FILL: Color32 = Color32::from_rgb(0x20, 0x25, 0x32);
const SUBCARD_HOVER_FILL: Color32 = Color32::from_rgb(0x29, 0x2f, 0x3e);

pub fn card_width(ui: &egui::Ui, monitor_width: f32) -> f32 {
    let measure = |label: &str| {
        ui.painter()
            .layout_no_wrap(
                label.to_owned(),
                egui::FontId::proportional(theme::BODY),
                Color32::WHITE,
            )
            .size()
            .x
    };
    let calendar = 7.0 * DAY_SIZE + 6.0 * CALENDAR_SPACING + CALENDAR_GRID_RESERVE;
    let date = Local::now().format("%B %-d %Y").to_string();
    let inner_width = calendar.max(measure(&date));
    (inner_width + 2.0 * PANEL_INSET + SCROLLBAR_RESERVE)
        .max(theme::POPUP_WIDTH.max(MIN_WIDTH))
        .min(MAX_WIDTH)
        .min((monitor_width - 16.0).max(1.0))
}

pub struct DashboardState {
    pub open: bool,
    pub content_height: f32,
    pub world_clocks: Vec<Clock>,
    view_month: NaiveDate,
}

impl DashboardState {
    pub fn new() -> Self {
        Self {
            open: false,
            content_height: 0.0,
            world_clocks: Vec::new(),
            view_month: Self::local_month(),
        }
    }

    fn local_month() -> NaiveDate {
        Local::now().date_naive().with_day(1).unwrap()
    }

    pub fn reset_view_month(&mut self) {
        self.view_month = Self::local_month();
    }
}

pub fn measure_height(
    ui: &mut egui::Ui,
    state: &Arc<Mutex<DashboardState>>,
    appearance: &Appearance,
    card_width: f32,
) -> f32 {
    let width = (card_width - 2.0 * PANEL_INSET).max(1.0);
    let rect = Rect::from_min_size(ui.min_rect().min, Vec2::new(width, ui.max_rect().height()));
    let mut measure_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("dashboard-measure")
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    measure_ui.set_invisible();
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    content(&mut measure_ui, &mut state, appearance);
    let height = measure_ui.min_rect().height() + 2.0 * PANEL_INSET + BOTTOM_CLICK_STRIP;
    state.content_height = height;
    height
}

pub fn show(
    ui: &mut egui::Ui,
    state: &Arc<Mutex<DashboardState>>,
    appearance: &Appearance,
    card_rect: Rect,
    allow_scroll: bool,
) -> bool {
    let Some(content_rect) = content_rect(card_rect) else {
        return false;
    };
    let height = content_rect.height();
    let mut content_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("dashboard-card-content")
            .max_rect(content_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    content_ui.set_clip_rect(content_rect.intersect(ui.clip_rect()));
    content_ui.set_opacity(1.0);
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if allow_scroll {
        egui::ScrollArea::vertical()
            .max_height(height)
            .min_scrolled_height(1.0)
            .show(&mut content_ui, |ui| content(ui, &mut state, appearance))
            .inner
    } else {
        content(&mut content_ui, &mut state, appearance)
    }
}

pub fn content_rect(card_rect: Rect) -> Option<Rect> {
    let width = card_rect.width() - 2.0 * PANEL_INSET;
    let height = card_rect.height() - 2.0 * PANEL_INSET - BOTTOM_CLICK_STRIP;
    (width > 0.0 && height > 0.0).then(|| {
        Rect::from_min_size(
            card_rect.min + Vec2::splat(PANEL_INSET),
            Vec2::new(width, height),
        )
    })
}

pub fn bottom_click_rect(card_rect: Rect) -> Rect {
    Rect::from_min_max(
        egui::Pos2::new(card_rect.left(), card_rect.bottom() - BOTTOM_CLICK_STRIP),
        card_rect.max,
    )
}

fn content(ui: &mut egui::Ui, state: &mut DashboardState, appearance: &Appearance) -> bool {
    let palette = Palette::for_appearance(appearance, 1.0);
    let (text, muted) = (palette.text, palette.dim);
    ui.visuals_mut().override_text_color = Some(text);
    ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
    ui.spacing_mut().button_padding = Vec2::new(8.0, 4.0);
    ui.spacing_mut().interact_size.y = theme::CONTROL_HEIGHT;
    ui.style_mut().text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(theme::BODY),
    );
    let now = Local::now();
    let (header, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
    ui.painter().text(
        header.left_center(),
        egui::Align2::LEFT_CENTER,
        now.format("%A").to_string(),
        egui::FontId::proportional(theme::BODY),
        muted,
    );
    ui.painter().text(
        header.right_center() - Vec2::new(2.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        now.format("%H:%M").to_string(),
        egui::FontId::proportional(14.0),
        muted,
    );
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.label(
        egui::RichText::new(now.format("%B %-d %Y").to_string())
            .size(22.0)
            .color(text),
    );
    ui.spacing_mut().item_spacing.y = 4.0;
    ui.add_space(12.0);
    calendar(ui, state, text, palette.faint);
    ui.add_space(16.0);
    subcard(ui, SUBCARD_FILL, 64.0, false, |ui| {
        ui.label(egui::RichText::new("Today").size(theme::BODY).color(text));
        ui.add_space(3.0);
        ui.label(
            egui::RichText::new("No Events")
                .size(theme::BODY)
                .italics()
                .color(muted),
        );
    });
    ui.add_space(10.0);

    let clicked = if state.world_clocks.is_empty() {
        subcard(ui, SUBCARD_FILL, 64.0, true, |ui| {
            ui.painter().text(
                ui.max_rect().center(),
                egui::Align2::CENTER_CENTER,
                "Add world clocks...",
                egui::FontId::proportional(theme::BODY),
                text,
            );
        })
    } else {
        let height = 44.0 + 26.0 * state.world_clocks.len() as f32;
        subcard(ui, SUBCARD_FILL, height, true, |ui| {
            let bounds = ui.max_rect();
            ui.painter().text(
                bounds.left_top() + Vec2::new(0.0, 9.0),
                egui::Align2::LEFT_CENTER,
                "World Clocks",
                egui::FontId::proportional(theme::BODY),
                muted,
            );
            for (index, clock) in state.world_clocks.iter().enumerate() {
                let row = Rect::from_min_size(
                    bounds.left_top() + Vec2::new(0.0, 24.0 + index as f32 * 26.0),
                    Vec2::new(bounds.width(), 26.0),
                );
                let right = format!("{}  {}", clock.time, clock.offset);
                let font = egui::FontId::proportional(theme::BODY);
                let right_width = ui
                    .painter()
                    .layout_no_wrap(right.clone(), font.clone(), text)
                    .size()
                    .x;
                let city_clip = Rect::from_min_max(
                    row.min,
                    egui::Pos2::new(
                        (row.right() - right_width - 8.0).max(row.left()),
                        row.bottom(),
                    ),
                );
                ui.painter().with_clip_rect(city_clip).text(
                    row.left_center(),
                    egui::Align2::LEFT_CENTER,
                    &clock.city,
                    font.clone(),
                    text,
                );
                ui.painter().text(
                    row.right_center(),
                    egui::Align2::RIGHT_CENTER,
                    right,
                    font,
                    text,
                );
            }
        })
    };
    ui.add_space(4.0);
    clicked
}

fn subcard(
    ui: &mut egui::Ui,
    fill: Color32,
    height: f32,
    clickable: bool,
    contents: impl FnOnce(&mut egui::Ui),
) -> bool {
    let width = ui
        .available_width()
        .min((ui.clip_rect().right() - ui.cursor().left()).max(0.0));
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(width, height),
        if clickable {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if clickable && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().rect_filled(
        rect,
        10.0,
        if clickable && response.hovered() {
            SUBCARD_HOVER_FILL
        } else {
            fill
        },
    );
    let inner = rect.shrink2(Vec2::new(12.0, 10.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    contents(&mut child);
    response.clicked()
}

fn calendar(ui: &mut egui::Ui, state: &mut DashboardState, text: Color32, muted: Color32) {
    let today = Local::now().date_naive();
    let first = state.view_month;
    let next = first.checked_add_months(chrono::Months::new(1)).unwrap();
    let (nav, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::hover());
    let left = Rect::from_min_size(nav.left_top(), Vec2::splat(32.0));
    let right = Rect::from_min_size(
        egui::Pos2::new(nav.right() - 32.0, nav.top()),
        Vec2::splat(32.0),
    );
    if nav_button(ui, left, Glyph::ChevronLeft, muted) {
        state.view_month = first.checked_sub_months(chrono::Months::new(1)).unwrap();
    }
    if nav_button(ui, right, Glyph::Chevron, muted) {
        state.view_month = next;
    }
    let label = if first.year() == today.year() {
        first.format("%B").to_string()
    } else {
        first.format("%B %Y").to_string()
    };
    ui.painter().text(
        nav.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(theme::HEADER),
        text,
    );
    ui.add_space(8.0);
    let available = ui.available_width();
    let spacing = CALENDAR_SPACING.min(available / 13.0);
    let day_size = DAY_SIZE.min(((available - 6.0 * spacing) / 7.0).max(0.0));
    let grid_width = 7.0 * day_size + 6.0 * spacing;
    let grid_height = 7.0 * day_size + 6.0 * 2.0;
    let (outer, _) = ui.allocate_exact_size(Vec2::new(available, grid_height), Sense::hover());
    let grid_rect = Rect::from_min_size(
        egui::Pos2::new(outer.left() + (available - grid_width) / 2.0, outer.top()),
        Vec2::new(grid_width, grid_height),
    );
    let mut grid_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(grid_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    egui::Grid::new("dashboard-calendar")
        .spacing([spacing, 2.0])
        .min_col_width(day_size)
        .min_row_height(day_size)
        .show(&mut grid_ui, |ui| {
            for day in ["S", "M", "T", "W", "T", "F", "S"] {
                let (cell, _) = ui.allocate_exact_size(Vec2::splat(day_size), Sense::hover());
                ui.painter().text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    day,
                    egui::FontId::proportional(theme::CAPTION),
                    muted,
                );
            }
            ui.end_row();
            let start = calendar_start(first);
            for cell in 0..CALENDAR_ROWS * 7 {
                let date = start + chrono::Duration::days(cell as i64);
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(day_size), Sense::hover());
                let is_today = date == today;
                if is_today {
                    ui.painter()
                        .circle_filled(rect.center(), day_size / 2.0, TODAY_INDIGO);
                }
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    date.day().to_string(),
                    egui::FontId::proportional(theme::BODY),
                    if is_today {
                        on_accent(TODAY_INDIGO)
                    } else if date.month() == first.month() {
                        text
                    } else {
                        muted
                    },
                );
                if cell % 7 == 6 {
                    ui.end_row();
                }
            }
        });
}

fn calendar_start(first: NaiveDate) -> NaiveDate {
    first - chrono::Duration::days(first.weekday().num_days_from_sunday() as i64)
}

fn nav_button(ui: &mut egui::Ui, rect: Rect, glyph: Glyph, color: Color32) -> bool {
    let response = ui.interact(
        rect,
        ui.id()
            .with(("calendar-nav", matches!(glyph, Glyph::ChevronLeft))),
        Sense::click(),
    );
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 8.0, Color32::from_white_alpha(16));
    }
    icons::paint(ui.painter(), glyph, rect.center(), 16.0, color);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Pos2;

    #[test]
    fn calendar_starts_on_sunday_and_fills_adjacent_months() {
        let january = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let start = calendar_start(january);
        assert_eq!(start, NaiveDate::from_ymd_opt(2026, 12, 27).unwrap());
        assert_eq!(start + chrono::Duration::days(5), january);
        assert_eq!(
            start + chrono::Duration::days(41),
            NaiveDate::from_ymd_opt(2027, 2, 6).unwrap()
        );
    }

    #[test]
    fn reopening_uses_current_local_month() {
        let mut state = DashboardState::new();
        state.view_month = state
            .view_month
            .checked_sub_months(chrono::Months::new(1))
            .unwrap();
        state.reset_view_month();
        assert_eq!(state.view_month, DashboardState::local_month());
    }

    #[test]
    fn card_width_remains_bounded_by_monitor() {
        let context = egui::Context::default();
        context.begin_pass(egui::RawInput::default());
        egui::CentralPanel::default().show(&context, |ui| {
            let width = card_width(ui, 1920.0);
            assert!((MIN_WIDTH..=MAX_WIDTH).contains(&width));
            assert!(card_width(ui, 310.0) <= 310.0);
            let grid = egui::Grid::new("width-check")
                .spacing([CALENDAR_SPACING, 2.0])
                .show(ui, |ui| {
                    for _ in 0..7 {
                        ui.allocate_exact_size(Vec2::splat(DAY_SIZE), Sense::hover());
                    }
                    ui.end_row();
                });
            assert!(
                grid.response.rect.width() + 2.0 * PANEL_INSET + SCROLLBAR_RESERVE <= width,
                "grid width {} exceeds card width {}",
                grid.response.rect.width(),
                width
            );
        });
        let _ = context.end_pass();
    }

    #[test]
    fn expanded_card_content_has_visible_text_shapes() {
        let context = egui::Context::default();
        let state = Arc::new(Mutex::new(DashboardState::new()));
        {
            let mut state = state.lock().unwrap();
            state.view_month = NaiveDate::from_ymd_opt(2027, 5, 1).unwrap();
            state.world_clocks.push(Clock {
                city: "Al Ghardaqah".into(),
                time: "17:42".into(),
                offset: "-5".into(),
            });
        }
        let card = Rect::from_min_size(Pos2::new(500.0, 300.0), Vec2::new(384.0, 600.0));
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
            ..Default::default()
        };
        let _ = context.run(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.painter()
                    .rect_filled(card, 18.0, Color32::from_rgb(12, 34, 56));
                show(ui, &state, &Appearance::default(), card, false);
            });
        });
        let output = context.run(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.painter()
                    .rect_filled(card, 18.0, Color32::from_rgb(12, 34, 56));
                show(ui, &state, &Appearance::default(), card, false);
            });
        });
        let background = output
            .shapes
            .iter()
            .position(|shape| matches!(&shape.shape, egui::Shape::Rect(rect) if rect.rect == card));
        let clock = output.shapes.iter().position(|shape| {
            if let egui::Shape::Text(text) = &shape.shape {
                text.galley.text().contains(':')
                    && text.opacity_factor == 1.0
                    && text.visual_bounding_rect().intersects(shape.clip_rect)
                    && shape.clip_rect.intersects(card.shrink(PANEL_INSET))
            } else {
                false
            }
        });
        assert!(background.is_some_and(|background| clock.is_some_and(|clock| clock > background)));
        let inner = content_rect(card).unwrap();
        let subcards: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == SUBCARD_FILL => Some(rect.rect),
                _ => None,
            })
            .collect();
        assert_eq!(subcards.len(), 2);
        assert!(subcards.iter().all(|rect| {
            rect.left() >= inner.left()
                && rect.right() <= inner.right()
                && (rect.left() - card.left() - (card.right() - rect.right())).abs() <= 0.5
        }));
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(label) if
                label.galley.text() == "17:42  -5"
                    && shape.clip_rect.contains_rect(label.visual_bounding_rect())
                    && subcards[1].contains_rect(label.visual_bounding_rect()))
        }));
        assert!(!output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if
                text.galley.text() == "Focus Timer" || text.galley.text() == "Reset")
        }));
        let weekdays: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(label) if label.galley.text() == "S" => {
                    Some(label.visual_bounding_rect().center().x)
                }
                _ => None,
            })
            .collect();
        assert_eq!(weekdays.len(), 2);
        let grid_center = (weekdays[0] + weekdays[1]) / 2.0;
        assert!(
            (grid_center - inner.center().x).abs() <= 1.0,
            "grid center {grid_center}, inner center {}, weekdays {weekdays:?}",
            inner.center().x
        );
    }

    #[test]
    fn card_height_comes_from_content() {
        let context = egui::Context::default();
        let state = Arc::new(Mutex::new(DashboardState::new()));
        let mut height = 0.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 76.0))),
            ..Default::default()
        };
        let _ = context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                height = measure_height(ui, &state, &Appearance::default(), 340.0);
            });
        });
        assert!(height > 300.0 && height < 600.0, "card height was {height}");
        assert_eq!(state.lock().unwrap().content_height, height);
    }

    #[test]
    fn calendar_height_is_stable_across_four_five_and_six_week_months() {
        let state = Arc::new(Mutex::new(DashboardState::new()));
        let mut heights = Vec::new();
        for (year, month) in [(2021, 2), (2027, 4), (2027, 5), (2028, 1)] {
            state.lock().unwrap().view_month = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
            let context = egui::Context::default();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
                ..Default::default()
            };
            let mut height = 0.0;
            let _ = context.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    height = measure_height(ui, &state, &Appearance::default(), 420.0);
                });
            });
            heights.push(height);
        }
        assert!(heights[0] > 400.0);
        assert!(
            heights.iter().all(|height| *height == heights[0]),
            "{heights:?}"
        );
    }

    #[test]
    fn content_clip_stays_inside_card_during_expansion() {
        let anchor = Rect::from_min_size(Pos2::new(400.0, 800.0), Vec2::new(150.0, 56.0));
        for height in [56.0, 60.0, 100.0, 480.0] {
            let card = Rect::from_min_size(
                Pos2::new(300.0, anchor.bottom() - height),
                Vec2::new(250.0, height),
            );
            if let Some(inner) = content_rect(card) {
                assert!(card.contains_rect(inner));
                assert!(inner.bottom() <= card.bottom() - BOTTOM_CLICK_STRIP);
            }
            let strip = bottom_click_rect(card);
            assert_eq!(strip.width(), card.width());
            assert_eq!(strip.height(), BOTTOM_CLICK_STRIP);
            assert_eq!(strip.bottom(), card.bottom());
        }
        assert!(content_rect(Rect::from_min_size(anchor.min, Vec2::new(150.0, 40.0))).is_none());
    }
}
