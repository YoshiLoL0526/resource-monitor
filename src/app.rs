//! Une todo: ventana del widget, bandeja, ajustes y recarga de la configuración.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, PointerButton, Sense, Ui, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel, vec2,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::collector::{self, Shared};
use crate::config::{Config, Level, Paths, State};
use crate::settings::{self, Request, Settings};
use crate::tray::{self, Action, Tray};
use crate::widget;
use crate::win::{Area, Corner, Instance, Signal, Window, beside, corner_position, work_area_of};

const DEFAULT_POSITION: [i32; 2] = [40, 40];
/// Cada cuánto se mira si `config.toml` ha cambiado.
const CONFIG_CHECK: Duration = Duration::from_secs(1);

pub struct App {
    metrics: Shared,
    collector: Sender<Config>,
    window: Window,
    tray: Option<Tray>,
    /// Órdenes de la bandeja y de otros procesos.
    actions: Receiver<Action>,
    visible: bool,
    icon: Arc<egui::IconData>,

    paths: Paths,
    config: Config,
    /// Error de `config.toml`; desaparece al corregirlo.
    config_error: Option<String>,
    /// Último error de otra operación.
    warning: Option<String>,
    config_time: Option<SystemTime>,
    config_checked: Instant,
    unsaved: bool,

    state: State,
    last_position: Option<[i32; 2]>,
    settings: Option<Settings>,
    /// Dónde se abrió la ventana de ajustes, en puntos.
    settings_position: Option<egui::Pos2>,
    /// Esquina pedida y fotogramas que quedan aplicándola: al pasar a un
    /// monitor con otra escala, el tamaño cambia después de mover la ventana.
    placement: Option<(Area, Corner, u8)>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

pub fn window_level(level: Level) -> WindowLevel {
    match level {
        Level::Top => WindowLevel::AlwaysOnTop,
        Level::Normal => WindowLevel::Normal,
        Level::Bottom => WindowLevel::AlwaysOnBottom,
    }
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        instance: Instance,
        paths: Paths,
        config: Config,
        config_error: Option<String>,
        open_settings: bool,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let ctx = &cc.egui_ctx;
        ctx.set_theme(egui::Theme::Dark);

        let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() else {
            return Err("se esperaba una ventana de Windows".into());
        };
        let window = Window(handle.hwnd.get() as _);
        let state = State::load(&paths.state);
        window.move_to(match state.position {
            Some([x, y]) => [x.round() as i32, y.round() as i32],
            None => DEFAULT_POSITION,
        });

        let (tx, actions) = channel();
        let (signal_tx, signal_ctx) = (tx.clone(), ctx.clone());
        instance.listen(move |signal| {
            let _ = signal_tx.send(match signal {
                Signal::Show => Action::Show,
                Signal::Quit => Action::Quit,
            });
            signal_ctx.request_repaint();
        })?;
        let (tray, warning) = match Tray::new(ctx, tx) {
            Ok(tray) => (Some(tray), None),
            Err(e) => (None, Some(format!("Sin icono en la bandeja: {e}"))),
        };
        // Solo se redibuja cuando hay datos nuevos (o interacción).
        let repaint = ctx.clone();
        let (metrics, collector) = collector::spawn(&config, move || repaint.request_repaint())?;

        let app = Self {
            metrics,
            collector,
            window,
            tray,
            actions,
            visible: true,
            icon: Arc::new(egui::IconData {
                rgba: tray::icon_pixels(),
                width: tray::ICON,
                height: tray::ICON,
            }),
            config_time: modified(&paths.config),
            config_checked: Instant::now(),
            paths,
            config,
            config_error,
            warning,
            unsaved: false,
            state,
            last_position: None,
            settings: open_settings.then(Settings::new),
            settings_position: None,
            placement: None,
        };
        app.apply_click_through(ctx);
        Ok(app)
    }

    /// Sin bandeja no habría forma de recuperar el ratón, así que se ignora.
    fn apply_click_through(&self, ctx: &egui::Context) {
        let on = self.config.click_through && self.tray.is_some();
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::MousePassthrough(on));
    }

    fn apply(&mut self, ctx: &egui::Context, new: Config) {
        let old = std::mem::replace(&mut self.config, new);
        let _ = self.collector.send(self.config.clone());
        if old.level != self.config.level {
            let level = window_level(self.config.level);
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::WindowLevel(level));
        }
        if old.click_through != self.config.click_through {
            self.apply_click_through(ctx);
        }
    }

    /// Aplica los cambios hechos a mano en `config.toml`.
    fn reload_if_edited(&mut self, ctx: &egui::Context) {
        if self.unsaved || self.config_checked.elapsed() < CONFIG_CHECK {
            return;
        }
        self.config_checked = Instant::now();
        let time = modified(&self.paths.config);
        if time.is_some() && time != self.config_time {
            self.config_time = time;
            self.reload(ctx);
        }
    }

    fn reload(&mut self, ctx: &egui::Context) {
        match Config::read(&self.paths.config) {
            Ok(Some(config)) => {
                self.config_error = None;
                if config != self.config {
                    self.apply(ctx, config);
                }
            }
            Ok(None) => {}
            // Se mantiene la última configuración válida.
            Err(message) => self.config_error = Some(message),
        }
    }

    fn save(&mut self) {
        self.unsaved = false;
        self.warning = match self.config.save(&self.paths.config) {
            Ok(()) => None,
            Err(e) => Some(format!("No se pudo guardar config.toml: {e}")),
        };
        self.config_time = modified(&self.paths.config);
    }

    fn set_visible(&mut self, ctx: &egui::Context, visible: bool) {
        self.visible = visible;
        if !visible {
            // Con el widget oculto no se dibuja nada, tampoco los ajustes.
            self.close_settings();
        }
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(visible));
    }

    fn open_settings(&mut self, ctx: &egui::Context) {
        if !self.visible {
            self.set_visible(ctx, true);
        }
        if self.settings.is_some() {
            ctx.send_viewport_cmd_to(settings_id(), ViewportCommand::Focus);
        } else {
            self.settings = Some(Settings::new());
        }
    }

    fn close_settings(&mut self) {
        self.settings = None;
        self.settings_position = None;
        if self.unsaved {
            self.save();
        }
    }

    /// Guarda la posición cuando la ventana ha dejado de moverse y la rescata
    /// si se quedó sin monitor.
    fn track_position(&mut self) {
        if let Some((work, corner, frames)) = self.placement {
            if let Some(area) = self.window.area() {
                self.window.move_to(corner_position(work, area, corner));
            }
            self.placement = (frames > 1).then_some((work, corner, frames - 1));
        }
        let Some(area) = self.window.area() else {
            return;
        };
        let position = [area.left, area.top];
        if self.last_position.replace(position) != Some(position) {
            return;
        }
        if !self.window.is_on_a_monitor() {
            self.window.move_to(DEFAULT_POSITION);
            return;
        }
        let current = Some(position.map(|v| v as f32));
        if self.state.position != current {
            self.state.position = current;
            if let Err(e) = self.state.save(&self.paths.state) {
                self.warning = Some(format!("No se pudo guardar la posición: {e}"));
            }
        }
    }

    fn open_file(&mut self) {
        if let Err(e) = std::process::Command::new("notepad.exe")
            .arg(&self.paths.config)
            .spawn()
        {
            self.warning = Some(format!("No se pudo abrir el editor: {e}"));
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        if ui.button("Configuración").clicked() {
            self.open_settings(ui.ctx());
            ui.close();
        }
        if self.tray.is_some() && ui.button("Ocultar").clicked() {
            self.set_visible(ui.ctx(), false);
            ui.close();
        }
        if ui.button("Salir").clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(mut settings) = self.settings.take() else {
            return;
        };
        // Se calcula una sola vez, al abrir: después el usuario puede moverla.
        let position = *self
            .settings_position
            .get_or_insert_with(|| settings_position(self.window, ctx.pixels_per_point()));
        let builder = ViewportBuilder::default()
            .with_position(position)
            .with_title("Configuración de Resource Monitor")
            .with_icon(self.icon.clone())
            .with_inner_size(settings::SIZE)
            .with_resizable(false)
            .with_maximize_button(false)
            // Si no, el widget "siempre visible" podría taparla.
            .with_window_level(WindowLevel::AlwaysOnTop);
        let mut config = self.config.clone();
        let (request, closed, idle) =
            ctx.show_viewport_immediate(settings_id(), builder, |ui, _| {
                let request = egui::CentralPanel::default()
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .show(ui, |ui| {
                                let error = self.config_error.as_deref();
                                settings.show(ui, &mut config, error, self.tray.is_some())
                            })
                            .inner
                    })
                    .inner;
                ui.input(|i| {
                    (
                        request,
                        i.viewport().close_requested(),
                        !i.pointer.any_down(),
                    )
                })
            });

        if config != self.config {
            self.apply(ctx, config);
            self.unsaved = true;
            ctx.request_repaint_of(ViewportId::ROOT);
        }
        // Al arrastrar un control se guarda una sola vez, al soltarlo.
        if self.unsaved && idle {
            self.save();
        }
        self.settings = Some(settings);
        match request {
            Some(Request::Place(work, corner)) => {
                self.placement = Some((work, corner, 3));
                ctx.request_repaint_of(ViewportId::ROOT);
            }
            Some(Request::OpenFile) => self.open_file(),
            Some(Request::Reset) => match Config::reset(&self.paths.config) {
                Ok(()) => {
                    self.config_time = modified(&self.paths.config);
                    self.reload(ctx);
                }
                Err(e) => self.warning = Some(format!("No se pudo restaurar: {e}")),
            },
            None => {}
        }
        if closed {
            self.close_settings();
        }
    }
}

fn settings_position(widget: Window, scale: f32) -> egui::Pos2 {
    // Bordes y barra de título, que no cuentan en el tamaño interior.
    const FRAME: [f32; 2] = [16.0, 40.0];
    let size = [0, 1].map(|i| ((settings::SIZE[i] + FRAME[i]) * scale) as i32);
    let position = widget
        .area()
        .and_then(|area| Some(beside(work_area_of(area)?, area, size)))
        .unwrap_or(DEFAULT_POSITION);
    egui::pos2(position[0] as f32 / scale, position[1] as f32 / scale)
}

fn settings_id() -> ViewportId {
    ViewportId::from_hash_of("settings")
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    /// Se ejecuta también con el widget oculto.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.reload_if_edited(ctx);
        while let Ok(action) = self.actions.try_recv() {
            match action {
                Action::Show => self.set_visible(ctx, true),
                Action::Toggle => self.set_visible(ctx, !self.visible),
                Action::Settings => self.open_settings(ctx),
                Action::Quit => {
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.track_position();
        let metrics = self.metrics.lock().clone();

        // Todo el fondo arrastra la ventana; el clic derecho abre el menú.
        let area = ui.max_rect();
        widget::background(ui, area, self.config.opacity);
        let id = ui.scope_id().with("background");
        let background = ui.interact(area, id, Sense::click_and_drag());
        if background.drag_started_by(PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        background.context_menu(|ui| self.menu(ui));

        let warnings: Vec<&str> = [&self.config_error, &self.warning]
            .into_iter()
            .filter_map(|w| w.as_deref())
            .collect();
        let height = widget::show(ui, &self.config, &metrics, &warnings);
        // Hasta la primera lectura no se sabe el alto definitivo.
        if metrics.ready && (height - area.height()).abs() > 1.0 {
            let size = vec2(widget::WIDTH, height);
            ui.ctx().send_viewport_cmd(ViewportCommand::InnerSize(size));
        }

        let ctx = ui.ctx().clone();
        self.settings_window(&ctx);
    }
}
