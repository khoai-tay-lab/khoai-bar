use crate::config::{Appearance, Config, Layout};
use eframe::egui::{self, Color32, ViewportClass, ViewportId};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Appearance,
    Layout,
    Behavior,
    System,
}

#[derive(Clone, Copy)]
pub enum Action {
    Save,
    Revert,
    Reset,
    ApplyGtk,
    RemoveGtk,
}

pub struct PanelState {
    pub config: Config,
    pub revision: u64,
    pub open: bool,
    pub actions: Vec<Action>,
    pub status: Option<String>,
    tab: Tab,
}

impl PanelState {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            revision: 0,
            open: false,
            actions: Vec::new(),
            status: None,
            tab: Tab::Appearance,
        }
    }
}

pub fn show(ctx: &egui::Context, state: &Arc<Mutex<PanelState>>, class: ViewportClass) {
    let mut state = state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if ctx.input(|input| input.viewport().close_requested()) {
        state.open = false;
        ctx.request_repaint_of(ViewportId::ROOT);
        return;
    }
    let mut changed = false;
    let panel = |ui: &mut egui::Ui, state: &mut PanelState, changed: &mut bool| {
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Appearance, "Appearance"),
                (Tab::Layout, "Layout"),
                (Tab::Behavior, "Behavior"),
                (Tab::System, "System & Presets"),
            ] {
                ui.selectable_value(&mut state.tab, tab, label);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match state.tab {
            Tab::Appearance => appearance(ui, &mut state.config.appearance, changed),
            Tab::Layout => layout(ui, &mut state.config, changed),
            Tab::Behavior => behavior(ui, &mut state.config, changed),
            Tab::System => system(ui, state, changed),
        });
        if let Some(message) = &state.status {
            ui.separator();
            ui.label(message);
        }
    };
    if class == ViewportClass::Embedded {
        egui::Window::new("Settings").show(ctx, |ui| panel(ui, &mut state, &mut changed));
    } else {
        egui::CentralPanel::default().show(ctx, |ui| panel(ui, &mut state, &mut changed));
    }
    if changed {
        state.revision = state.revision.wrapping_add(1);
        state.status = None;
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    if !state.actions.is_empty() || !state.open {
        ctx.request_repaint_of(ViewportId::ROOT);
    }
}

fn appearance(ui: &mut egui::Ui, appearance: &mut Appearance, changed: &mut bool) {
    ui.heading("Theme preset");
    ui.horizontal(|ui| {
        for (id, label) in [
            ("dark_glass", "Dark Glass"),
            ("light_glass", "Light Glass"),
            ("custom", "Custom"),
        ] {
            if ui
                .selectable_label(appearance.theme_preset == id, label)
                .clicked()
            {
                set_preset(appearance, id);
                *changed = true;
            }
        }
    });
    ui.separator();
    for (label, value) in [
        ("Background", &mut appearance.bg_color),
        ("Text", &mut appearance.text_color),
        ("Accent", &mut appearance.accent_color),
    ] {
        if color_field(ui, label, value) {
            appearance.theme_preset = "custom".into();
            *changed = true;
        }
    }
    ui.separator();
    for (label, value, range) in [
        ("Background opacity", &mut appearance.bg_alpha, 0.05..=1.0),
        ("Border width", &mut appearance.border_width, 0.0..=8.0),
        ("Border opacity", &mut appearance.border_alpha, 0.0..=1.0),
        ("Corner radius", &mut appearance.corner_radius, 0.0..=40.0),
        ("Bar height", &mut appearance.bar_height, 24.0..=100.0),
        ("Bottom margin", &mut appearance.bottom_margin, 0.0..=40.0),
        ("Island gap", &mut appearance.island_gap, 0.0..=60.0),
        ("Edge margin", &mut appearance.edge_margin, 0.0..=60.0),
    ] {
        *changed |= ui
            .add(egui::Slider::new(value, range).text(label))
            .changed();
    }
}

fn set_preset(appearance: &mut Appearance, preset: &str) {
    appearance.theme_preset = preset.into();
    match preset {
        "dark_glass" => {
            appearance.bg_color = "#14141d".into();
            appearance.text_color = "#cdd6f4".into();
            appearance.accent_color = "#b4befe".into();
            appearance.bg_alpha = 0.78;
            appearance.border_width = 1.0;
            appearance.border_alpha = 0.09;
        }
        "light_glass" => {
            appearance.bg_color = "#f4f4f8".into();
            appearance.text_color = "#24243a".into();
            appearance.accent_color = "#7c6af6".into();
            appearance.bg_alpha = 0.88;
        }
        _ => {}
    }
}

fn color_field(ui: &mut egui::Ui, label: &str, hex: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        let mut rgb = parse_rgb(hex).unwrap_or([128, 128, 128]);
        if ui.color_edit_button_srgb(&mut rgb).changed() {
            *hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
            changed = true;
        }
        changed |= ui.text_edit_singleline(hex).changed();
    });
    changed
}

fn parse_rgb(hex: &str) -> Option<[u8; 3]> {
    let hex = hex.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8])
}

fn layout(ui: &mut egui::Ui, config: &mut Config, changed: &mut bool) {
    ui.heading("Modules and slots");
    for (name, label) in [
        ("launcher", "Launcher"),
        ("clock", "Clock"),
        ("system_stats", "System stats"),
        ("media", "Media"),
        ("khoai_fish", "Khoai Fish"),
        ("dock", "App Dock"),
    ] {
        ui.horizontal(|ui| {
            let enabled = match name {
                "launcher" => &mut config.modules.launcher.enabled,
                "clock" => &mut config.modules.clock.enabled,
                "system_stats" => &mut config.modules.system_stats.enabled,
                "media" => &mut config.modules.media.enabled,
                "dock" => &mut config.modules.dock.enabled,
                _ => &mut config.modules.khoai_fish.enabled,
            };
            *changed |= ui.checkbox(enabled, label).changed();
            if name == "dock" {
                ui.label("centered");
            } else {
                let slot = slot_for(&config.layout, name);
                egui::ComboBox::from_id_salt(("slot", name))
                    .selected_text(slot)
                    .show_ui(ui, |ui| {
                        for choice in ["left", "center", "right"] {
                            if ui.selectable_label(slot == choice, choice).clicked() {
                                move_module(&mut config.layout, name, choice);
                                *changed = true;
                            }
                        }
                    });
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label("CPU / RAM island");
        let slot = slot_for(&config.layout, "telemetry");
        egui::ComboBox::from_id_salt(("slot", "telemetry"))
            .selected_text(slot)
            .show_ui(ui, |ui| {
                for choice in ["left", "center", "right"] {
                    if ui.selectable_label(slot == choice, choice).clicked() {
                        move_module(&mut config.layout, "telemetry", choice);
                        *changed = true;
                    }
                }
            });
    });
    ui.separator();
    *changed |= ui
        .checkbox(
            &mut config.modules.settings_button.enabled,
            "Ubuntu Settings button",
        )
        .changed();
    *changed |= ui
        .checkbox(
            &mut config.modules.battery.enabled,
            "Battery in system stats",
        )
        .changed();
    *changed |= ui
        .add(
            egui::Slider::new(&mut config.modules.media.max_title_len, 4..=20)
                .text("Media title length"),
        )
        .changed();
    *changed |= ui
        .add(
            egui::Slider::new(&mut config.modules.dock.icon_size, 16.0..=40.0)
                .text("Dock icon size"),
        )
        .changed();
    ui.horizontal(|ui| {
        ui.label("Khoai Fish command");
        *changed |= ui
            .text_edit_singleline(&mut config.modules.khoai_fish.command)
            .changed();
    });
    ui.separator();
    *changed |= ui
        .checkbox(
            &mut config.modules.system_stats.show_sparkline,
            "CPU sparkline",
        )
        .changed();
    *changed |= ui
        .checkbox(&mut config.modules.system_stats.show_ram_ring, "RAM ring")
        .changed();
}

fn slot_for(layout: &Layout, name: &str) -> &'static str {
    if layout.left.iter().any(|item| item == name) {
        "left"
    } else if layout.center.iter().any(|item| item == name) {
        "center"
    } else if layout.right.iter().any(|item| item == name) {
        "right"
    } else if name == "media" || name == "telemetry" {
        "left"
    } else if name == "dock" {
        "center"
    } else {
        "right"
    }
}

fn move_module(layout: &mut Layout, name: &str, slot: &str) {
    for group in [&mut layout.left, &mut layout.center, &mut layout.right] {
        group.retain(|item| item != name);
    }
    match slot {
        "left" => &mut layout.left,
        "center" => &mut layout.center,
        _ => &mut layout.right,
    }
    .push(name.into());
}

fn behavior(ui: &mut egui::Ui, config: &mut Config, changed: &mut bool) {
    ui.heading("Visibility");
    egui::ComboBox::from_label("Mode")
        .selected_text(&config.behavior.hide_mode)
        .show_ui(ui, |ui| {
            for mode in ["manual", "always", "autohide", "smart"] {
                *changed |= ui
                    .selectable_value(&mut config.behavior.hide_mode, mode.into(), mode)
                    .changed();
            }
        });
    *changed |= ui
        .add(egui::Slider::new(&mut config.behavior.hide_delay_ms, 0..=2000).text("Hide delay ms"))
        .changed();
    *changed |= ui
        .add(
            egui::Slider::new(&mut config.behavior.trigger_height_px, 1..=24)
                .text("Trigger height px"),
        )
        .changed();
    ui.horizontal(|ui| {
        ui.label("Monitor");
        *changed |= ui
            .text_edit_singleline(&mut config.behavior.monitor)
            .changed();
    });
}

fn system(ui: &mut egui::Ui, state: &mut PanelState, changed: &mut bool) {
    ui.heading("GTK theme sync");
    *changed |= ui
        .checkbox(&mut state.config.theme.sync_gtk, "Sync on Save")
        .changed();
    if ui.button("Apply GTK Theme Now").clicked() {
        state.actions.push(Action::ApplyGtk);
    }
    if ui.button("Remove GTK Theme").clicked() {
        state.actions.push(Action::RemoveGtk);
    }
    ui.separator();
    ui.horizontal(|ui| {
        if ui.button("Save").clicked() {
            state.actions.push(Action::Save);
        }
        if ui.button("Revert").clicked() {
            state.actions.push(Action::Revert);
        }
        if ui.button("Reset Defaults").clicked() {
            state.config = Config::default();
            *changed = true;
            state.actions.push(Action::Reset);
        }
    });
    ui.label(
        egui::RichText::new("Save writes config.toml. Revert reloads it from disk.")
            .color(Color32::GRAY),
    );
}
