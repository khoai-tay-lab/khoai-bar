mod collectors;
mod config;
mod platform;
mod theme;
mod ui;

use crate::config::ConfigStore;
use crate::platform::x11::X11Platform;
use std::error::Error;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;

fn main() -> Result<(), Box<dyn Error>> {
    let reset_ui = std::env::args()
        .skip(1)
        .try_fold(false, |_reset, argument| {
            if argument == "--reset-ui" {
                Ok(true)
            } else {
                Err(format!("unknown argument: {argument}"))
            }
        })?;
    let config = ConfigStore::open(reset_ui)?;
    let platform = X11Platform::connect(&config.current.behavior.monitor)?;
    let monitor = platform.monitor;
    let height = ui::bar::window_height(&config.current);
    let refresh_interval = Arc::new(AtomicU64::new(
        config.current.modules.system_stats.refresh_interval_ms,
    ));
    let process_view_active = Arc::new(AtomicBool::new(false));
    let stats_receiver = collectors::system::spawn(
        Arc::clone(&refresh_interval),
        Arc::clone(&process_view_active),
    );
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("khoai-bar")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_window_type(eframe::egui::X11WindowType::Dock)
            .with_inner_size([monitor.width as f32, height])
            .with_position([
                monitor.x as f32,
                monitor.y as f32 + monitor.height as f32 - height,
            ]),
        ..Default::default()
    };
    eframe::run_native(
        "khoai-bar",
        options,
        Box::new(move |context| {
            ui::configure_fonts(&context.egui_ctx);
            Ok(Box::new(ui::bar::BarApp::new(
                config,
                platform,
                stats_receiver,
                refresh_interval,
                process_view_active,
                context.egui_ctx.clone(),
            )))
        }),
    )?;
    Ok(())
}
