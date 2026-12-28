//! CPU y RAM.

use std::time::Duration;

use sysinfo::System;

use super::{Error, Source};
use crate::metrics::{Metrics, percent};

pub struct SystemSource(System);

impl SystemSource {
    pub fn new() -> Result<Self, Error> {
        let mut system = System::new()?;
        // El uso de CPU es una diferencia entre dos lecturas: esta es la de referencia.
        system.refresh_cpu_usage();
        Ok(Self(system))
    }
}

impl Source for SystemSource {
    fn sample(&mut self, _: Duration, metrics: &mut Metrics) {
        self.0.refresh_cpu_usage();
        self.0.refresh_memory();

        let cpu = metrics.cpu.get_or_insert_default();
        cpu.percent = self.0.global_cpu_usage();
        cpu.cores = self.0.cpus().iter().map(|c| c.usage()).collect();
        cpu.history.push(cpu.percent);

        let ram = metrics.ram.get_or_insert_default();
        ram.used = self.0.used_memory();
        ram.total = self.0.total_memory();
        ram.history.push(percent(ram.used, ram.total));
    }
}
