//! GPU de cualquier marca mediante DXGI (memoria total) y los contadores de
//! rendimiento de Windows, los mismos que usa el Administrador de tareas.

use std::collections::HashMap;
use std::ptr::{null, null_mut};

use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};
use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
    PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};

use crate::collector::Error;
use crate::metrics::Gpu;

/// Por debajo de esto la GPU es integrada y usa la RAM del sistema.
const MIN_DEDICATED: u64 = 1 << 30;

struct Adapter {
    /// Como aparece en los contadores: `luid_0x00000000_0x0000E7E2`.
    luid: String,
    dedicated: u64,
    shared: u64,
}

/// La GPU con más memoria dedicada, sin contar las emuladas por software.
fn main_adapter() -> Result<Adapter, Error> {
    // SAFETY: llamadas COM sin punteros propios; las interfaces se liberan solas.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .filter_map(|adapter| adapter.GetDesc1().ok())
            .filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            .map(|d| Adapter {
                luid: format!(
                    "luid_0x{:08X}_0x{:08X}",
                    d.AdapterLuid.HighPart, d.AdapterLuid.LowPart
                ),
                dedicated: d.DedicatedVideoMemory as u64,
                shared: d.SharedSystemMemory as u64,
            })
            .max_by_key(|a| a.dedicated)
            .ok_or_else(|| "no hay ninguna GPU".into())
    }
}

struct Query(PDH_HQUERY);

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: el handle es válido y solo se cierra aquí.
        unsafe { PdhCloseQuery(self.0) };
    }
}

pub struct Counters {
    query: Query,
    engines: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    adapter: Adapter,
    integrated: bool,
}

fn check(status: u32) -> Result<(), Error> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("error de PDH {status:#x}").into())
    }
}

fn add(query: &Query, path: &str) -> Result<PDH_HCOUNTER, Error> {
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let mut counter = null_mut();
    // SAFETY: `path` termina en cero y `counter` es un destino válido.
    check(unsafe { PdhAddEnglishCounterW(query.0, path.as_ptr(), 0, &mut counter) })?;
    Ok(counter)
}

impl Counters {
    pub fn new() -> Result<Self, Error> {
        let adapter = main_adapter()?;
        let integrated = adapter.dedicated < MIN_DEDICATED;
        let mut handle = null_mut();
        // SAFETY: `handle` es un destino válido.
        check(unsafe { PdhOpenQueryW(null(), 0, &mut handle) })?;
        let query = Query(handle);
        let engines = add(&query, r"\GPU Engine(*)\Utilization Percentage")?;
        let memory = add(
            &query,
            if integrated {
                r"\GPU Adapter Memory(*)\Shared Usage"
            } else {
                r"\GPU Adapter Memory(*)\Dedicated Usage"
            },
        )?;
        // El uso es una diferencia entre dos lecturas: esta es la de referencia.
        // SAFETY: la consulta es válida.
        check(unsafe { PdhCollectQueryData(query.0) })?;
        Ok(Self {
            query,
            engines,
            memory,
            adapter,
            integrated,
        })
    }

    pub fn read(&mut self, gpu: &mut Gpu) -> Result<(), Error> {
        // SAFETY: la consulta sigue abierta mientras exista `self`.
        check(unsafe { PdhCollectQueryData(self.query.0) })?;
        let used: f64 = values(self.memory)?
            .iter()
            .filter(|(name, _)| belongs_to(name, &self.adapter.luid))
            .map(|(_, value)| value)
            .sum();
        // Si todavía no hay dos lecturas válidas, el uso es 0.
        let engines = values(self.engines).unwrap_or_default();
        gpu.percent = busiest_engine(&engines, &self.adapter.luid);
        gpu.vram_used = used as u64;
        gpu.vram_total = if self.integrated {
            self.adapter.shared
        } else {
            self.adapter.dedicated
        };
        gpu.temperature = None;
        gpu.watts = None;
        gpu.fan_percent = None;
        Ok(())
    }
}

/// Todas las instancias de un contador con comodín.
fn values(counter: PDH_HCOUNTER) -> Result<Vec<(String, f64)>, Error> {
    let mut bytes = 0;
    let mut count = 0;
    // Entre pedir el tamaño y leer pueden aparecer procesos nuevos: se reintenta.
    for _ in 0..4 {
        let item = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let mut buffer =
            vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(item)];
        let target = if buffer.is_empty() {
            null_mut()
        } else {
            buffer.as_mut_ptr()
        };
        // SAFETY: `buffer` tiene al menos `bytes` bytes, bien alineados.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, target)
        };
        if status == PDH_MORE_DATA {
            continue;
        }
        check(status)?;
        return Ok(buffer
            .iter()
            .take(count as usize)
            .filter(|i| {
                [PDH_CSTATUS_VALID_DATA, PDH_CSTATUS_NEW_DATA].contains(&i.FmtValue.CStatus)
            })
            // SAFETY: PDH deja en cada elemento un nombre acabado en cero, dentro de
            // `buffer`, y un valor `double`, que es el formato pedido.
            .map(|i| unsafe {
                let name = windows::core::PCWSTR(i.szName)
                    .to_string()
                    .unwrap_or_default();
                (name, i.FmtValue.Anonymous.doubleValue)
            })
            .collect());
    }
    Err("los contadores cambian demasiado rápido".into())
}

fn belongs_to(instance: &str, luid: &str) -> bool {
    instance
        .to_ascii_lowercase()
        .contains(&luid.to_ascii_lowercase())
}

/// Hay una instancia por proceso y motor (3D, vídeo, copia…). Como el
/// Administrador de tareas: se suma cada motor y se toma el más ocupado.
fn busiest_engine(instances: &[(String, f64)], luid: &str) -> f32 {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    for (name, value) in instances {
        if belongs_to(name, luid)
            && let Some(start) = name.find("_phys_")
        {
            *engines.entry(&name[start..]).or_default() += value;
        }
    }
    engines.into_values().fold(0.0, f64::max).min(100.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_are_added_per_engine() {
        let luid = "luid_0x00000000_0x0000E7E2";
        let item = |pid: u32, rest: &str, v| (format!("pid_{pid}_{rest}"), v);
        let list = [
            item(
                1,
                "luid_0x00000000_0x0000E7E2_phys_0_eng_0_engtype_3D",
                30.0,
            ),
            item(
                2,
                "luid_0x00000000_0x0000e7e2_phys_0_eng_0_engtype_3D",
                15.0,
            ),
            item(
                1,
                "luid_0x00000000_0x0000E7E2_phys_0_eng_5_engtype_Copy",
                20.0,
            ),
            item(
                3,
                "luid_0x00000000_0x00011848_phys_0_eng_0_engtype_3D",
                99.0,
            ),
        ];
        assert_eq!(busiest_engine(&list, luid), 45.0);
        assert_eq!(busiest_engine(&[], luid), 0.0);
    }

    /// Contrasta los contadores con NVML cuando hay una tarjeta NVIDIA.
    #[test]
    fn counters_agree_with_nvml() {
        let Ok(mut counters) = Counters::new() else {
            return; // Máquina sin GPU.
        };
        std::thread::sleep(std::time::Duration::from_millis(1000));
        let mut gpu = Gpu::default();
        counters.read(&mut gpu).unwrap();
        assert!(gpu.vram_total > 0);
        assert!((0.0..=100.0).contains(&gpu.percent));
        let mut reference = Gpu::default();
        if let Ok(nvml) = nvml_wrapper::Nvml::init()
            && super::super::nvidia::read(&nvml, &mut reference).is_ok()
        {
            println!(
                "contadores: {:.0} % {} MB de {} MB | NVML: {:.0} % {} MB de {} MB",
                gpu.percent,
                gpu.vram_used >> 20,
                gpu.vram_total >> 20,
                reference.percent,
                reference.vram_used >> 20,
                reference.vram_total >> 20
            );
            assert!(gpu.vram_total.abs_diff(reference.vram_total) < 1 << 30);
            assert!(gpu.vram_used.abs_diff(reference.vram_used) < 1 << 30);
        }
    }
}
