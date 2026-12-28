// Sin consola en release; en debug se mantiene para ver errores.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod collector;
mod config;
mod fonts;
mod look;
mod metrics;
mod peek;
mod settings;
mod tray;
mod widget;
mod win;

use std::time::Duration;

use eframe::egui;

use config::{Config, Paths, State};
use win::{Instance, Signal};

fn main() -> eframe::Result {
    let paths = Paths::new();
    let has_arg = |name| std::env::args().any(|a| a == name);
    // `--quit` cierra el widget abierto; lo usa el instalador.
    if has_arg("--quit") {
        let closed = win::quit_running(&paths.config, Duration::from_secs(5));
        std::process::exit(if closed { 0 } else { 1 });
    }
    let Some(instance) = Instance::acquire(&paths.config) else {
        // Ya está abierto: quizá oculto, así que se muestra.
        Signal::Show.send(&paths.config);
        return Ok(());
    };
    let (config, config_error) = Config::load(&paths.config);
    let state = State::load(&paths.state);
    // `--settings` abre también la ventana de ajustes.
    let open_settings = has_arg("--settings");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Resource Monitor")
            .with_inner_size(widget::initial_size(&state, config.scale))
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
                instance,
                paths,
                state,
                config,
                config_error,
                open_settings,
            )?))
        }),
    )
}
