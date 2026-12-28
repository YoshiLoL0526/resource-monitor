//! GPU: NVML para NVIDIA y, si no está, los contadores de Windows, que sirven
//! para cualquier marca pero no dan temperatura ni consumo.

mod generic;
mod nvidia;

use std::time::{Duration, Instant};

use nvml_wrapper::Nvml;

use super::{Error, Source};
use crate::metrics::{Gpu, Metrics};

/// Espera entre intentos si no hay GPU o el driver se ha reiniciado.
const RETRY: Duration = Duration::from_secs(30);

enum Backend {
    Nvidia(Box<Nvml>),
    Generic(generic::Counters),
}

impl Backend {
    fn detect() -> Option<Self> {
        // NVML puede cargarse sin que haya ninguna tarjeta: se comprueba leyendo.
        if let Ok(nvml) = Nvml::init()
            && nvidia::read(&nvml, &mut Gpu::default()).is_ok()
        {
            return Some(Self::Nvidia(Box::new(nvml)));
        }
        generic::Counters::new().map(Self::Generic).ok()
    }

    fn read(&mut self, gpu: &mut Gpu) -> Result<(), Error> {
        match self {
            Self::Nvidia(nvml) => Ok(nvidia::read(nvml, gpu)?),
            Self::Generic(counters) => counters.read(gpu),
        }
    }
}

pub struct GpuSource {
    backend: Option<Backend>,
    last_attempt: Instant,
}

impl GpuSource {
    pub fn new() -> Self {
        Self {
            backend: Backend::detect(),
            last_attempt: Instant::now(),
        }
    }
}

impl Source for GpuSource {
    fn sample(&mut self, _: Duration, metrics: &mut Metrics) {
        if self.backend.is_none() && self.last_attempt.elapsed() >= RETRY {
            self.last_attempt = Instant::now();
            self.backend = Backend::detect();
        }
        let Some(backend) = &mut self.backend else {
            return;
        };
        let gpu = metrics.gpu.get_or_insert_default();
        if backend.read(gpu).is_ok() {
            gpu.history.push(gpu.percent);
        } else {
            metrics.gpu = None;
            self.backend = None;
            self.last_attempt = Instant::now();
        }
    }
}
