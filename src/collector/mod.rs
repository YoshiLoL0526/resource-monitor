//! Hilo que lee las métricas del sistema y las publica para la interfaz.

mod cpu_temperature;
pub mod disk;
mod gpu;
pub mod network;
mod system;

use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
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
        add(system::SystemSource::new(config).map(|s| Box::new(s) as _));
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

/// Verdadero si el cambio obliga a recrear las fuentes. Reordenar las métricas
/// o cambiar el intervalo no lo necesita.
fn needs_rebuild(old: &Config, new: &Config) -> bool {
    old.network != new.network
        || old.cpu != new.cpu
        || old.disk != new.disk
        || Metric::ALL
            .iter()
            .any(|m| old.metrics.contains(m) != new.metrics.contains(m))
}

/// Olvida las métricas ocultas, para no mostrar datos viejos al recuperarlas.
fn drop_hidden(metrics: &mut Metrics, config: &Config) {
    let hidden = |m| !config.metrics.contains(&m);
    if hidden(Metric::Cpu) {
        metrics.cpu = None;
    }
    if hidden(Metric::Ram) {
        metrics.ram = None;
    }
    if hidden(Metric::Gpu) {
        metrics.gpu = None;
    }
    if hidden(Metric::Network) {
        metrics.network = None;
    }
    if hidden(Metric::Disk) {
        metrics.disk = None;
    }
}

/// Arranca el recolector. `on_update` se llama tras publicar cada muestra.
/// Por el canal se le envían los cambios de configuración; al cerrarlo, termina.
pub fn spawn(
    config: &Config,
    on_update: impl Fn() + Send + 'static,
) -> std::io::Result<(Shared, Sender<Config>)> {
    let shared = Shared::default();
    let output = shared.clone();
    let mut config = config.clone();
    let (tx, changes) = channel::<Config>();

    std::thread::Builder::new()
        .name("collector".into())
        .spawn(move || {
            let mut sources = sources(&config);
            let mut metrics = Metrics::default();
            let mut last = Instant::now();
            loop {
                let wait = config.interval().saturating_sub(last.elapsed());
                match changes.recv_timeout(wait) {
                    Ok(new) => {
                        // Al arrastrar un control llegan muchos: basta el último.
                        let new = changes.try_iter().last().unwrap_or(new);
                        if needs_rebuild(&config, &new) {
                            sources = self::sources(&new);
                            last = Instant::now();
                        }
                        config = new;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                let now = Instant::now();
                let elapsed = now - last;
                last = now;
                drop_hidden(&mut metrics, &config);
                for source in &mut sources {
                    source.sample(elapsed, &mut metrics);
                }
                metrics.ready = true;
                *output.lock() = metrics.clone();
                on_update();
            }
        })?;

    Ok((shared, tx))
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
        let (shared, changes) = spawn(&config, move || {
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

        // Un cambio en caliente quita lo oculto y conserva el historial.
        let samples = cpu.history.len();
        changes
            .send(Config {
                metrics: vec![Metric::Cpu],
                ..config
            })
            .unwrap();
        for _ in 0..3 {
            rx.recv_timeout(Duration::from_secs(15)).unwrap();
        }
        let m = shared.lock().clone();
        assert!(m.disk.is_none() && m.network.is_none());
        assert!(m.cpu.unwrap().history.len() > samples);
    }
}
