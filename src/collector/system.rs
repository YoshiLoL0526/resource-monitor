//! CPU y RAM.

use std::time::Duration;

use sysinfo::System;

use super::cpu_temperature::CpuTemperature;
use super::{Error, Source};
use crate::config::{Config, Metric};
use crate::metrics::{Metrics, percent};

pub struct SystemSource {
    system: System,
    temperature: Option<CpuTemperature>,
}

impl SystemSource {
    pub fn new(config: &Config) -> Result<Self, Error> {
        let mut system = System::new()?;
        // El uso de CPU es una diferencia entre dos lecturas: esta es la de referencia.
        system.refresh_cpu_usage();
        let server = config.cpu.temperature_server.trim();
        let wanted = !server.is_empty() && config.metrics.contains(&Metric::Cpu);
        let temperature = wanted
            .then(|| CpuTemperature::new(server, config.interval()))
            .transpose()?;
        Ok(Self {
            system,
            temperature,
        })
    }
}

impl Source for SystemSource {
    fn sample(&mut self, _: Duration, metrics: &mut Metrics) {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();

        let cpu = metrics.cpu.get_or_insert_default();
        cpu.percent = self.system.global_cpu_usage();
        cpu.cores = self.system.cpus().iter().map(|c| c.usage()).collect();
        cpu.temperature = self.temperature.as_ref().and_then(CpuTemperature::latest);
        cpu.history.push(cpu.percent);

        let ram = metrics.ram.get_or_insert_default();
        ram.used = self.system.used_memory();
        ram.total = self.system.total_memory();
        ram.history.push(percent(ram.used, ram.total));
    }
}
