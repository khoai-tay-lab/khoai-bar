use crate::config::Appearance;
use crate::theme::{
    self,
    palette::{on_accent, Palette},
};
use chrono::{Datelike, Local, NaiveDate};
use eframe::egui::{self, Color32, Rect, Sense, Stroke, Vec2};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MIN_WIDTH: f32 = 300.0;
pub const MAX_WIDTH: f32 = 460.0;
const PANEL_INSET: f32 = theme::PANEL_INSET;
pub const BOTTOM_CLICK_STRIP: f32 = 12.0;
const CALENDAR_SPACING: f32 = 8.0;
const DAY_SIZE: f32 = 36.0;
const CALENDAR_ROWS: usize = 6;
const CALENDAR_GRID_RESERVE: f32 = 24.0;
const SCROLLBAR_RESERVE: f32 = 20.0;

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
    let button = |label| measure(label) + 16.0;
    let calendar = 7.0 * DAY_SIZE + 6.0 * CALENDAR_SPACING + CALENDAR_GRID_RESERVE;
    let timer = ["5", "15", "25", "Pause", "Reset"]
        .iter()
        .map(|label| button(label))
        .sum::<f32>()
        + 4.0 * 8.0;
    let date = Local::now().format("%A, %d %b %Y").to_string();
    let inner_width = calendar.max(timer).max(measure(&date));
    (inner_width + 2.0 * PANEL_INSET + SCROLLBAR_RESERVE)
        .max(theme::POPUP_WIDTH.max(MIN_WIDTH))
        .min(MAX_WIDTH)
        .min((monitor_width - 16.0).max(1.0))
}

pub struct DashboardState {
    pub open: bool,
    pub content_height: f32,
    view_month: NaiveDate,
    preset: Duration,
    remaining: Duration,
    started_at: Option<Instant>,
}

impl DashboardState {
    pub fn new() -> Self {
        let preset = Duration::from_secs(25 * 60);
        let today = Local::now().date_naive();
        Self {
            open: false,
            content_height: 0.0,
            view_month: today.with_day(1).unwrap(),
            preset,
            remaining: preset,
            started_at: None,
        }
    }

    fn remaining(&self) -> Duration {
        self.started_at.map_or(self.remaining, |at| {
            self.remaining.saturating_sub(at.elapsed())
        })
    }

    fn pause(&mut self) {
        self.remaining = self.remaining();
        self.started_at = None;
    }

    fn set_preset(&mut self, minutes: u64) {
        self.preset = Duration::from_secs(minutes * 60);
        self.remaining = self.preset;
        self.started_at = None;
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
) {
    let Some(content_rect) = content_rect(card_rect) else {
        return;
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
            .show(&mut content_ui, |ui| content(ui, &mut state, appearance));
    } else {
        content(&mut content_ui, &mut state, appearance);
    }
    ui.ctx().request_repaint_after(Duration::from_millis(250));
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

fn content(ui: &mut egui::Ui, state: &mut DashboardState, appearance: &Appearance) {
    let palette = Palette::for_appearance(appearance, 1.0);
    let (text, accent, muted) = (palette.text, palette.accent, palette.dim);
    ui.visuals_mut().override_text_color = Some(text);
    ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
    ui.spacing_mut().button_padding = Vec2::new(8.0, 4.0);
    ui.spacing_mut().interact_size.y = theme::CONTROL_HEIGHT;
    ui.style_mut().text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(theme::BODY),
    );
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_fill = palette.track;
    widgets.inactive.weak_bg_fill = palette.track;
    widgets.inactive.bg_stroke = Stroke::NONE;
    widgets.hovered.bg_fill = palette.raised;
    widgets.hovered.weak_bg_fill = palette.raised;
    widgets.hovered.bg_stroke = Stroke::NONE;
    widgets.active.bg_fill = palette.raised;
    widgets.active.weak_bg_fill = palette.raised;
    widgets.active.bg_stroke = Stroke::NONE;
    let now = Local::now();
    ui.label(
        egui::RichText::new(now.format("%H:%M:%S").to_string())
            .size(32.0)
            .strong()
            .color(text),
    );
    ui.label(
        egui::RichText::new(now.format("%A, %d %b %Y").to_string())
            .size(theme::BODY)
            .color(muted),
    );
    ui.add_space(12.0);
    divider(ui, palette.line);
    ui.add_space(10.0);
    calendar(ui, state, accent, text, palette.faint);
    ui.add_space(12.0);
    divider(ui, palette.line);
    ui.add_space(10.0);
    let remaining = state.remaining();
    if remaining.is_zero() && state.started_at.is_some() {
        state.pause();
    }
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("FOCUS TIMER")
                .size(theme::CAPTION)
                .color(muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{:02}:{:02}",
                    remaining.as_secs() / 60,
                    remaining.as_secs() % 60
                ))
                .size(18.0)
                .strong()
                .color(text),
            );
        });
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        for (minutes, label) in [(5, "5"), (15, "15"), (25, "25")] {
            let selected = state.preset == Duration::from_secs(minutes * 60);
            if small_button(ui, label, &palette, selected) {
                state.set_preset(minutes);
            }
        }
        ui.add_space(4.0);
        if small_button(
            ui,
            if state.started_at.is_some() {
                "Pause"
            } else {
                "Start"
            },
            &palette,
            false,
        ) {
            if state.started_at.is_some() {
                state.pause();
            } else {
                if state.remaining.is_zero() {
                    state.remaining = state.preset;
                }
                state.started_at = Some(Instant::now());
            }
        }
        if small_button(ui, "Reset", &palette, false) {
            state.remaining = state.preset;
            state.started_at = None;
        }
    });
}

fn divider(ui: &mut egui::Ui, muted: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0_f32, muted),
    );
}

fn small_button(ui: &mut egui::Ui, label: &str, palette: &Palette, selected: bool) -> bool {
    let color = if selected {
        palette.on_accent
    } else {
        palette.text
    };
    let button = egui::Button::new(egui::RichText::new(label).size(theme::BODY).color(color))
        .min_size(Vec2::new(theme::CONTROL_HEIGHT, theme::CONTROL_HEIGHT))
        .corner_radius(theme::CONTROL_RADIUS)
        .stroke(Stroke::NONE);
    ui.add(if selected {
        button.fill(palette.accent)
    } else {
        button
    })
    .clicked()
}

fn calendar(
    ui: &mut egui::Ui,
    state: &mut DashboardState,
    accent: Color32,
    text: Color32,
    muted: Color32,
) {
    let today = Local::now().date_naive();
    let first = state.view_month;
    let next = first.checked_add_months(chrono::Months::new(1)).unwrap();
    let days = next.pred_opt().unwrap().day();
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new(first.format("%B %Y").to_string())
                .size(theme::HEADER)
                .strong()
                .color(text),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if nav_button(ui, ">", muted) {
                state.view_month = next;
            }
            if nav_button(ui, "<", muted) {
                state.view_month = first.checked_sub_months(chrono::Months::new(1)).unwrap();
            }
        });
    });
    ui.add_space(8.0);
    egui::Grid::new("dashboard-calendar")
        .spacing([CALENDAR_SPACING, 4.0])
        .show(ui, |ui| {
            for day in ["M", "T", "W", "T", "F", "S", "S"] {
                let (cell, _) = ui.allocate_exact_size(Vec2::splat(DAY_SIZE), Sense::hover());
                ui.painter().text(
                    cell.center(),
                    egui::Align2::CENTER_CENTER,
                    day,
                    egui::FontId::proportional(theme::CAPTION),
                    muted,
                );
            }
            ui.end_row();
            let offset = first.weekday().num_days_from_monday() as i32;
            for cell in 0..CALENDAR_ROWS * 7 {
                let day = cell as i32 - offset + 1;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(DAY_SIZE), Sense::hover());
                if (1..=days as i32).contains(&day) {
                    let is_today = first.year() == today.year()
                        && first.month() == today.month()
                        && day as u32 == today.day();
                    if is_today {
                        ui.painter()
                            .rect_filled(rect.shrink(2.0), (DAY_SIZE - 4.0) / 2.0, accent);
                    }
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        day.to_string(),
                        egui::FontId::proportional(theme::BODY),
                        if is_today { on_accent(accent) } else { text },
                    );
                }
                if cell % 7 == 6 {
                    ui.end_row();
                }
            }
        });
}

fn nav_button(ui: &mut egui::Ui, label: &str, color: Color32) -> bool {
    ui.add_sized(
        [28.0, 28.0],
        egui::Button::new(egui::RichText::new(label).size(15.0).color(color))
            .corner_radius(theme::CONTROL_RADIUS)
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE),
    )
    .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Pos2;

    #[test]
    fn card_width_remains_bounded_by_monitor() {
        let context = egui::Context::default();
        context.begin_pass(egui::RawInput::default());
        egui::CentralPanel::default().show(&context, |ui| {
            let width = card_width(ui, 1920.0);
            assert!((MIN_WIDTH..=MAX_WIDTH).contains(&width));
            assert!(card_width(ui, 310.0) <= 310.0);
            let grid = egui::Grid::new("width-check")
                .spacing([CALENDAR_SPACING, 4.0])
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
        state.lock().unwrap().view_month = NaiveDate::from_ymd_opt(2027, 5, 1).unwrap();
        let card = Rect::from_min_size(Pos2::new(500.0, 300.0), Vec2::new(420.0, 600.0));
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
        assert!(output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(label) if
                label.galley.text() == "Reset"
                    && shape.clip_rect.contains_rect(label.visual_bounding_rect()))
        }));
        assert!(!output.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if
                text.galley.text() == "Dashboard" || text.galley.text() == "NOW PLAYING")
        }));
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
