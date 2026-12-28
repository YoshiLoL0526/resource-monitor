//! GPU NVIDIA mediante NVML (la primera del sistema).

use std::time::{Duration, Instant};

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use nvml_wrapper::error::NvmlError;

use super::Source;
use crate::metrics::{Gpu, Metrics};

/// Espera entre intentos si no hay GPU o el driver se ha reiniciado.
const RETRY: Duration = Duration::from_secs(30);

pub struct GpuSource {
    nvml: Option<Nvml>,
    last_attempt: Instant,
}

impl GpuSource {
    pub fn new() -> Self {
        Self {
            nvml: Nvml::init().ok(),
            last_attempt: Instant::now(),
        }
    }
}

fn read(nvml: &Nvml, gpu: &mut Gpu) -> Result<(), NvmlError> {
    let device = nvml.device_by_index(0)?;
    let memory = device.memory_info()?;
    gpu.percent = device.utilization_rates()?.gpu as f32;
    gpu.vram_used = memory.used;
    gpu.vram_total = memory.total;
    // No todas las tarjetas informan de temperatura y consumo.
    gpu.temperature = device.temperature(TemperatureSensor::Gpu).ok();
    gpu.watts = device.power_usage().ok().map(|mw| mw as f32 / 1000.0);
    gpu.history.push(gpu.percent);
    Ok(())
}

impl Source for GpuSource {
    fn sample(&mut self, _: Duration, metrics: &mut Metrics) {
        if self.nvml.is_none() && self.last_attempt.elapsed() >= RETRY {
            self.last_attempt = Instant::now();
            self.nvml = Nvml::init().ok();
        }
        let Some(nvml) = &self.nvml else { return };
        if read(nvml, metrics.gpu.get_or_insert_default()).is_err() {
            metrics.gpu = None;
            self.nvml = None;
            self.last_attempt = Instant::now();
        }
    }
}
