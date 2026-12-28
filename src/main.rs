// Sin consola en release; en debug se mantiene para ver errores.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod collector;
mod config;
mod metrics;
mod widget;

use eframe::egui::{self, WindowLevel};

use config::{Config, Level, Paths, State};

fn main() -> eframe::Result {
    let paths = Paths::new();
    let (config, warning) = Config::load(&paths.config);
    let state = State::load(&paths.state);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Resource Monitor")
            .with_inner_size([widget::WIDTH, widget::INITIAL_HEIGHT])
            .with_position(state.position.unwrap_or(widget::DEFAULT_POSITION))
            .with_decorations(false)
            .with_transparent(true)
            .with_has_shadow(false)
            .with_resizable(false)
            .with_taskbar(false)
            .with_window_level(match config.level {
                Level::Top => WindowLevel::AlwaysOnTop,
                Level::Normal => WindowLevel::Normal,
                Level::Bottom => WindowLevel::AlwaysOnBottom,
            }),
        ..Default::default()
    };

    eframe::run_native(
        "resource-monitor",
        options,
        Box::new(|cc| {
            let ctx = cc.egui_ctx.clone();
            // Solo se redibuja cuando hay datos nuevos (o interacción).
            let metrics = collector::spawn(&config, move || ctx.request_repaint())?;
            Ok(Box::new(widget::Widget::new(
                metrics, config, paths, state, warning,
            )))
        }),
    )
}
