//! Contenido de la ventana de ajustes. Modifica una copia de la configuración;
//! aplicarla y guardarla es cosa de `app`.

use eframe::egui::{self, Color32, ComboBox, DragValue, Slider, SliderClamping, Ui, vec2};

use crate::autostart;
use crate::collector::{disk, network};
use crate::config::{Config, Level, Metric, Theme};
use crate::win::{Area, Dock, Horizontal, Monitor, Vertical, monitors};

pub const SIZE: [f32; 2] = [380.0, 740.0];

/// Lo que se pide a `app` además de los cambios en la configuración.
pub enum Request {
    Place(Area, Dock),
    OpenFile,
    Reset,
}

pub struct Settings {
    interfaces: Vec<String>,
    drives: Vec<String>,
    monitors: Vec<Monitor>,
    monitor: usize,
    autostart: bool,
    autostart_error: Option<String>,
}

impl Settings {
    pub fn new() -> Self {
        Self {
            interfaces: network::interfaces(),
            drives: disk::drives(),
            monitors: monitors(),
            monitor: 0,
            autostart: autostart::is_enabled(),
            autostart_error: None,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        config: &mut Config,
        config_error: Option<&str>,
        has_tray: bool,
        cpu_temperature: Option<f32>,
    ) -> Option<Request> {
        let mut request = None;
        ui.spacing_mut().item_spacing.y = 7.0;
        let gray = if ui.visuals().dark_mode { 200 } else { 50 };
        ui.visuals_mut().widgets.noninteractive.fg_stroke.color = Color32::from_gray(gray);
        let warning = if ui.visuals().dark_mode {
            Color32::from_rgb(255, 180, 90)
        } else {
            Color32::from_rgb(160, 85, 0)
        };

        if let Some(error) = config_error {
            ui.colored_label(warning, error);
            ui.label("Corrige el archivo o vuelve a los valores por defecto.");
            ui.horizontal(|ui| {
                if ui.button("Abrir config.toml").clicked() {
                    request = Some(Request::OpenFile);
                }
                if ui
                    .button("Restaurar valores")
                    .on_hover_text("El archivo actual se copia a config.toml.bak")
                    .clicked()
                {
                    request = Some(Request::Reset);
                }
            });
            return request;
        }

        ui.heading("Métricas");
        metric_list(ui, &mut config.metrics);

        ui.add_space(6.0);
        ui.heading("Aspecto y comportamiento");
        egui::Grid::new("options")
            .num_columns(2)
            .spacing(vec2(16.0, 8.0))
            .show(ui, |ui| {
                ui.label("Intervalo");
                let mut seconds = config.interval().as_secs_f32();
                let slider = Slider::new(&mut seconds, 0.25..=10.0)
                    .clamping(SliderClamping::Edits)
                    .max_decimals(2)
                    .suffix(" s");
                if ui.add(slider).changed() {
                    // Pasos de un cuarto de segundo.
                    config.interval_ms = (seconds * 4.0).round() as u64 * 250;
                }
                ui.end_row();

                ui.label("Opacidad");
                let mut percent = (config.opacity * 100.0).round();
                let slider = Slider::new(&mut percent, 10.0..=100.0)
                    .clamping(SliderClamping::Edits)
                    .max_decimals(0)
                    .suffix(" %");
                if ui.add(slider).changed() {
                    config.opacity = percent.round() / 100.0;
                }
                ui.end_row();

                ui.label("Tema");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut config.theme, Theme::System, "Sistema");
                    ui.selectable_value(&mut config.theme, Theme::Dark, "Oscuro");
                    ui.selectable_value(&mut config.theme, Theme::Light, "Claro");
                });
                ui.end_row();

                ui.checkbox(&mut config.animations, "Animaciones");
                ui.checkbox(&mut config.accent, "Color de Windows")
                    .on_hover_text("CPU, RAM y GPU con el color de acento del sistema");
                ui.end_row();

                ui.label("Tamaño");
                ComboBox::from_id_salt("scale")
                    .selected_text(format!("{:.0} %", config.scale * 100.0))
                    .show_ui(ui, |ui| {
                        for percent in [80, 90, 100, 110, 125, 150, 175, 200] {
                            let scale = percent as f32 / 100.0;
                            let name = format!("{percent} %");
                            ui.selectable_value(&mut config.scale, scale, name);
                        }
                    });
                ui.end_row();

                ui.label("Ventana");
                ComboBox::from_id_salt("level")
                    .selected_text(level_name(config.level))
                    .show_ui(ui, |ui| {
                        for level in [Level::Top, Level::Normal, Level::Bottom] {
                            ui.selectable_value(&mut config.level, level, level_name(level));
                        }
                    });
                ui.end_row();

                ui.label("Red");
                let all = "Todos los adaptadores";
                let current = match config.network.interface.as_str() {
                    "" => all,
                    name => name,
                }
                .to_owned();
                ComboBox::from_id_salt("network")
                    .selected_text(current)
                    .truncate()
                    .show_ui(ui, |ui| {
                        let selected = &mut config.network.interface;
                        ui.selectable_value(selected, String::new(), all);
                        for name in &self.interfaces {
                            ui.selectable_value(selected, name.clone(), name);
                        }
                    });
                ui.end_row();

                ui.label("Unidades");
                ui.horizontal_wrapped(|ui| drive_list(ui, &self.drives, &mut config.disk.drives));
                ui.end_row();

                ui.label("Temp. de CPU");
                match cpu_temperature {
                    Some(t) => ui.label(format!("{t:.0} °C (LibreHardwareMonitor)")),
                    None => ui.label("Necesita LibreHardwareMonitor").on_hover_text(
                        "Windows no ofrece este dato. Abre LibreHardwareMonitor y activa \
                         Options > Remote Web Server > Run.",
                    ),
                };
                ui.end_row();

                ui.checkbox(&mut config.alerts.enabled, "Alertas");
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(config.alerts.enabled, |ui| {
                        limit(ui, &mut config.alerts.usage, 50..=100, " %");
                        ui.label("de uso o");
                        limit(ui, &mut config.alerts.temperature, 40..=110, " °C");
                    });
                });
                ui.end_row();
            });

        ui.checkbox(&mut config.auto_hide, "Esconder al pegarlo a un borde")
            .on_hover_text(
                "Solo queda una pestaña: lleva el cursor hasta ella para ver el widget. \
                 Arriba y abajo se convierte en una barra horizontal. \
                 Mientras esta ventana esté abierta no se esconde.",
            );

        ui.add_enabled(
            has_tray,
            egui::Checkbox::new(&mut config.click_through, "Dejar pasar los clics"),
        )
        .on_hover_text("Se desactiva desde el icono de la bandeja, en Configuración");

        if ui
            .checkbox(&mut self.autostart, "Iniciar con Windows")
            .changed()
        {
            self.autostart_error = autostart::set(self.autostart).err().map(|e| e.to_string());
            self.autostart = autostart::is_enabled();
        }
        if let Some(error) = &self.autostart_error {
            ui.colored_label(warning, error);
        }

        ui.add_space(6.0);
        ui.heading("Pegar a una esquina");
        ui.label("También se pega al soltarlo cerca de un borde.");
        if self.monitors.len() > 1 {
            ComboBox::from_id_salt("monitor")
                .selected_text(monitor_name(&self.monitors, self.monitor))
                .show_ui(ui, |ui| {
                    for i in 0..self.monitors.len() {
                        ui.selectable_value(&mut self.monitor, i, monitor_name(&self.monitors, i));
                    }
                });
        }
        if let Some(monitor) = self.monitors.get(self.monitor) {
            egui::Grid::new("corners").num_columns(2).show(ui, |ui| {
                let mut corner = |ui: &mut Ui, name: &str, x, y| {
                    let button = egui::Button::new(name).min_size(vec2(150.0, 0.0));
                    let dock = Dock::corner(x, y);
                    if ui.add(button).clicked() {
                        request = Some(Request::Place(monitor.work, dock));
                    }
                };
                corner(ui, "Arriba a la izquierda", Horizontal::Left, Vertical::Top);
                corner(ui, "Arriba a la derecha", Horizontal::Right, Vertical::Top);
                ui.end_row();
                corner(
                    ui,
                    "Abajo a la izquierda",
                    Horizontal::Left,
                    Vertical::Bottom,
                );
                corner(
                    ui,
                    "Abajo a la derecha",
                    Horizontal::Right,
                    Vertical::Bottom,
                );
                ui.end_row();
            });
        }

        ui.add_space(6.0);
        if ui.button("Abrir config.toml").clicked() {
            request = Some(Request::OpenFile);
        }
        request
    }
}

/// Número editable. Un valor del archivo fuera del rango se respeta.
fn limit(ui: &mut Ui, value: &mut u8, range: std::ops::RangeInclusive<u8>, suffix: &str) {
    let drag = DragValue::new(value)
        .range(range)
        .clamp_existing_to_range(false)
        .suffix(suffix);
    ui.add(drag)
        .on_hover_text("Arrastra o haz clic para escribir");
}

fn metric_name(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "CPU",
        Metric::Ram => "RAM",
        Metric::Gpu => "GPU",
        Metric::Network => "Red",
        Metric::Disk => "Disco",
    }
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Top => "Siempre visible",
        Level::Normal => "Normal",
        Level::Bottom => "Al fondo",
    }
}

fn monitor_name(monitors: &[Monitor], i: usize) -> String {
    let m = &monitors[i];
    let primary = if m.primary { ", principal" } else { "" };
    format!("Monitor {} ({}×{}{primary})", i + 1, m.width, m.height)
}

/// Primero las visibles, en su orden; después las ocultas.
fn metric_list(ui: &mut Ui, metrics: &mut Vec<Metric>) {
    let hidden = Metric::ALL.into_iter().filter(|m| !metrics.contains(m));
    let rows: Vec<Metric> = metrics.iter().copied().chain(hidden).collect();
    let visible = metrics.len();
    egui::Grid::new("metrics").num_columns(3).show(ui, |ui| {
        for (i, metric) in rows.into_iter().enumerate() {
            let mut shown = i < visible;
            if ui.checkbox(&mut shown, metric_name(metric)).changed() {
                if shown {
                    metrics.push(metric);
                } else {
                    metrics.retain(|m| *m != metric);
                }
            }
            let up = ui.add_enabled(i > 0 && i < visible, egui::Button::new("Subir").small());
            if up.clicked() {
                metrics.swap(i, i - 1);
            }
            let down = ui.add_enabled(i + 1 < visible, egui::Button::new("Bajar").small());
            if down.clicked() {
                metrics.swap(i, i + 1);
            }
            ui.end_row();
        }
    });
}

/// Una lista vacía significa "todas las unidades".
fn drive_list(ui: &mut Ui, available: &[String], selected: &mut Vec<String>) {
    for name in available {
        let mut shown = is_selected(selected, name);
        if ui.checkbox(&mut shown, name).changed() {
            toggle_drive(available, selected, name);
        }
    }
}

fn is_selected(selected: &[String], name: &str) -> bool {
    selected.is_empty() || selected.iter().any(|d| disk::normalize(d) == name)
}

fn toggle_drive(available: &[String], selected: &mut Vec<String>, name: &str) {
    let next: Vec<String> = available
        .iter()
        .filter(|d| is_selected(selected, d) != (*d == name))
        .cloned()
        .collect();
    if next.len() == available.len() {
        selected.clear();
    } else if !next.is_empty() {
        // Sin ninguna marcada se ignora: para eso se oculta la métrica "Disco".
        *selected = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AlertsConfig;

    #[test]
    fn empty_drive_list_means_all() {
        let available = ["C:", "D:"].map(String::from);
        let mut selected = Vec::new();
        toggle_drive(&available, &mut selected, "D:");
        assert_eq!(selected, ["C:"]);
        toggle_drive(&available, &mut selected, "C:");
        assert_eq!(selected, ["C:"], "no se puede quitar la última");
        toggle_drive(&available, &mut selected, "D:");
        assert!(selected.is_empty());
        assert!(is_selected(&["c".into()], "C:"));
    }

    #[test]
    fn showing_the_window_changes_nothing() {
        let mut settings = Settings::new();
        // Valores válidos en el archivo que los controles no pueden representar.
        for interval_ms in [100, 333, 30_000] {
            let mut config = Config {
                metrics: vec![Metric::Disk, Metric::Cpu],
                interval_ms,
                opacity: 0.333,
                scale: 1.33,
                alerts: AlertsConfig {
                    enabled: true,
                    usage: 20,
                    temperature: 200,
                },
                ..Config::default()
            };
            let before = config.clone();
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(settings.show(ui, &mut config, None, true, None).is_none());
            });
            output.textures_delta.clear();
            assert_eq!(config, before);
        }
    }

    /// Pulsa el primer control con ese texto, como lo haría el ratón.
    fn click(
        ctx: &egui::Context,
        settings: &mut Settings,
        config: &mut Config,
        text: &str,
    ) -> Option<Request> {
        let mut request = None;
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE.into())),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                if let Some(r) = settings.show(ui, config, None, true, None) {
                    request = Some(r);
                }
            });
            output.textures_delta.clear();
            output.shapes
        };
        frame(vec![]);
        let pos = frame(vec![])
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == text => {
                    Some(t.pos + t.galley.size() / 2.0)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no aparece «{text}»"));
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        request
    }

    #[test]
    fn controls_edit_the_configuration() {
        let ctx = egui::Context::default();
        let mut settings = Settings::new();
        let mut config = Config::default();
        let (s, c) = (&mut settings, &mut config);

        assert!(click(&ctx, s, c, "RAM").is_none());
        assert_eq!(
            c.metrics,
            [Metric::Cpu, Metric::Gpu, Metric::Network, Metric::Disk]
        );
        click(&ctx, s, c, "Bajar");
        assert_eq!(c.metrics[..2], [Metric::Gpu, Metric::Cpu]);
        click(&ctx, s, c, "RAM");
        assert_eq!(c.metrics.last(), Some(&Metric::Ram));
        click(&ctx, s, c, "Dejar pasar los clics");
        assert!(c.click_through);
        click(&ctx, s, c, "Esconder al pegarlo a un borde");
        assert!(c.auto_hide);
        click(&ctx, s, c, "Claro");
        assert_eq!(c.theme, Theme::Light);
        click(&ctx, s, c, "Alertas");
        assert!(!c.alerts.enabled);

        let work = s.monitors[0].work;
        assert!(matches!(
            click(&ctx, s, c, "Abajo a la derecha"),
            Some(Request::Place(area, dock))
                if area == work && dock == Dock::corner(Horizontal::Right, Vertical::Bottom)
        ));
        assert!(matches!(
            click(&ctx, s, c, "Abrir config.toml"),
            Some(Request::OpenFile)
        ));
    }
}
