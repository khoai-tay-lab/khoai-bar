use crate::collectors::{media, power, status, system};
use crate::theme::{self, palette::Palette};
use crate::ui::dashboard;
use egui::{self, Align2, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::sync::mpsc::Sender;

pub fn height(id: &str) -> f32 {
    let content = match id {
        "system_stats" => 206.0,
        "media" => 130.0,
        _ => 164.0,
    };
    content + 2.0 * theme::PANEL_INSET + dashboard::BOTTOM_CLICK_STRIP
}

pub struct Data<'a> {
    pub status: &'a status::Snapshot,
    pub battery: Option<&'a power::Snapshot>,
    pub media: Option<&'a media::Snapshot>,
    pub system: &'a system::Snapshot,
    pub status_commands: &'a Sender<status::Request>,
    pub media_commands: &'a Sender<media::Command>,
}

pub fn show(
    ui: &mut egui::Ui,
    id: &str,
    card: Rect,
    width: f32,
    p: Palette,
    data: Data<'_>,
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
    let content_height = height(id) - 2.0 * theme::PANEL_INSET - dashboard::BOTTOM_CLICK_STRIP;
    let paint = |ui: &mut egui::Ui| {
        let (_, r) = ui.allocate_space(Vec2::new((width - 32.0).max(1.0), content_height));
        match id {
            "system_stats" => quick(ui, r, p, &data),
            "media" => media_card(ui, r, p, &data),
            _ => telemetry(ui, r, p, data.system),
        }
    };
    // Only constrained monitors scroll; opening animation reveals clipped content.
    if card.height() + 0.5 < height(id) && interactive {
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(clip.height())
            .show(&mut child, paint);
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
        ui.spacing_mut().slider_width = (audio.width() - 136.0).max(20.0);
        let slider = ui.put(
            Rect::from_min_max(button.right_top() + Vec2::new(10.0, 0.0), audio.max),
            egui::Slider::new(&mut value, 0.0..=150.0).suffix("%"),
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
    let battery = data
        .battery
        .map(|b| {
            format!(
                "Battery  {:.0}%  ·  {}",
                b.percentage,
                if b.charging { "Charging" } else { "On battery" }
            )
        })
        .unwrap_or_else(|| "No battery present".into());
    let summary = row(r, 170.0, 36.0);
    ui.painter().rect_filled(summary, 14.0, p.card);
    label(
        ui,
        summary.shrink2(Vec2::new(12.0, 0.0)),
        &battery,
        theme::BODY,
        p.dim,
    );
}

fn media_card(ui: &mut egui::Ui, r: Rect, p: Palette, data: &Data<'_>) {
    let Some(track) = data.media else {
        label(
            ui,
            row(r, 0.0, 22.0),
            "No media playing",
            theme::BODY,
            p.dim,
        );
        return;
    };
    label(
        ui,
        row(r, 0.0, 22.0),
        if track.title.is_empty() {
            "Unknown track"
        } else {
            &track.title
        },
        theme::HEADER,
        p.text,
    );
    label(ui, row(r, 22.0, 18.0), &track.artist, theme::CAPTION, p.dim);
    if let (Some(position), Some(length)) = (track.position_us, track.length_us) {
        let key = ui.id().with(("seek", &track.player, &track.track_id));
        let mut seconds = ui
            .data(|d| d.get_temp::<f64>(key))
            .unwrap_or(position as f64 / 1_000_000.0);
        ui.spacing_mut().slider_width = (r.width() - 75.0).max(20.0);
        ui.add_enabled_ui(track.can_seek && track.track_id.is_some(), |ui| {
            let response = ui.put(
                row(r, 52.0, 38.0),
                egui::Slider::new(&mut seconds, 0.0..=length as f64 / 1_000_000.0).suffix(" s"),
            );
            if response.dragged() {
                ui.data_mut(|d| d.insert_temp(key, seconds));
            }
            if response.drag_stopped() || (response.changed() && !response.dragged()) {
                if let Some(track_id) = &track.track_id {
                    let _ = data.media_commands.send(media::Command::SetPosition {
                        player: track.player.clone(),
                        track_id: track_id.clone(),
                        position_us: (seconds * 1_000_000.0) as i64,
                    });
                }
                ui.data_mut(|d| d.remove::<f64>(key));
            }
        });
    } else {
        label(
            ui,
            row(r, 52.0, 38.0),
            "Live playback",
            theme::CAPTION,
            p.dim,
        );
    }
    let playing = track.status == media::PlaybackStatus::Playing;
    let controls = [
        ("Previous", media::Command::Previous),
        (
            if playing { "Pause" } else { "Play" },
            media::Command::PlayPause,
        ),
        ("Next", media::Command::Next),
    ];
    let w = (r.width() - 16.0) / 3.0;
    for (i, (title, command)) in controls.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            r.min + Vec2::new(i as f32 * (w + 8.0), 100.0),
            Vec2::new(w, 30.0),
        );
        if ui.put(rect, egui::Button::new(title)).clicked() {
            match command {
                media::Command::Previous => media::previous(data.media_commands),
                media::Command::PlayPause => media::play_pause(data.media_commands),
                media::Command::Next => media::next(data.media_commands),
                media::Command::SetPosition { .. } => unreachable!(),
            }
        }
    }
}

fn telemetry(ui: &mut egui::Ui, r: Rect, p: Palette, stats: &system::Snapshot) {
    label(ui, row(r, 0.0, 24.0), "CPU", theme::HEADER, p.text);
    number(
        ui,
        row(r, 0.0, 24.0),
        &format!("{:3.0}%", stats.cpu_percent),
        p.text,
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
    label(ui, row(r, 124.0, 22.0), "RAM", theme::BODY, p.text);
    number(
        ui,
        row(r, 124.0, 22.0),
        &format!(
            "{:5.1} / {:5.1} GB",
            stats.ram_used_bytes as f64 / 1e9,
            stats.ram_total_bytes as f64 / 1e9
        ),
        p.dim,
    );
    let bar = row(r, 154.0, 10.0);
    ui.painter().rect_filled(bar, 5.0, p.track);
    let fraction = if stats.ram_total_bytes == 0 {
        0.0
    } else {
        stats.ram_used_bytes as f32 / stats.ram_total_bytes as f32
    }
    .clamp(0.0, 1.0);
    ui.painter().rect_filled(
        Rect::from_min_size(bar.min, Vec2::new(bar.width() * fraction, bar.height())),
        5.0,
        p.accent,
    );
}

fn number(ui: &egui::Ui, r: Rect, value: &str, color: egui::Color32) {
    // Fixed cells remain tabular even when the Vietnamese fallback is proportional.
    for (i, ch) in value.chars().rev().enumerate() {
        ui.painter().text(
            Pos2::new(r.right() - 4.0 - i as f32 * 8.0, r.center().y),
            Align2::CENTER_CENTER,
            ch,
            FontId::monospace(theme::BODY),
            color,
        );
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
                            media: Some(&track()),
                            system: &system::Snapshot::default(),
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
    fn expanded_buttons_dispatch_once_on_release() {
        for id in ["media", "system_stats"] {
            let ctx = egui::Context::default();
            let (status_tx, status_rx) = std::sync::mpsc::channel();
            let (media_tx, media_rx) = std::sync::mpsc::channel();
            let card = Rect::from_min_size(Pos2::new(20.0, 20.0), Vec2::new(384.0, height(id)));
            let pos = card.min + Vec2::new(50.0, if id == "media" { 131.0 } else { 90.0 });
            let mut status = status::Snapshot::default();
            status.wifi.available = true;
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
                                    media: Some(&track()),
                                    system: &system::Snapshot::default(),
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
                assert!(matches!(media_rx.try_recv(), Ok(media::Command::Previous)));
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
}
