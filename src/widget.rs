//! Dibujo del widget: panel vertical translúcido con las métricas elegidas.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Mesh, Pos2, Rect, RichText, Sense, Shape, Stroke,
    Ui, pos2, vec2,
};

use crate::config::{Config, Metric};
use crate::metrics::{Cpu, Disk, Gpu, HISTORY_LEN, History, Metrics, Network, Ram, percent};

pub const WIDTH: f32 = 240.0;
/// Alto provisional: se ajusta al contenido con la primera lectura.
pub const INITIAL_HEIGHT: f32 = 520.0;

const TRACK: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
const TEXT: Color32 = Color32::from_rgb(235, 238, 245);
const TEXT_DIM: Color32 = Color32::from_rgb(160, 168, 184);
const WARNING: Color32 = Color32::from_rgb(255, 180, 90);
const CPU_COLOR: Color32 = Color32::from_rgb(86, 180, 255);
const RAM_COLOR: Color32 = Color32::from_rgb(190, 140, 255);
const GPU_COLOR: Color32 = Color32::from_rgb(120, 215, 120);
const IN_COLOR: Color32 = Color32::from_rgb(70, 210, 200);
const OUT_COLOR: Color32 = Color32::from_rgb(255, 165, 95);

/// Escala mínima de las gráficas de velocidad, para que el ruido no las llene.
const MIN_RATE_SCALE: f32 = 100.0 * 1024.0;

/// Dibuja el panel completo y devuelve el alto que necesita.
pub fn show(ui: &mut Ui, config: &Config, metrics: &Metrics, warnings: &[&str]) -> f32 {
    let content = egui::Frame::new().inner_margin(14).show(ui, |ui| {
        // Un texto seleccionable robaría el arrastre de la ventana.
        ui.style_mut().interaction.selectable_labels = false;
        ui.spacing_mut().item_spacing.y = 6.0;
        for warning in warnings {
            ui.label(RichText::new(*warning).size(12.0).color(WARNING));
        }
        let mut first = true;
        for metric in &config.metrics {
            section(ui, *metric, metrics, &mut first);
        }
        if first {
            let text = if metrics.ready {
                "Sin métricas que mostrar"
            } else {
                "Leyendo datos…"
            };
            ui.label(RichText::new(text).size(12.0).color(TEXT_DIM));
        }
    });
    content.response.rect.height().ceil()
}

pub fn background(ui: &Ui, area: Rect, opacity: f32) {
    let alpha = (opacity * 255.0) as u8;
    ui.painter().rect_filled(
        area,
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(14, 16, 21, alpha),
    );
}

/// Dibuja una métrica, o nada si su fuente no está disponible.
fn section(ui: &mut Ui, metric: Metric, m: &Metrics, first: &mut bool) {
    let mut gap = |ui: &mut Ui| {
        if !std::mem::take(first) {
            ui.add_space(6.0);
        }
    };
    match metric {
        Metric::Cpu => {
            if let Some(cpu) = &m.cpu {
                gap(ui);
                cpu_section(ui, cpu);
            }
        }
        Metric::Ram => {
            if let Some(ram) = &m.ram {
                gap(ui);
                ram_section(ui, ram);
            }
        }
        Metric::Gpu => {
            if let Some(gpu) = &m.gpu {
                gap(ui);
                gpu_section(ui, gpu);
            }
        }
        Metric::Network => {
            if let Some(network) = &m.network {
                gap(ui);
                network_section(ui, network);
            }
        }
        Metric::Disk => {
            if let Some(disk) = &m.disk {
                gap(ui);
                disk_section(ui, disk);
            }
        }
    }
}

fn cpu_section(ui: &mut Ui, cpu: &Cpu) {
    header(ui, "CPU", &format!("{:.0} %", cpu.percent));
    chart(ui, &[(&cpu.history, CPU_COLOR)], 100.0);
    core_bars(ui, &cpu.cores);
}

fn ram_section(ui: &mut Ui, ram: &Ram) {
    header(ui, "RAM", &format!("{:.0} %", percent(ram.used, ram.total)));
    chart(ui, &[(&ram.history, RAM_COLOR)], 100.0);
    detail(ui, &[(memory(ram.used, ram.total), TEXT_DIM)]);
}

fn gpu_section(ui: &mut Ui, gpu: &Gpu) {
    header(ui, "GPU", &format!("{:.0} %", gpu.percent));
    chart(ui, &[(&gpu.history, GPU_COLOR)], 100.0);
    let mut parts = vec![(memory(gpu.vram_used, gpu.vram_total), TEXT_DIM)];
    if let Some(t) = gpu.temperature {
        parts.push((format!("{t} °C"), TEXT_DIM));
    }
    if let Some(w) = gpu.watts {
        parts.push((format!("{w:.0} W"), TEXT_DIM));
    }
    detail(ui, &parts);
}

fn network_section(ui: &mut Ui, net: &Network) {
    header(ui, "Red", "");
    let scale = rate_scale(&net.down_history, &net.up_history);
    chart(
        ui,
        &[(&net.down_history, IN_COLOR), (&net.up_history, OUT_COLOR)],
        scale,
    );
    detail(
        ui,
        &[
            (format!("Bajada {}", speed(net.down)), IN_COLOR),
            (format!("Subida {}", speed(net.up)), OUT_COLOR),
        ],
    );
}

fn disk_section(ui: &mut Ui, disk: &Disk) {
    header(ui, "Disco", "");
    let scale = rate_scale(&disk.read_history, &disk.write_history);
    chart(
        ui,
        &[
            (&disk.read_history, IN_COLOR),
            (&disk.write_history, OUT_COLOR),
        ],
        scale,
    );
    detail(
        ui,
        &[
            (format!("Lee {}", speed(disk.read)), IN_COLOR),
            (format!("Escribe {}", speed(disk.write)), OUT_COLOR),
        ],
    );
    for drive in &disk.drives {
        let used = drive.total.saturating_sub(drive.free);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
        let painter = ui.painter();
        let font = FontId::proportional(12.0);
        painter.text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            &drive.name,
            font.clone(),
            TEXT_DIM,
        );
        painter.text(
            rect.right_center(),
            Align2::RIGHT_CENTER,
            format!("{:.0} GB libres", gib(drive.free)),
            font,
            TEXT_DIM,
        );
        let track = Rect::from_min_max(
            pos2(rect.left() + 24.0, rect.center().y - 3.0),
            pos2(rect.right() - 88.0, rect.center().y + 3.0),
        );
        let fraction = percent(used, drive.total) / 100.0;
        let bar = track.with_max_x(track.left() + track.width() * fraction);
        painter.rect_filled(track, CornerRadius::same(3), TRACK);
        painter.rect_filled(bar, CornerRadius::same(3), TEXT_DIM);
    }
}

fn gib(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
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

fn header(ui: &mut Ui, name: &str, value: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    let painter = ui.painter();
    painter.text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        name,
        FontId::proportional(13.0),
        TEXT,
    );
    painter.text(
        rect.right_center(),
        Align2::RIGHT_CENTER,
        value,
        FontId::proportional(20.0),
        TEXT,
    );
}

/// Línea de textos repartidos: el primero a la izquierda y el último a la derecha.
fn detail(ui: &mut Ui, parts: &[(String, Color32)]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
    let last = parts.len().saturating_sub(1);
    for (i, (text, color)) in parts.iter().enumerate() {
        let (x, align) = if i == 0 {
            (rect.left(), Align2::LEFT_CENTER)
        } else if i == last {
            (rect.right(), Align2::RIGHT_CENTER)
        } else {
            let t = i as f32 / last as f32;
            (
                rect.left() + rect.width() * (0.2 + 0.8 * t),
                Align2::CENTER_CENTER,
            )
        };
        ui.painter().text(
            pos2(x, rect.center().y),
            align,
            text,
            FontId::proportional(12.0),
            *color,
        );
    }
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

fn chart(ui: &mut Ui, series: &[(&History, Color32)], scale: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), TRACK);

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
        painter.add(Shape::line(points, Stroke::new(1.5, *color)));
    }
}

fn core_bars(ui: &mut Ui, cores: &[f32]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    if cores.is_empty() {
        return;
    }
    let gap = if cores.len() > 24 { 1.0 } else { 3.0 };
    let width = (rect.width() - gap * (cores.len() - 1) as f32) / cores.len() as f32;
    for (i, usage) in cores.iter().enumerate() {
        let left = rect.left() + i as f32 * (width + gap);
        let track = Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height()));
        let top = rect.bottom() - usage.clamp(0.0, 100.0) / 100.0 * rect.height();
        ui.painter()
            .rect_filled(track, CornerRadius::same(2), TRACK);
        ui.painter()
            .rect_filled(track.with_min_y(top), CornerRadius::same(2), CPU_COLOR);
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

    #[test]
    fn speeds_change_unit() {
        assert_eq!(speed(0.0), "0 KB/s");
        assert_eq!(speed(512.0 * 1024.0), "512 KB/s");
        assert_eq!(speed(1023.0 * 1024.0), "1.0 MB/s");
        assert_eq!(speed(250.0 * 1024.0 * 1024.0), "250 MB/s");
    }
}
