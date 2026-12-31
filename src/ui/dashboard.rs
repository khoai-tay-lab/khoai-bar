use crate::collectors::media::{self, Command, PlaybackStatus, Snapshot};
use crate::config::Appearance;
use chrono::{Datelike, Local, NaiveDate};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const WIDTH: f32 = 340.0;
pub const MIN_WIDTH: f32 = 300.0;
pub const MAX_WIDTH: f32 = 360.0;
pub const HEIGHT: f32 = 600.0;
const PANEL_INSET: f32 = 16.0;

pub fn card_width(monitor_width: f32) -> f32 {
    WIDTH
        .clamp(MIN_WIDTH, MAX_WIDTH)
        .min((monitor_width - 16.0).max(1.0))
}

pub struct DashboardState {
    pub open: bool,
    pub content_height: f32,
    pub media: Option<Snapshot>,
    pub commands: Sender<Command>,
    preset: Duration,
    remaining: Duration,
    started_at: Option<Instant>,
}

impl DashboardState {
    pub fn new(commands: Sender<Command>) -> Self {
        let preset = Duration::from_secs(25 * 60);
        Self {
            open: false,
            content_height: HEIGHT,
            media: None,
            commands,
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

pub fn show(
    ctx: &egui::Context,
    state: &Arc<Mutex<DashboardState>>,
    appearance: &Appearance,
    card_rect: Rect,
    bar_height: f32,
) {
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let text = color(&appearance.text_color, Color32::from_rgb(205, 214, 244));
    let accent = color(&appearance.accent_color, Color32::from_rgb(180, 190, 254));
    let content = |ui: &mut egui::Ui, state: &mut DashboardState| {
        ui.visuals_mut().override_text_color = Some(text);
        ui.heading("Dashboard");
        ui.add_space(6.0);
        ui.separator();
        ui.label(egui::RichText::new("NOW PLAYING").small().color(accent));
        if let Some(track) = &state.media {
            if track.title.is_empty() && track.status == PlaybackStatus::Stopped {
                ui.label("No media playing");
            } else {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(if track.title.is_empty() {
                            "Untitled track"
                        } else {
                            &track.title
                        })
                        .strong(),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(if track.artist.is_empty() {
                        "Unknown artist"
                    } else {
                        &track.artist
                    })
                    .truncate(),
                );
                ui.horizontal(|ui| {
                    if icon_button(ui, Icon::Previous, text) {
                        media::previous(&state.commands);
                    }
                    let icon = if track.status == PlaybackStatus::Playing {
                        Icon::Pause
                    } else {
                        Icon::Play
                    };
                    if icon_button(ui, icon, accent) {
                        media::play_pause(&state.commands);
                    }
                    if icon_button(ui, Icon::Next, text) {
                        media::next(&state.commands);
                    }
                });
            }
        } else {
            ui.label("No media playing");
        }
        ui.add_space(10.0);
        ui.separator();
        ui.label(egui::RichText::new("FOCUS TIMER").small().color(accent));
        let remaining = state.remaining();
        if remaining.is_zero() && state.started_at.is_some() {
            state.pause();
        }
        ui.label(
            egui::RichText::new(format!(
                "{:02}:{:02}",
                remaining.as_secs() / 60,
                remaining.as_secs() % 60
            ))
            .size(30.0)
            .strong(),
        );
        ui.horizontal(|ui| {
            for (minutes, label) in [(5, "5 min"), (15, "15 min"), (25, "Focus 25")] {
                if ui.button(label).clicked() {
                    state.set_preset(minutes);
                }
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button(if state.started_at.is_some() {
                    "Pause"
                } else {
                    "Start"
                })
                .clicked()
            {
                if state.started_at.is_some() {
                    state.pause();
                } else {
                    if state.remaining.is_zero() {
                        state.remaining = state.preset;
                    }
                    state.started_at = Some(Instant::now());
                }
            }
            if ui.button("Reset").clicked() {
                state.remaining = state.preset;
                state.started_at = None;
            }
        });
        ui.add_space(10.0);
        ui.separator();
        calendar(ui, accent, text);
    };
    let scroll = egui::Area::new(egui::Id::new("dashboard-card-content"))
        .fixed_pos(card_rect.min + Vec2::splat(PANEL_INSET))
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.set_width((card_rect.width() - 2.0 * PANEL_INSET).max(1.0));
            egui::ScrollArea::vertical()
                .max_height((card_rect.height() - bar_height - 2.0 * PANEL_INSET).max(1.0))
                .min_scrolled_height(1.0)
                .show(ui, |ui| content(ui, &mut state))
        })
        .inner;
    let needed_height = (scroll.content_size.y + bar_height + 2.0 * PANEL_INSET).max(HEIGHT);
    if (state.content_height - needed_height).abs() > 1.0 {
        state.content_height = needed_height;
        ctx.request_repaint();
    }
    if state.started_at.is_some() {
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

pub enum Icon {
    Play,
    Pause,
    Previous,
    Next,
}

pub fn icon_button(ui: &mut egui::Ui, icon: Icon, color: Color32) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 8.0, color.gamma_multiply(0.15));
    }
    paint_icon(painter, rect, icon, color);
    response.clicked()
}

pub fn paint_icon(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let triangle = |left: f32, reverse: bool| {
        let points = if reverse {
            vec![
                Pos2::new(left + 8.0, c.y - 6.0),
                Pos2::new(left, c.y),
                Pos2::new(left + 8.0, c.y + 6.0),
            ]
        } else {
            vec![
                Pos2::new(left, c.y - 6.0),
                Pos2::new(left + 8.0, c.y),
                Pos2::new(left, c.y + 6.0),
            ]
        };
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    };
    match icon {
        Icon::Play => triangle(c.x - 4.0, false),
        Icon::Pause => {
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(c.x - 5.0, c.y - 6.0), Vec2::new(3.0, 12.0)),
                1.0,
                color,
            );
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(c.x + 2.0, c.y - 6.0), Vec2::new(3.0, 12.0)),
                1.0,
                color,
            );
        }
        Icon::Previous => {
            triangle(c.x - 6.0, true);
            painter.line_segment(
                [
                    Pos2::new(c.x + 5.0, c.y - 6.0),
                    Pos2::new(c.x + 5.0, c.y + 6.0),
                ],
                Stroke::new(2.0_f32, color),
            );
        }
        Icon::Next => {
            triangle(c.x - 2.0, false);
            painter.line_segment(
                [
                    Pos2::new(c.x - 5.0, c.y - 6.0),
                    Pos2::new(c.x - 5.0, c.y + 6.0),
                ],
                Stroke::new(2.0_f32, color),
            );
        }
    }
}

fn calendar(ui: &mut egui::Ui, accent: Color32, text: Color32) {
    let today = Local::now().date_naive();
    let first = NaiveDate::from_ymd_opt(today.year(), today.month(), 1).unwrap();
    let next = first.checked_add_months(chrono::Months::new(1)).unwrap();
    let days = next.pred_opt().unwrap().day();
    ui.label(egui::RichText::new(format!("{} {}", today.format("%B"), today.year())).strong());
    egui::Grid::new("dashboard-calendar")
        .spacing([14.0, 5.0])
        .show(ui, |ui| {
            for day in ["M", "T", "W", "T", "F", "S", "S"] {
                ui.label(egui::RichText::new(day).color(accent));
            }
            ui.end_row();
            let offset = first.weekday().num_days_from_monday();
            for cell in 0..(offset + days).div_ceil(7) * 7 {
                let day = cell as i32 - offset as i32 + 1;
                if day < 1 || day > days as i32 {
                    ui.label(" ");
                } else {
                    let rich = egui::RichText::new(format!("{day:2}")).color(
                        if day as u32 == today.day() {
                            bg_for(accent)
                        } else {
                            text
                        },
                    );
                    ui.label(if day as u32 == today.day() {
                        rich.background_color(accent)
                    } else {
                        rich
                    });
                }
                if cell % 7 == 6 {
                    ui.end_row();
                }
            }
        });
}

fn bg_for(accent: Color32) -> Color32 {
    if accent.r() as u16 + accent.g() as u16 + accent.b() as u16 > 380 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

fn color(hex: &str, fallback: Color32) -> Color32 {
    let Some(hex) = hex.strip_prefix('#') else {
        return fallback;
    };
    if hex.len() != 6 {
        return fallback;
    }
    u32::from_str_radix(hex, 16)
        .map(|rgb| Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
        .unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_width_remains_bounded_by_monitor() {
        assert_eq!(card_width(1920.0), WIDTH);
        assert!(card_width(310.0) <= 310.0);
        assert!(card_width(1920.0) <= MAX_WIDTH);
    }
}
