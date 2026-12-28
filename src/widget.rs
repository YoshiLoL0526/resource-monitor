//! Dibujo del widget: panel vertical translúcido con las métricas elegidas.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, Mesh, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::config::{Config, Metric, State};
use crate::fonts;
use crate::look::Look;
use crate::metrics::{Cpu, Disk, Drive, Gpu, HISTORY_LEN, History, Metrics, Network, Ram, percent};
use crate::win::{Dock, Horizontal, Vertical};

const WIDTH: f32 = 240.0;
const COMPACT_WIDTH: f32 = 184.0;
/// Alto provisional: se ajusta al contenido con la primera lectura.
const INITIAL_HEIGHT: f32 = 520.0;
const RADIUS: u8 = 12;

/// Escala mínima de las gráficas de velocidad, para que el ruido no las llene.
const MIN_RATE_SCALE: f32 = 100.0 * 1024.0;

pub fn width(compact: bool, scale: f32) -> f32 {
    let width = if compact { COMPACT_WIDTH } else { WIDTH };
    (width * scale).round()
}

/// Tamaño con el que se abre la ventana: el de la última vez.
pub fn initial_size(state: &State, scale: f32) -> [f32; 2] {
    let height = state.height.unwrap_or(INITIAL_HEIGHT * scale);
    [width(state.compact, scale), height.clamp(20.0, 2000.0)]
}

/// Dibuja el panel y devuelve el alto que necesita.
pub fn show(
    ui: &mut Ui,
    look: &Look,
    config: &Config,
    metrics: &Metrics,
    warnings: &[&str],
    compact: bool,
) -> f32 {
    let margin = (if compact { 10.0 } else { 14.0 } * look.scale).round() as i8;
    let content = egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        // Un texto seleccionable robaría el arrastre de la ventana.
        ui.style_mut().interaction.selectable_labels = false;
        ui.spacing_mut().item_spacing.y = if compact { 4.0 } else { 6.0 } * look.scale;
        let small = |text: &str, color| RichText::new(text).size(12.0 * look.scale).color(color);
        if compact && !warnings.is_empty() {
            ui.label(small("Hay un aviso: expande", look.warning));
        } else {
            for warning in warnings {
                ui.label(small(warning, look.warning));
            }
        }
        let mut first = true;
        for metric in &config.metrics {
            if compact {
                first &= !compact_row(ui, look, *metric, metrics);
            } else {
                section(ui, look, *metric, metrics, &mut first);
            }
        }
        if first {
            let text = if metrics.ready {
                "Sin métricas que mostrar"
            } else {
                "Leyendo datos…"
            };
            ui.label(small(text, look.dim));
        }
    });
    content.response.rect.height().ceil()
}

/// Fondo del panel. Las esquinas que tocan un borde de la pantalla son rectas,
/// para que el widget parezca acoplado.
pub fn background(ui: &Ui, look: &Look, area: Rect, dock: Dock) {
    let radius = corner_radius(dock);
    // El relleno llega hasta el final: si no, el borde dejaría ver lo de detrás.
    ui.painter().rect_filled(area, radius, look.background);
    let border = Stroke::new(1.0, look.border);
    ui.painter()
        .rect_stroke(area, radius, border, StrokeKind::Inside);
}

/// Pestaña que queda a la vista con el widget escondido: una barrita por cada
/// porcentaje, para ver la carga de reojo.
pub fn tab(ui: &Ui, look: &Look, area: Rect, dock: Dock, config: &Config, m: &Metrics, warn: bool) {
    background(ui, look, area, dock);
    let k = look.scale;
    let vertical = area.height() > area.width();
    let bars: Vec<(f32, Color32)> = config
        .metrics
        .iter()
        .filter_map(|metric| match metric {
            Metric::Cpu => m.cpu.as_ref().map(|c| (c.percent, look.cpu)),
            Metric::Ram => m.ram.as_ref().map(|r| (percent(r.used, r.total), look.ram)),
            Metric::Gpu => m.gpu.as_ref().map(|g| (g.percent, look.gpu)),
            Metric::Network | Metric::Disk => None,
        })
        .collect();
    let inner = if vertical {
        area.shrink2(vec2(3.0, 7.0) * k)
    } else {
        area.shrink2(vec2(7.0, 3.0) * k)
    };
    let radius = CornerRadius::same((1.5 * k).round() as u8);
    if warn || bars.is_empty() {
        let color = if warn { look.warning } else { look.dim };
        ui.painter().rect_filled(inner, radius, color);
        return;
    }
    let count = bars.len() as f32;
    let gap = 4.0 * k;
    let length = if vertical {
        inner.height()
    } else {
        inner.width()
    };
    let step = (length + gap) / count;
    for (i, (value, color)) in bars.into_iter().enumerate() {
        let start = i as f32 * step;
        let part = (value / 100.0).clamp(0.0, 1.0);
        let (track, filled) = if vertical {
            let size = vec2(inner.width(), step - gap);
            let track = Rect::from_min_size(inner.min + vec2(0.0, start), size);
            (track, track.with_min_y(track.bottom() - size.y * part))
        } else {
            let size = vec2(step - gap, inner.height());
            let track = Rect::from_min_size(inner.min + vec2(start, 0.0), size);
            (track, track.with_max_x(track.left() + size.x * part))
        };
        ui.painter().rect_filled(track, radius, look.track);
        ui.painter()
            .rect_filled(filled, radius, look.usage(value, color));
    }
}

fn corner_radius(dock: Dock) -> CornerRadius {
    let radius = |x, y| {
        if dock.horizontal == Some(x) || dock.vertical == Some(y) {
            0
        } else {
            RADIUS
        }
    };
    CornerRadius {
        nw: radius(Horizontal::Left, Vertical::Top),
        ne: radius(Horizontal::Right, Vertical::Top),
        sw: radius(Horizontal::Left, Vertical::Bottom),
        se: radius(Horizontal::Right, Vertical::Bottom),
    }
}

/// Una métrica en una sola línea. Falso si su fuente no está disponible.
fn compact_row(ui: &mut Ui, look: &Look, metric: Metric, m: &Metrics) -> bool {
    // Todas las barras miden lo mismo: dejan sitio a la temperatura si hay alguna.
    let temperatures = m.cpu.as_ref().and_then(|c| c.temperature).is_some()
        || m.gpu.as_ref().and_then(|g| g.temperature).is_some();
    let mut percent_row = |name, value, color, temperature| {
        percent_row(ui, look, name, value, color, temperature, temperatures);
    };
    match metric {
        Metric::Cpu => m
            .cpu
            .as_ref()
            .map(|cpu| percent_row("CPU", cpu.percent, look.cpu, cpu.temperature)),
        Metric::Ram => m
            .ram
            .as_ref()
            .map(|ram| percent_row("RAM", percent(ram.used, ram.total), look.ram, None)),
        Metric::Gpu => m
            .gpu
            .as_ref()
            .map(|gpu| percent_row("GPU", gpu.percent, look.gpu, gpu.temperature)),
        Metric::Network => m
            .network
            .as_ref()
            .map(|net| rate_row(ui, look, "Red", net.down, net.up)),
        Metric::Disk => m
            .disk
            .as_ref()
            .map(|disk| rate_row(ui, look, "Disco", disk.read, disk.write)),
    }
    .is_some()
}

const ROW_LABEL: f32 = 36.0;

fn row(ui: &mut Ui, look: &Look, name: &str) -> Rect {
    let size = vec2(ui.available_width(), 16.0 * look.scale);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let pos = rect.left_center();
    text(ui, look, pos, Align2::LEFT_CENTER, 12.0, name, look.dim);
    rect
}

/// Texto de `size` puntos antes de aplicar la escala.
fn text(
    ui: &Ui,
    look: &Look,
    pos: Pos2,
    align: Align2,
    size: f32,
    text: &str,
    color: Color32,
) -> Rect {
    let font = FontId::proportional(size * look.scale);
    ui.painter().text(pos, align, text, font, color)
}

fn percent_row(
    ui: &mut Ui,
    look: &Look,
    name: &str,
    value: f32,
    color: Color32,
    temperature: Option<f32>,
    reserve: bool,
) {
    let k = look.scale;
    let rect = row(ui, look, name);
    let right = if reserve { 72.0 } else { 42.0 };
    let half = 3.0 * k;
    let track = Rect::from_min_max(
        pos2(rect.left() + ROW_LABEL * k, rect.center().y - half),
        pos2(rect.right() - right * k, rect.center().y + half),
    );
    bar(ui, look, name, track, value, look.usage(value, color));

    let align = Align2::RIGHT_CENTER;
    let color = look.usage(value, look.text);
    let label = format!("{value:.0} %");
    text(ui, look, rect.right_center(), align, 12.0, &label, color);
    if let Some(t) = temperature {
        let pos = pos2(rect.right() - 42.0 * k, rect.center().y);
        let color = look.temperature(t, look.dim);
        text(ui, look, pos, align, 12.0, &format!("{t:.0}°"), color);
    }
}

/// Lleva una barra a su valor poco a poco. `id` la distingue de las demás.
fn animated(ui: &Ui, look: &Look, id: impl std::hash::Hash + std::fmt::Debug, value: f32) -> f32 {
    ui.ctx()
        .animate_value_with_time(Id::unique(("bar", id)), value, look.transition)
}

fn bar(ui: &Ui, look: &Look, name: &str, track: Rect, percent: f32, color: Color32) {
    let percent = animated(ui, look, name, percent);
    let radius = CornerRadius::same((3.0 * look.scale).round() as u8);
    let filled = track.width() * (percent / 100.0).clamp(0.0, 1.0);
    ui.painter().rect_filled(track, radius, look.track);
    ui.painter()
        .rect_filled(track.with_max_x(track.left() + filled), radius, color);
}

/// Entrada (bajada o lectura) y salida (subida o escritura), con los mismos
/// colores que en las gráficas.
fn rate_row(ui: &mut Ui, look: &Look, name: &str, input: f32, output: f32) {
    let rect = row(ui, look, name);
    let label = ROW_LABEL * look.scale;
    let middle = pos2((rect.left() + label + rect.right()) / 2.0, rect.center().y);
    let align = Align2::RIGHT_CENTER;
    text(ui, look, middle, align, 12.0, &speed(input), look.input);
    let output = speed(output);
    text(
        ui,
        look,
        rect.right_center(),
        align,
        12.0,
        &output,
        look.output,
    );
}

/// Dibuja una métrica, o nada si su fuente no está disponible.
fn section(ui: &mut Ui, look: &Look, metric: Metric, m: &Metrics, first: &mut bool) {
    let mut gap = |ui: &mut Ui| {
        if !std::mem::take(first) {
            ui.add_space(6.0 * look.scale);
        }
    };
    match metric {
        Metric::Cpu => {
            if let Some(cpu) = &m.cpu {
                gap(ui);
                cpu_section(ui, look, cpu);
            }
        }
        Metric::Ram => {
            if let Some(ram) = &m.ram {
                gap(ui);
                ram_section(ui, look, ram);
            }
        }
        Metric::Gpu => {
            if let Some(gpu) = &m.gpu {
                gap(ui);
                gpu_section(ui, look, gpu);
            }
        }
        Metric::Network => {
            if let Some(network) = &m.network {
                gap(ui);
                network_section(ui, look, network);
            }
        }
        Metric::Disk => {
            if let Some(disk) = &m.disk {
                gap(ui);
                disk_section(ui, look, disk);
            }
        }
    }
}

fn cpu_section(ui: &mut Ui, look: &Look, cpu: &Cpu) {
    header(ui, look, "CPU", Some(cpu.percent), cpu.temperature);
    chart(ui, look, &[(&cpu.history, look.cpu)], 100.0);
    core_bars(ui, look, &cpu.cores);
}

fn ram_section(ui: &mut Ui, look: &Look, ram: &Ram) {
    header(ui, look, "RAM", Some(percent(ram.used, ram.total)), None);
    chart(ui, look, &[(&ram.history, look.ram)], 100.0);
    detail(ui, look, &[(memory(ram.used, ram.total), look.dim)]);
}

fn gpu_section(ui: &mut Ui, look: &Look, gpu: &Gpu) {
    header(ui, look, "GPU", Some(gpu.percent), gpu.temperature);
    chart(ui, look, &[(&gpu.history, look.gpu)], 100.0);
    let mut parts = vec![(memory(gpu.vram_used, gpu.vram_total), look.dim)];
    if let Some(w) = gpu.watts {
        parts.push((format!("{w:.0} W"), look.dim));
    }
    if let Some(fan) = gpu.fan_percent {
        parts.push((format!("Vent. {fan} %"), look.dim));
    }
    detail(ui, look, &parts);
}

fn network_section(ui: &mut Ui, look: &Look, net: &Network) {
    header(ui, look, "Red", None, None);
    let series = [
        (&net.down_history, look.input),
        (&net.up_history, look.output),
    ];
    chart(
        ui,
        look,
        &series,
        rate_scale(&net.down_history, &net.up_history),
    );
    let parts = [
        (format!("Bajada {}", speed(net.down)), look.input),
        (format!("Subida {}", speed(net.up)), look.output),
    ];
    detail(ui, look, &parts);
}

fn disk_section(ui: &mut Ui, look: &Look, disk: &Disk) {
    header(ui, look, "Disco", None, None);
    let series = [
        (&disk.read_history, look.input),
        (&disk.write_history, look.output),
    ];
    let scale = rate_scale(&disk.read_history, &disk.write_history);
    chart(ui, look, &series, scale);
    let parts = [
        (format!("Lee {}", speed(disk.read)), look.input),
        (format!("Escribe {}", speed(disk.write)), look.output),
    ];
    detail(ui, look, &parts);
    for drive in &disk.drives {
        drive_row(ui, look, drive);
    }
}

fn drive_row(ui: &mut Ui, look: &Look, drive: &Drive) {
    let k = look.scale;
    let used = percent(drive.total.saturating_sub(drive.free), drive.total);
    let free = format!("{} libres", capacity(drive.free));
    let color = look.usage(used, look.dim);
    let rect = detail(ui, look, &[(drive.name.clone(), look.dim), (free, color)]);
    let half = 3.0 * k;
    let track = Rect::from_min_max(
        pos2(rect.left() + 24.0 * k, rect.center().y - half),
        pos2(rect.right() - 88.0 * k, rect.center().y + half),
    );
    bar(ui, look, &drive.name, track, used, color);
}

fn gib(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
}

/// Espacio de un disco, sin más cifras de las que hacen falta.
fn capacity(bytes: u64) -> String {
    let gb = gib(bytes);
    if gb < 999.5 {
        format!("{gb:.0} GB")
    } else {
        format!("{:.1} TB", gb / 1024.0)
    }
}

fn memory(used: u64, total: u64) -> String {
    format!("{:.1} / {:.1} GB", gib(used), gib(total))
}

fn speed(bytes_per_second: f32) -> String {
    let kb = bytes_per_second / 1024.0;
    if kb < 999.5 {
        format!("{kb:.0} KB/s")
    } else if kb / 1024.0 < 99.95 {
        format!("{:.1} MB/s", kb / 1024.0)
    } else {
        format!("{:.0} MB/s", kb / 1024.0)
    }
}

fn rate_scale(a: &History, b: &History) -> f32 {
    a.max().max(b.max()).max(MIN_RATE_SCALE)
}

/// Título y, a la derecha, la temperatura y el porcentaje.
fn header(ui: &mut Ui, look: &Look, name: &str, value: Option<f32>, temperature: Option<f32>) {
    let size = vec2(ui.available_width(), 20.0 * look.scale);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let pos = rect.left_center();
    let font = FontId::new(13.0 * look.scale, fonts::title());
    ui.painter()
        .text(pos, Align2::LEFT_CENTER, name, font, look.text);
    let Some(value) = value else {
        return;
    };
    let color = look.usage(value, look.text);
    let label = format!("{value:.0} %");
    let pos = rect.right_center();
    let value = text(ui, look, pos, Align2::RIGHT_CENTER, 20.0, &label, color);
    if let Some(t) = temperature {
        let pos = pos2(value.left() - 8.0 * look.scale, value.center().y);
        let color = look.temperature(t, look.dim);
        let label = format!("{t:.0} °C");
        text(ui, look, pos, Align2::RIGHT_CENTER, 12.0, &label, color);
    }
}

/// Línea de textos repartidos: el primero a la izquierda y el último a la derecha.
fn detail(ui: &mut Ui, look: &Look, parts: &[(String, Color32)]) -> Rect {
    let size = vec2(ui.available_width(), 14.0 * look.scale);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let last = parts.len().saturating_sub(1);
    for (i, (label, color)) in parts.iter().enumerate() {
        let (x, align) = if i == 0 {
            (rect.left(), Align2::LEFT_CENTER)
        } else if i == last {
            (rect.right(), Align2::RIGHT_CENTER)
        } else {
            let t = i as f32 / last as f32;
            let x = rect.left() + rect.width() * (0.2 + 0.8 * t);
            (x, Align2::CENTER_CENTER)
        };
        let pos = pos2(x, rect.center().y);
        text(ui, look, pos, align, 12.0, label, *color);
    }
    rect
}

/// Puntos de la gráfica: la muestra más reciente queda pegada a la derecha.
fn chart_points(history: &History, rect: Rect, scale: f32) -> Vec<Pos2> {
    let step = rect.width() / (HISTORY_LEN - 1) as f32;
    let first = HISTORY_LEN - history.len();
    history
        .iter()
        .enumerate()
        .map(|(i, v)| {
            pos2(
                rect.left() + (first + i) as f32 * step,
                rect.bottom() - (v / scale).clamp(0.0, 1.0) * rect.height(),
            )
        })
        .collect()
}

fn chart(ui: &mut Ui, look: &Look, series: &[(&History, Color32)], scale: f32) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), 36.0 * look.scale),
        Sense::hover(),
    );
    let painter = ui.painter();
    // Solo la línea de base: una caja de fondo pesa más que los datos.
    painter.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, look.track));

    for (history, color) in series {
        let points = chart_points(history, rect, scale);
        if points.len() < 2 {
            continue;
        }
        let mut fill = Mesh::default();
        for (i, p) in points.iter().enumerate() {
            fill.colored_vertex(*p, color.gamma_multiply(0.3));
            fill.colored_vertex(pos2(p.x, rect.bottom()), color.gamma_multiply(0.05));
            if i > 0 {
                let n = i as u32 * 2;
                fill.add_triangle(n - 2, n - 1, n);
                fill.add_triangle(n - 1, n, n + 1);
            }
        }
        painter.add(Shape::mesh(fill));
        painter.add(Shape::line(points, Stroke::new(1.5 * look.scale, *color)));
    }
}

fn core_bars(ui: &mut Ui, look: &Look, cores: &[f32]) {
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), 16.0 * look.scale),
        Sense::hover(),
    );
    if cores.is_empty() {
        return;
    }
    let gap = if cores.len() > 24 { 1.0 } else { 3.0 };
    let width = (rect.width() - gap * (cores.len() - 1) as f32) / cores.len() as f32;
    for (i, usage) in cores.iter().enumerate() {
        let left = rect.left() + i as f32 * (width + gap);
        let track = Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height()));
        let usage = animated(ui, look, i, *usage);
        let top = rect.bottom() - usage.clamp(0.0, 100.0) / 100.0 * rect.height();
        ui.painter()
            .rect_filled(track, CornerRadius::same(2), look.track);
        ui.painter()
            .rect_filled(track.with_min_y(top), CornerRadius::same(2), look.cpu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_sample_is_at_the_right_edge() {
        let rect = Rect::from_min_size(pos2(10.0, 0.0), vec2(118.0, 50.0));
        let mut h = History::default();
        h.push(0.0);
        h.push(400.0);
        let p = chart_points(&h, rect, 200.0);
        assert_eq!(p.len(), 2);
        assert!((p[1].x - rect.right()).abs() < 0.01);
        assert_eq!(p[0].y, rect.bottom());
        assert_eq!(p[1].y, rect.top(), "se recorta a la escala");
    }

    fn sample() -> Metrics {
        let mut history = History::default();
        (0..HISTORY_LEN).for_each(|i| history.push(i as f32));
        let gb = 1u64 << 30;
        Metrics {
            ready: true,
            cpu: Some(Cpu {
                percent: 100.0,
                cores: vec![50.0; 12],
                temperature: Some(101.0),
                history: history.clone(),
            }),
            ram: Some(Ram {
                used: 120 * gb,
                total: 128 * gb,
                history: history.clone(),
            }),
            gpu: Some(Gpu {
                percent: 100.0,
                vram_used: 20 * gb,
                vram_total: 24 * gb,
                temperature: Some(101.0),
                fan_percent: Some(100),
                watts: Some(450.0),
                history: history.clone(),
            }),
            network: Some(Network {
                down: 9.9e8,
                up: 9.9e8,
                down_history: history.clone(),
                up_history: history.clone(),
            }),
            disk: Some(Disk {
                read: 9.9e7,
                write: 9.9e7,
                read_history: history.clone(),
                write_history: history,
                drives: vec![Drive {
                    name: "C:".into(),
                    free: 999 * gb,
                    total: 2000 * gb,
                }],
            }),
        }
    }

    /// Dibuja sin ventana y devuelve el alto y el hueco de cada texto.
    fn draw(compact: bool, scale: f32) -> (f32, Vec<(String, Rect)>) {
        let config = Config {
            scale,
            ..Config::default()
        };
        let look = Look::new(&config, egui::Theme::Dark, None);
        let ctx = egui::Context::default();
        fonts::install(&ctx);
        let input = || egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(width(compact, scale), 2000.0),
            )),
            ..Default::default()
        };
        let mut height = 0.0;
        let mut texts = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(input(), |ui| {
                height = show(ui, &look, &config, &sample(), &[], compact);
            });
            output.textures_delta.clear();
            texts = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => {
                        let rect = Rect::from_min_size(t.pos, t.galley.size());
                        Some((t.galley.text().to_owned(), rect))
                    }
                    _ => None,
                })
                .collect();
        }
        (height, texts)
    }

    /// Con los valores más largos, ningún texto pisa a otro ni se sale.
    #[test]
    fn texts_fit_in_every_mode_and_scale() {
        for compact in [false, true] {
            for scale in [0.8, 1.0, 1.5, 2.0] {
                let (_, texts) = draw(compact, scale);
                assert!(texts.len() > 10);
                for (i, (a, ra)) in texts.iter().enumerate() {
                    assert!(
                        ra.left() >= 0.0 && ra.right() <= width(compact, scale),
                        "«{a}» se sale (compacto {compact}, escala {scale})"
                    );
                    for (b, rb) in &texts[i + 1..] {
                        // Cada fila deja aire vertical; un roce de 1-2 px no es solape.
                        let shared = ra.intersect(*rb);
                        assert!(
                            shared.width() <= 0.0 || shared.height() <= 3.0 * scale,
                            "«{a}» pisa «{b}» (compacto {compact}, escala {scale})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn height_follows_the_scale() {
        for compact in [false, true] {
            let (normal, double) = (draw(compact, 1.0).0, draw(compact, 2.0).0);
            assert!((double - normal * 2.0).abs() <= 6.0, "{normal} {double}");
        }
    }

    #[test]
    fn docked_corners_are_square() {
        let radius = corner_radius(Dock::corner(Horizontal::Right, Vertical::Bottom));
        assert_eq!([radius.nw, radius.ne, radius.sw, radius.se], [12, 0, 0, 0]);
        assert_eq!(corner_radius(Dock::default()), CornerRadius::same(RADIUS));
    }

    #[test]
    fn big_disks_are_shown_in_terabytes() {
        let gb = 1u64 << 30;
        assert_eq!(capacity(350 * gb), "350 GB");
        assert_eq!(capacity(1863 * gb), "1.8 TB");
    }

    #[test]
    fn speeds_change_unit() {
        assert_eq!(speed(0.0), "0 KB/s");
        assert_eq!(speed(512.0 * 1024.0), "512 KB/s");
        assert_eq!(speed(1023.0 * 1024.0), "1.0 MB/s");
        assert_eq!(speed(250.0 * 1024.0 * 1024.0), "250 MB/s");
    }
}
