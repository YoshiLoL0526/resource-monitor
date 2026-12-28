//! Une todo: ventana del widget, bandeja, ajustes y recarga de la configuración.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use eframe::egui::{
    self, PointerButton, Sense, Ui, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::collector::{self, Shared};
use crate::config::{Config, Level, Paths, State, Theme};
use crate::fonts;
use crate::look::{Accent, Look};
use crate::metrics::Metrics;
use crate::peek::{self, Peek};
use crate::settings::{self, Request, Settings};
use crate::tray::{self, Action, AppMenu, Tray};
use crate::widget;
use crate::win::{
    CursorWatch, Dock, Instance, Signal, Window, accent_palette, beside, mouse_button_down,
};

const DEFAULT_POSITION: [i32; 2] = [40, 40];
/// Distancia a un borde, en puntos, a la que se pega el widget al soltarlo.
const SNAP_DISTANCE: f32 = 32.0;
/// Cada cuánto se mira si `config.toml` ha cambiado.
const CONFIG_CHECK: Duration = Duration::from_secs(1);
/// Segundos que tarda el panel en salir de su borde o esconderse.
const SLIDE_TIME: f32 = 0.18;

pub struct App {
    metrics: Shared,
    collector: Sender<Config>,
    window: Window,
    menu: AppMenu,
    /// Se pidió el menú con el clic derecho.
    menu_requested: bool,
    tray: Option<Tray>,
    /// Órdenes de la bandeja y de otros procesos.
    actions: Receiver<Action>,
    visible: bool,
    cursor: CursorWatch,
    peek: Peek,
    /// Lo último pedido a la ventana.
    level: Level,
    passthrough: bool,
    accent: Option<Accent>,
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
    /// Lo último escrito en `state.toml`.
    saved_state: State,
    last_position: Option<[i32; 2]>,
    dragging: bool,
    /// Disposición con la que se dio tamaño a la ventana por última vez.
    arranged_horizontal: bool,
    settings: Option<Settings>,
    /// Dónde se abrió la ventana de ajustes, en puntos.
    settings_position: Option<egui::Pos2>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn egui_theme(theme: Theme) -> egui::ThemePreference {
    match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Dark => egui::ThemePreference::Dark,
        Theme::Light => egui::ThemePreference::Light,
    }
}

fn read_accent() -> Option<Accent> {
    accent_palette().and_then(|p| Accent::from_palette(&p))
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
        state: State,
        config: Config,
        config_error: Option<String>,
        open_settings: bool,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let ctx = &cc.egui_ctx;
        ctx.set_theme(egui_theme(config.theme));
        fonts::install(ctx);
        // El tamaño se cambia en los ajustes; Ctrl y + lo descuadraría.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);

        let RawWindowHandle::Win32(handle) = cc.window_handle()?.as_raw() else {
            return Err("se esperaba una ventana de Windows".into());
        };
        let window = Window(handle.hwnd.get() as _);
        window.remove_system_frame();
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
        let menu = AppMenu::new(ctx, tx.clone())?;
        menu.update(true, state.compact);
        let (tray, warning) = match Tray::new(ctx, &menu, tx) {
            Ok(tray) => (Some(tray), None),
            Err(e) => (None, Some(format!("Sin icono en la bandeja: {e}"))),
        };
        // Solo se redibuja cuando hay datos nuevos (o interacción).
        let repaint = ctx.clone();
        let repaint_peek = ctx.clone();
        let cursor = CursorWatch::new(move || repaint_peek.request_repaint())?;
        let (metrics, collector) = collector::spawn(&config, move || repaint.request_repaint())?;

        Ok(Self {
            metrics,
            collector,
            window,
            menu,
            menu_requested: false,
            tray,
            actions,
            visible: true,
            cursor,
            peek: Peek::default(),
            level: config.level,
            passthrough: false,
            accent: read_accent(),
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
            saved_state: state,
            last_position: None,
            dragging: false,
            arranged_horizontal: false,
            settings: open_settings.then(Settings::new),
            settings_position: None,
        })
    }

    /// Verdadero si el widget debe esconderse cuando no se usa.
    fn hides(&self) -> bool {
        self.config.auto_hide && self.state.dock.is_docked() && !self.dragging
    }

    /// Verdadero si el panel es una barra: al esconderse arriba o abajo. No
    /// cambia durante el arrastre, solo al soltarlo.
    fn horizontal(&self) -> bool {
        self.config.auto_hide && self.state.dock.vertical.is_some()
    }

    /// Escala elegida, reducida si la barra no cabe a lo ancho.
    fn scale(&self, ctx: &egui::Context, metrics: &Metrics) -> f32 {
        let scale = self.config.scale;
        match self.window.work_area() {
            Some(work) if self.horizontal() => {
                let available = (work.right - work.left) as f32 / ctx.pixels_per_point();
                let needed = widget::bar_width(&self.config, metrics, self.state.compact);
                scale.min(available / needed)
            }
            _ => scale,
        }
    }

    /// Decide si el widget está a la vista y devuelve cuánto: de 0 a 1.
    fn update_peek(
        &mut self,
        ctx: &egui::Context,
        area: egui::Rect,
        ready: bool,
        scale: f32,
    ) -> f32 {
        let id = egui::Id::unique("peek");
        let window = self.window.area().filter(|_| self.hides());
        let Some(window) = window else {
            self.cursor.set_zone(None);
            self.peek = Peek::default();
            return ctx.animate_bool_with_time(id, true, 0.0);
        };
        let inside = self.cursor.inside();
        // Hasta la primera lectura no se conoce el tamaño definitivo.
        let wanted = inside || self.settings.is_some() || !ready;
        if mouse_button_down() {
            // Con un botón pulsado se está haciendo otra cosa: ni se abre
            // encima ni se cierra. Se vuelve a mirar al soltarlo.
            self.peek.update(self.peek.is_open(), Instant::now());
            if wanted != self.peek.is_open() {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        } else if let Some(left) = self.peek.update(wanted, Instant::now()) {
            ctx.request_repaint_after(left);
        }
        let open = self.peek.is_open();
        self.cursor.set_zone(Some(if open {
            window
        } else {
            let tab = peek::tab(area, self.state.dock, scale);
            peek::tab_zone(window, tab, ctx.pixels_per_point())
        }));
        let time = if self.config.animations {
            SLIDE_TIME
        } else {
            0.0
        };
        ctx.animate_bool_with_time_and_easing(id, open, time, egui::emath::easing::cubic_out)
    }

    /// Ajusta el nivel de la ventana y si deja pasar los clics.
    fn sync_window(&mut self, ctx: &egui::Context) {
        // Escondido al fondo no habría forma de alcanzarlo.
        let level = if self.hides() {
            Level::Top
        } else {
            self.config.level
        };
        if self.level != level {
            self.level = level;
            let command = ViewportCommand::WindowLevel(window_level(level));
            ctx.send_viewport_cmd_to(ViewportId::ROOT, command);
        } else if level == Level::Top {
            self.window.keep_on_top();
        }
        // Sin bandeja no habría forma de recuperar el ratón, así que se ignora.
        let click_through = self.config.click_through && self.tray.is_some();
        let on = click_through || !self.peek.is_open();
        if self.passthrough != on {
            self.passthrough = on;
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::MousePassthrough(on));
        }
    }

    fn apply(&mut self, ctx: &egui::Context, new: Config) {
        let old = std::mem::replace(&mut self.config, new);
        let _ = self.collector.send(self.config.clone());
        if old.theme != self.config.theme {
            ctx.set_theme(egui_theme(self.config.theme));
        }
    }

    /// Aplica los cambios hechos a mano en `config.toml`.
    fn reload_if_edited(&mut self, ctx: &egui::Context) {
        if self.unsaved || self.config_checked.elapsed() < CONFIG_CHECK {
            return;
        }
        self.config_checked = Instant::now();
        if self.config.accent {
            self.accent = read_accent();
        }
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
        // Que se vea al recuperarlo, aunque después se esconda en su borde.
        self.peek = Peek::default();
        if !visible {
            self.cursor.set_zone(None);
        }
        self.menu.update(visible, self.state.compact);
        if !visible {
            // Con el widget oculto no se dibuja nada, tampoco los ajustes.
            self.close_settings();
        }
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(visible));
    }

    fn toggle_compact(&mut self, ctx: &egui::Context) {
        self.state.compact = !self.state.compact;
        self.menu.update(self.visible, self.state.compact);
        ctx.request_repaint();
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

    /// Dibuja el panel o, si está escondido, la pestaña. Devuelve el tamaño
    /// que necesita el panel.
    fn draw(
        &self,
        ui: &mut Ui,
        area: egui::Rect,
        metrics: &Metrics,
        shown: f32,
        scale: f32,
    ) -> egui::Vec2 {
        let mut look = Look::new(&self.config, ui.ctx().theme(), self.accent);
        look.scale = scale;
        if !self.peek.is_open() {
            // Escondido no se ven: no merece la pena redibujar por ellas.
            look.transition = 0.0;
        }
        let warnings: Vec<&str> = [&self.config_error, &self.warning]
            .into_iter()
            .filter_map(|w| w.as_deref())
            .collect();
        let dock = if self.dragging {
            Dock::default()
        } else {
            self.state.dock
        };
        if shown < 1.0 {
            let tab = peek::tab(area, dock, look.scale);
            // Aparece según se va el panel, desde el mismo borde.
            let offset = peek::hidden_offset(dock, tab.size()) * shown;
            let transform = egui::emath::TSTransform::from_translation(offset);
            ui.with_visual_transform(transform, |ui| {
                let warn = !warnings.is_empty();
                widget::tab(ui, &look, tab, dock, &self.config, metrics, warn);
            });
        }
        let offset = peek::hidden_offset(dock, area.size()) * (1.0 - shown);
        let transform = egui::emath::TSTransform::from_translation(offset);
        ui.with_visual_transform(transform, |ui| {
            widget::background(ui, &look, area, dock);
            let (compact, horizontal) = (self.state.compact, self.horizontal());
            let config = &self.config;
            widget::show(ui, &look, config, metrics, &warnings, compact, horizontal)
        })
        .inner
    }

    /// Pega el widget a los bordes cercanos cuando el usuario lo suelta.
    fn finish_drag(&mut self, ctx: &egui::Context) {
        if !self.dragging {
            return;
        }
        if mouse_button_down() {
            // El arrastre lo lleva Windows y no avisa al terminar.
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        }
        self.dragging = false;
        if let (Some(area), Some(work)) = (self.window.area(), self.window.work_area()) {
            let distance = (SNAP_DISTANCE * ctx.pixels_per_point()) as i32;
            self.state.dock = Dock::near(work, area, distance);
        }
    }

    /// Da a la ventana el tamaño del contenido (en puntos) y la mantiene en
    /// su borde, también si cambian la resolución o la barra de tareas.
    fn arrange(&mut self, ctx: &egui::Context, content: Option<egui::Vec2>) {
        if self.dragging {
            return;
        }
        let (Some(area), Some(work)) = (self.window.area(), self.window.work_area()) else {
            return;
        };
        let current = [area.left, area.top];
        let old = [area.right - area.left, area.bottom - area.top];
        let mut size = old;
        if let Some(content) = content {
            self.state.width = Some(content.x);
            self.state.height = Some(content.y);
            let scale = ctx.pixels_per_point();
            let wanted = [content.x, content.y].map(|v| (v * scale).round() as i32);
            // Un píxel de diferencia es solo redondeo.
            if (0..2).any(|i| (wanted[i] - old[i]).abs() > 1) {
                size = wanted;
            }
        }
        let mut position = self.state.dock.position(work, size, current);
        if self.state.dock.horizontal.is_none() && self.state.dock.vertical.is_some() {
            // Arriba o abajo crece hacia los dos lados: la pestaña no se mueve.
            position[0] += (old[0] - size[0]) / 2;
        }
        // Suelto cerca del borde: que al expandirse no se salga de la pantalla.
        let limits = [(work.left, work.right), (work.top, work.bottom)];
        for (i, (start, end)) in limits.into_iter().enumerate() {
            if size[i] > old[i] {
                position[i] = position[i].min(end - size[i]).max(start);
            }
        }
        if position != current || size != old {
            self.window.set_area(position, size);
            ctx.request_repaint();
        }
        if content.is_some() && self.arranged_horizontal != self.horizontal() {
            self.arranged_horizontal = self.horizontal();
            // Al cambiar de forma podría tapar los ajustes: se recolocan.
            self.settings_position = None;
        }
    }

    /// Guarda el estado cuando la ventana ha dejado de moverse y la rescata
    /// si se quedó sin monitor.
    fn track_position(&mut self) {
        let Some(area) = self.window.area() else {
            return;
        };
        let position = [area.left, area.top];
        if self.last_position.replace(position) != Some(position) || self.dragging {
            return;
        }
        if !self.window.is_on_a_monitor() {
            self.window.move_to(DEFAULT_POSITION);
            return;
        }
        self.state.position = Some(position.map(|v| v as f32));
        if self.state != self.saved_state {
            self.saved_state = self.state;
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
        let temperature = self.metrics.lock().cpu.as_ref().and_then(|c| c.temperature);
        let (request, closed, idle) =
            ctx.show_viewport_immediate(settings_id(), builder, |ui, _| {
                let request = egui::CentralPanel::default()
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .show(ui, |ui| {
                                let error = self.config_error.as_deref();
                                settings.show(
                                    ui,
                                    &mut config,
                                    error,
                                    self.tray.is_some(),
                                    temperature,
                                )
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
            Some(Request::Place(work, dock)) => {
                // Primero al monitor elegido; `arrange` la lleva a su esquina.
                self.window.move_to([work.left, work.top]);
                self.state.dock = dock;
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
        .and_then(|area| Some(beside(widget.work_area()?, area, size)))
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
        if let Some(tray) = &mut self.tray {
            let summary = self.metrics.lock().summary();
            tray.set_tooltip(summary);
        }
        // Aquí y no en `ui`, para que el último fotograma ya esté en pantalla.
        if std::mem::take(&mut self.menu_requested) {
            self.menu.popup(self.window);
        }
        while let Ok(action) = self.actions.try_recv() {
            match action {
                Action::Show => self.set_visible(ctx, true),
                Action::Toggle => self.set_visible(ctx, !self.visible),
                Action::Compact => self.toggle_compact(ctx),
                Action::Settings => self.open_settings(ctx),
                Action::Quit => {
                    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
                }
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.finish_drag(&ctx);
        self.track_position();
        let metrics = self.metrics.lock().clone();

        // Todo el fondo arrastra la ventana, el doble clic la compacta y el
        // clic derecho abre el menú.
        let area = ui.max_rect();
        let id = ui.scope_id().with("background");
        let background = ui.interact(area, id, Sense::click_and_drag());
        if background.drag_started_by(PointerButton::Primary) {
            self.dragging = true;
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            ctx.request_repaint();
        }
        if background.double_clicked() {
            self.toggle_compact(&ctx);
        }
        if background.secondary_clicked() {
            self.menu_requested = true;
            ctx.request_repaint();
        }

        let scale = self.scale(&ctx, &metrics);
        let shown = self.update_peek(&ctx, area, metrics.ready, scale);
        self.sync_window(&ctx);
        let size = self.draw(ui, area, &metrics, shown, scale);
        // Hasta la primera lectura no se sabe el tamaño definitivo.
        self.arrange(&ctx, metrics.ready.then_some(size));

        self.settings_window(&ctx);
    }
}
