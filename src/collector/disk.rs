//! Espacio y actividad de las unidades.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use sysinfo::{DiskRefreshKind, Disks};

use super::{Error, Source, rate};
use crate::config::DiskConfig;
use crate::metrics::{Drive, Metrics};

/// Cada cuánto se buscan unidades nuevas o retiradas.
const RESCAN: Duration = Duration::from_secs(30);

pub struct DiskSource {
    disks: Disks,
    /// Letras a mostrar, normalizadas; vacío = todas.
    wanted: Vec<String>,
    /// Bytes totales (leídos, escritos) de la muestra anterior.
    previous: HashMap<String, (u64, u64)>,
    last_scan: Instant,
}

fn refresh_kind() -> DiskRefreshKind {
    DiskRefreshKind::nothing().with_storage().with_io_usage()
}

/// Unidades conectadas, para elegirlas en los ajustes.
pub fn drives() -> Vec<String> {
    let mut names: Vec<String> =
        Disks::new_with_refreshed_list_specifics(DiskRefreshKind::nothing())
            .map(|list| {
                list.iter()
                    .map(|d| normalize(&d.mount_point().to_string_lossy()))
                    .collect()
            })
            .unwrap_or_default();
    names.sort();
    names
}

/// `C:\`, `c:` y `c` equivalen a `C:`.
pub fn normalize(name: &str) -> String {
    let name = name.trim_end_matches(['\\', '/']).to_uppercase();
    if name.len() == 1 { name + ":" } else { name }
}

impl DiskSource {
    pub fn new(config: &DiskConfig) -> Result<Self, Error> {
        Ok(Self {
            disks: Disks::new_with_refreshed_list_specifics(refresh_kind())?,
            wanted: config.drives.iter().map(|d| normalize(d)).collect(),
            previous: HashMap::new(),
            last_scan: Instant::now(),
        })
    }
}

impl Source for DiskSource {
    fn sample(&mut self, elapsed: Duration, metrics: &mut Metrics) {
        if self.last_scan.elapsed() >= RESCAN {
            self.last_scan = Instant::now();
            self.disks.refresh_specifics(true, refresh_kind());
        } else {
            for disk in self.disks.iter_mut() {
                disk.refresh_specifics(refresh_kind());
            }
        }

        let (mut read, mut written) = (0, 0);
        let mut current = HashMap::new();
        let mut drives = Vec::new();
        for disk in self.disks.iter() {
            let name = normalize(&disk.mount_point().to_string_lossy());
            if !self.wanted.is_empty() && !self.wanted.contains(&name) {
                continue;
            }
            let usage = disk.usage();
            let totals = (usage.total_read_bytes, usage.total_written_bytes);
            // Una unidad recién vista no tiene referencia: aporta 0.
            let before = self.previous.get(&name).copied().unwrap_or(totals);
            read += totals.0.saturating_sub(before.0);
            written += totals.1.saturating_sub(before.1);
            current.insert(name.clone(), totals);
            drives.push(Drive {
                name,
                free: disk.available_space(),
                total: disk.total_space(),
            });
        }
        drives.sort_by(|a, b| a.name.cmp(&b.name));
        self.previous = current;

        let disk = metrics.disk.get_or_insert_default();
        disk.read = rate(read, elapsed);
        disk.write = rate(written, elapsed);
        disk.read_history.push(disk.read);
        disk.write_history.push(disk.write);
        disk.drives = drives;
    }
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn drive_names_are_normalized() {
        for name in ["C:\\", "c:", "c", "C:/"] {
            assert_eq!(normalize(name), "C:");
        }
    }
}
