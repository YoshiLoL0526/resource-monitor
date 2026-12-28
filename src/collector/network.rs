//! Tráfico de red.

use std::time::Duration;

use sysinfo::Networks;

use super::{Error, Source, rate};
use crate::config::NetworkConfig;
use crate::metrics::Metrics;

pub struct NetworkSource {
    networks: Networks,
    interface: String,
}

impl NetworkSource {
    pub fn new(config: &NetworkConfig) -> Result<Self, Error> {
        Ok(Self {
            networks: Networks::new_with_refreshed_list()?,
            interface: config.interface.clone(),
        })
    }
}

/// Nombres de los adaptadores conectados, para elegir uno en los ajustes.
pub fn interfaces() -> Vec<String> {
    let mut names: Vec<String> = Networks::new_with_refreshed_list()
        .map(|list| list.keys().map(|n| n.to_string_lossy().into()).collect())
        .unwrap_or_default();
    names.sort();
    names
}

/// Sin interfaz configurada se suman todas salvo las virtuales de Hyper-V/WSL,
/// cuyo tráfico ya pasa por el adaptador físico y se contaría dos veces.
fn is_counted(name: &str, configured: &str) -> bool {
    if configured.is_empty() {
        !name.starts_with("vEthernet") && !name.starts_with("vSwitch")
    } else {
        name.eq_ignore_ascii_case(configured)
    }
}

impl Source for NetworkSource {
    fn sample(&mut self, elapsed: Duration, metrics: &mut Metrics) {
        self.networks.refresh(true);
        let (mut down, mut up) = (0, 0);
        for (name, data) in self.networks.iter() {
            if is_counted(&name.to_string_lossy(), &self.interface) {
                down += data.received();
                up += data.transmitted();
            }
        }
        let net = metrics.network.get_or_insert_default();
        net.down = rate(down, elapsed);
        net.up = rate(up, elapsed);
        net.down_history.push(net.down);
        net.up_history.push(net.up);
    }
}

#[cfg(test)]
mod tests {
    use super::is_counted;

    #[test]
    fn virtual_adapters_are_skipped_unless_chosen() {
        assert!(is_counted("Ethernet", ""));
        assert!(!is_counted("vEthernet (Default Switch)", ""));
        assert!(!is_counted("Ethernet", "Wi-Fi"));
        assert!(is_counted("Wi-Fi", "wi-fi"));
        assert!(is_counted("vEthernet (WSL)", "vEthernet (WSL)"));
    }
}
