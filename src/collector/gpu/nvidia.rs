//! GPU NVIDIA mediante NVML (la primera del sistema).

use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::TemperatureSensor;
use nvml_wrapper::error::NvmlError;

use crate::metrics::Gpu;

pub fn read(nvml: &Nvml, gpu: &mut Gpu) -> Result<(), NvmlError> {
    let device = nvml.device_by_index(0)?;
    let memory = device.memory_info()?;
    gpu.percent = device.utilization_rates()?.gpu as f32;
    gpu.vram_used = memory.used;
    gpu.vram_total = memory.total;
    // No todas las tarjetas informan de esto; las de portátil suelen carecer
    // de ventilador propio.
    gpu.temperature = device
        .temperature(TemperatureSensor::Gpu)
        .ok()
        .map(|t| t as f32);
    gpu.watts = device.power_usage().ok().map(|mw| mw as f32 / 1000.0);
    gpu.fan_percent = device.fan_speed(0).ok();
    Ok(())
}
