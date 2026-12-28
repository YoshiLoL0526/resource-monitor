//! Datos que el recolector publica y la interfaz dibuja.

use std::collections::VecDeque;

/// Muestras que se conservan para las gráficas.
pub const HISTORY_LEN: usize = 60;

/// Serie de tamaño fijo; descarta la muestra más antigua.
#[derive(Clone, Default)]
pub struct History(VecDeque<f32>);

impl History {
    pub fn push(&mut self, value: f32) {
        if self.0.len() == HISTORY_LEN {
            self.0.pop_front();
        }
        self.0.push_back(value.max(0.0));
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = f32> + '_ {
        self.0.iter().copied()
    }

    pub fn max(&self) -> f32 {
        self.iter().fold(0.0, f32::max)
    }
}

/// Todas las métricas. `None` significa que la fuente no está disponible.
#[derive(Clone, Default)]
pub struct Metrics {
    /// Falso hasta la primera lectura.
    pub ready: bool,
    pub cpu: Option<Cpu>,
    pub ram: Option<Ram>,
    pub gpu: Option<Gpu>,
    pub network: Option<Network>,
    pub disk: Option<Disk>,
}

impl Metrics {
    /// Resumen de una línea por porcentaje, para la bandeja.
    pub fn summary(&self) -> String {
        let values = [
            ("CPU", self.cpu.as_ref().map(|c| c.percent)),
            ("RAM", self.ram.as_ref().map(|r| percent(r.used, r.total))),
            ("GPU", self.gpu.as_ref().map(|g| g.percent)),
        ];
        let mut text = String::from("Resource Monitor");
        for (name, value) in values {
            if let Some(value) = value {
                text += &format!("\n{name} {value:.0} %");
            }
        }
        text
    }
}

#[derive(Clone, Default)]
pub struct Cpu {
    pub percent: f32,
    pub cores: Vec<f32>,
    pub temperature: Option<f32>,
    pub history: History,
}

#[derive(Clone, Default)]
pub struct Ram {
    pub used: u64,
    pub total: u64,
    pub history: History,
}

#[derive(Clone, Default)]
pub struct Gpu {
    pub percent: f32,
    pub vram_used: u64,
    pub vram_total: u64,
    pub temperature: Option<f32>,
    pub fan_percent: Option<u32>,
    pub watts: Option<f32>,
    pub history: History,
}

/// Velocidades en bytes por segundo.
#[derive(Clone, Default)]
pub struct Network {
    pub down: f32,
    pub up: f32,
    pub down_history: History,
    pub up_history: History,
}

/// Velocidades en bytes por segundo.
#[derive(Clone, Default)]
pub struct Disk {
    pub read: f32,
    pub write: f32,
    pub read_history: History,
    pub write_history: History,
    pub drives: Vec<Drive>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub name: String,
    pub free: u64,
    pub total: u64,
}

pub fn percent(used: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (used as f64 / total as f64 * 100.0) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_drops_oldest() {
        let mut h = History::default();
        for i in 0..HISTORY_LEN + 5 {
            h.push(i as f32);
        }
        assert_eq!(h.len(), HISTORY_LEN);
        assert_eq!(h.iter().next(), Some(5.0));
        assert_eq!(h.max(), (HISTORY_LEN + 4) as f32);
    }

    #[test]
    fn summary_skips_missing_sources() {
        let metrics = Metrics {
            cpu: Some(Cpu {
                percent: 41.4,
                ..Cpu::default()
            }),
            ..Metrics::default()
        };
        assert_eq!(metrics.summary(), "Resource Monitor\nCPU 41 %");
    }

    #[test]
    fn percent_handles_zero_total() {
        assert_eq!(percent(5, 0), 0.0);
        assert_eq!(percent(1, 4), 25.0);
    }
}
