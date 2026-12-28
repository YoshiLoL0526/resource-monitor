// Sin consola en release; en debug se mantiene para ver errores.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod collector;
mod config;
mod metrics;
mod settings;
mod tray;
mod widget;
mod win;

use eframe::egui;

use config::{Config, Paths};

fn main() -> eframe::Result {
    let paths = Paths::new();
    if !win::is_first_instance(&paths.config) {
        return Ok(());
    }
    let (config, config_error) = Config::load(&paths.config);
    // `--settings` abre también la ventana de ajustes.
    let open_settings = std::env::args().any(|a| a == "--settings");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Resource Monitor")
            .with_inner_size([widget::WIDTH, widget::INITIAL_HEIGHT])
            .with_decorations(false)
            .with_transparent(true)
            .with_has_shadow(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_window_level(app::window_level(config.level)),
        ..Default::default()
    };

    eframe::run_native(
        "resource-monitor",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(
                cc,
                paths,
                config,
                config_error,
                open_settings,
            )?))
        }),
    )
}
