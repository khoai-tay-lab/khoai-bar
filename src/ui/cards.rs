use crate::collectors::{media, power, status, system};
use crate::theme::{self, palette::Palette};
use crate::ui::dashboard;
use egui::{self, Align2, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::sync::mpsc::Sender;

pub fn height(id: &str) -> f32 {
    let content = match id {
        "system_stats" | "telemetry" => 206.0,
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
    let content_height = if id == "media" {
        media_content_height(data.media.len(), data.media_selected.is_none())
    } else {
        height(id) - 2.0 * theme::PANEL_INSET - dashboard::BOTTOM_CLICK_STRIP
    };
    let allow_outer_scroll = id != "media" || data.media_selected.is_some();
    let mut paint = |ui: &mut egui::Ui| {
        let (_, r) = ui.allocate_space(Vec2::new((width - 32.0).max(1.0), content_height));
        match id {
            "system_stats" => quick(ui, r, p, &data),
            "media" => media_card(ui, r, p, &mut data),
            _ => telemetry(ui, r, p, &mut data),
        }
    };
    // Only constrained monitors scroll; opening animation reveals clipped content.
    if card.height() + 0.5
        < content_height + 2.0 * theme::PANEL_INSET + dashboard::BOTTOM_CLICK_STRIP
        && interactive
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

fn tile(
    ui: &mut egui::Ui,
    r: Rect,
    title: &str,
    subtitle: &str,
    active: bool,
    available: bool,
    p: Palette,
) -> bool {
    let response = ui.interact(
        r,
        ui.id().with(title),
        if available {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if active {
        p.accent
    } else if response.hovered() {
        p.raised
    } else {
        p.track
    };
    ui.painter().rect_filled(r, 17.0, fill);
    let text = if active { p.on_accent } else { p.text };
    let inner = r.shrink2(Vec2::new(12.0, 8.0));
    label(ui, row(inner, 0.0, 22.0), title, theme::BODY, text);
    label(
        ui,
        row(inner, 24.0, 18.0),
        subtitle,
        theme::CAPTION,
        if active { text } else { p.dim },
    );
    available && response.clicked()
}

fn quick(ui: &mut egui::Ui, r: Rect, p: Palette, data: &Data<'_>) {
    label(
        ui,
        row(r, 0.0, 36.0),
        "Quick Settings",
        theme::HEADER,
        p.text,
    );
    let w = (r.width() - 8.0) / 2.0;
    let wifi = &data.status.wifi;
    let subtitle = if !wifi.available {
        "Unavailable"
    } else if wifi.connected {
        &wifi.ssid
    } else if wifi.enabled {
        "Not connected"
    } else {
        "Off"
    };
    if tile(
        ui,
        Rect::from_min_size(r.min + Vec2::new(0.0, 48.0), Vec2::new(w, 62.0)),
        "Wi-Fi",
        subtitle,
        wifi.enabled,
        wifi.available,
        p,
    ) {
        let _ = data
            .status_commands
            .send(status::Request::SetWifi(!wifi.enabled));
    }
    let bt = &data.status.bluetooth;
    if tile(
        ui,
        Rect::from_min_size(r.min + Vec2::new(w + 8.0, 48.0), Vec2::new(w, 62.0)),
        "Bluetooth",
        bt.device
            .as_deref()
            .unwrap_or(if bt.enabled { "On" } else { "Off" }),
        bt.enabled,
        true,
        p,
    ) {
        let _ = data
            .status_commands
            .send(status::Request::ToggleBluetooth(bt.enabled));
    }
    let volume = &data.status.volume;
    let audio = row(r, 122.0, 38.0);
    let button = Rect::from_min_size(audio.min, Vec2::new(66.0, 38.0));
    ui.add_enabled_ui(volume.available, |ui| {
        if ui
            .put(
                button,
                egui::Button::new(
                    egui::RichText::new(if volume.muted { "Unmute" } else { "Mute" })
                        .color(if volume.muted { p.on_accent } else { p.text }),
                )
                .fill(if volume.muted { p.accent } else { p.track }),
            )
            .clicked()
        {
            let _ = data.status_commands.send(status::Request::ToggleMute);
        }
        let key = ui.id().with("volume-drag");
        let mut value = ui
            .data(|d| d.get_temp::<f32>(key))
            .unwrap_or(volume.percent as f32);
        let percent_width = percentage_width(ui, theme::BODY, p.text);
        let percent_rect = Rect::from_min_size(
            Pos2::new(audio.right() - percent_width, audio.top()),
            Vec2::new(percent_width, audio.height()),
        );
        let slider_rect = Rect::from_min_max(
            button.right_top() + Vec2::new(10.0, 0.0),
            Pos2::new(percent_rect.left() - 8.0, audio.bottom()),
        );
        ui.spacing_mut().slider_width = slider_rect.width().max(20.0);
        let slider = ui.put(
            slider_rect,
            egui::Slider::new(&mut value, 0.0..=150.0).show_value(false),
        );
        percentage(
            ui,
            percent_rect,
            &format!("{:.0}%", value),
            theme::BODY,
            p.text,
            false,
        );
        if slider.dragged() {
            ui.data_mut(|d| d.insert_temp(key, value));
        }
        if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
            let _ = data
                .status_commands
                .send(status::Request::SetVolume(value.round() as u8));
            ui.data_mut(|d| d.remove::<f32>(key));
        }
    });
    let summary = row(r, 170.0, 36.0);
    ui.painter().rect_filled(summary, 14.0, p.card);
    let inner = summary.shrink2(Vec2::new(12.0, 0.0));
    if let Some(battery) = data.battery {
        label(
            ui,
            inner,
            if battery.charging {
                "Battery · Charging"
            } else {
                "Battery · On battery"
            },
            theme::BODY,
            p.dim,
        );
        percentage(
            ui,
            inner,
            &format!("{:.0}%", battery.percentage),
            theme::BODY,
            p.text,
            true,
        );
    } else {
        label(ui, inner, "No battery present", theme::BODY, p.dim);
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
                        },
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
                        },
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
                            },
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
                    if id == "media" { 139.0 } else { 90.0 },
                );
            let mut status = status::Snapshot::default();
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
                            },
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
