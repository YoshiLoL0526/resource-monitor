//! Hilo que lee las métricas del sistema y las publica para la interfaz.

mod disk;
mod gpu;
mod network;
mod system;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::config::{Config, Metric};
use crate::metrics::Metrics;

/// Una fuente de datos independiente. Si falla, deja su métrica en `None`
/// y no afecta a las demás.
trait Source {
    /// `elapsed` es el tiempo desde la muestra anterior, para calcular velocidades.
    fn sample(&mut self, elapsed: Duration, metrics: &mut Metrics);
}

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Últimas métricas, compartidas entre el recolector y la interfaz.
#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Metrics>>);

impl Shared {
    pub fn lock(&self) -> MutexGuard<'_, Metrics> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Crea solo las fuentes que se van a mostrar.
fn sources(config: &Config) -> Vec<Box<dyn Source>> {
    let shows = |m| config.metrics.contains(&m);
    let mut list: Vec<Box<dyn Source>> = Vec::new();
    let mut add = |source: Result<Box<dyn Source>, Error>| match source {
        Ok(s) => list.push(s),
        Err(e) => eprintln!("fuente no disponible: {e}"),
    };
    if shows(Metric::Cpu) || shows(Metric::Ram) {
        add(system::SystemSource::new().map(|s| Box::new(s) as _));
    }
    if shows(Metric::Gpu) {
        add(Ok(Box::new(gpu::GpuSource::new())));
    }
    if shows(Metric::Network) {
        add(network::NetworkSource::new(&config.network).map(|s| Box::new(s) as _));
    }
    if shows(Metric::Disk) {
        add(disk::DiskSource::new(&config.disk).map(|s| Box::new(s) as _));
    }
    list
}

/// Arranca el recolector. `on_update` se llama tras publicar cada muestra.
pub fn spawn(config: &Config, on_update: impl Fn() + Send + 'static) -> std::io::Result<Shared> {
    let shared = Shared::default();
    let output = shared.clone();
    let config = config.clone();

    std::thread::Builder::new()
        .name("collector".into())
        .spawn(move || {
            let mut sources = sources(&config);
            let mut metrics = Metrics::default();
            let mut last = Instant::now();
            loop {
                std::thread::sleep(config.interval());
                let now = Instant::now();
                let elapsed = now - last;
                last = now;
                for source in &mut sources {
                    source.sample(elapsed, &mut metrics);
                }
                *output.lock() = metrics.clone();
                on_update();
            }
        })?;

    Ok(shared)
}

/// Bytes por segundo.
fn rate(bytes: u64, elapsed: Duration) -> f32 {
    let secs = elapsed.as_secs_f64();
    if secs > 0.0 {
        (bytes as f64 / secs) as f32
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_uses_real_elapsed_time() {
        assert_eq!(rate(1000, Duration::from_millis(500)), 2000.0);
        assert_eq!(rate(1000, Duration::ZERO), 0.0);
    }

    #[test]
    fn collector_publishes_real_metrics() {
        let (tx, rx) = std::sync::mpsc::channel();
        let config = Config {
            interval_ms: 250,
            ..Config::default()
        };
        let shared = spawn(&config, move || {
            let _ = tx.send(());
        })
        .unwrap();
        for _ in 0..2 {
            rx.recv_timeout(Duration::from_secs(15)).unwrap();
        }
        let m = shared.lock().clone();
        let cpu = m.cpu.unwrap();
        assert!(!cpu.cores.is_empty());
        assert!((0.0..=100.0).contains(&cpu.percent));
        let ram = m.ram.unwrap();
        assert!(ram.used > 0 && ram.used <= ram.total);
        assert!(m.network.is_some());
        let disk = m.disk.unwrap();
        assert!(!disk.drives.is_empty());
        assert!(disk.drives.iter().all(|d| d.free <= d.total));
        // La GPU NVIDIA es opcional: solo se valida si existe.
        if let Some(gpu) = m.gpu {
            assert!(gpu.vram_used <= gpu.vram_total);
        }
    }
}
