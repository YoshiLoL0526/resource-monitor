//! Configuración del usuario (`config.toml`) y estado del widget (`state.toml`),
//! ambos en `%APPDATA%\resource-monitor`.
//!
//! El programa nunca reescribe un `config.toml` existente: así se conservan
//! los comentarios. Lo que cambia solo (la posición) va en `state.toml`.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const TEMPLATE: &str = r#"# Configuración de Resource Monitor.
# Los cambios se aplican al reiniciar el widget.

# Métricas visibles, de arriba abajo. Quita una para ocultarla.
# Opciones: "cpu", "ram", "gpu", "network", "disk"
metrics = ["cpu", "ram", "gpu", "network", "disk"]

# Milisegundos entre lecturas (de 250 a 60000).
interval_ms = 1000

# Opacidad del fondo (de 0.1 a 1.0).
opacity = 0.85

# "top" = siempre visible, "normal" = como cualquier ventana, "bottom" = al fondo.
level = "top"

[network]
# Nombre del adaptador, p. ej. "Ethernet". Vacío = todos los físicos.
interface = ""

[disk]
# Unidades a mostrar, p. ej. ["C:", "D:"]. Vacío = todas.
drives = []
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Metric {
    Cpu,
    Ram,
    Gpu,
    Network,
    Disk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Top,
    Normal,
    Bottom,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetworkConfig {
    pub interface: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiskConfig {
    pub drives: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub metrics: Vec<Metric>,
    pub interval_ms: u64,
    pub opacity: f32,
    pub level: Level,
    pub network: NetworkConfig,
    pub disk: DiskConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            metrics: vec![
                Metric::Cpu,
                Metric::Ram,
                Metric::Gpu,
                Metric::Network,
                Metric::Disk,
            ],
            interval_ms: 1000,
            opacity: 0.85,
            level: Level::Top,
            network: NetworkConfig::default(),
            disk: DiskConfig::default(),
        }
    }
}

impl Config {
    fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let mut config: Self = toml::from_str(text)?;
        config.opacity = config.opacity.clamp(0.1, 1.0);
        let mut seen = Vec::new();
        config.metrics.retain(|m| {
            let new = !seen.contains(m);
            seen.push(*m);
            new
        });
        Ok(config)
    }

    pub fn interval(&self) -> Duration {
        Duration::from_millis(self.interval_ms.clamp(250, 60_000))
    }

    /// Lee la configuración; si no existe, crea la plantilla. Ante un error
    /// devuelve los valores por defecto y el mensaje que hay que mostrar.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match fs::read_to_string(path) {
            Ok(text) => match Self::parse(&text) {
                Ok(config) => (config, None),
                Err(e) => {
                    let line = e
                        .span()
                        .map_or(1, |s| text[..s.start].matches('\n').count() + 1);
                    let message = format!("config.toml, línea {line}: {}", e.message());
                    (Self::default(), Some(message))
                }
            },
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let error = create(path).err();
                (
                    Self::default(),
                    error.map(|e| format!("No se pudo crear config.toml: {e}")),
                )
            }
            Err(e) => (
                Self::default(),
                Some(format!("No se pudo leer config.toml: {e}")),
            ),
        }
    }
}

fn create(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::File::create_new(path)?.write_all(TEMPLATE.as_bytes())
}

/// Estado que el propio widget guarda entre ejecuciones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub position: Option<[f32; 2]>,
}

impl State {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        fs::write(path, text)
    }
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
}

impl Paths {
    pub fn new() -> Self {
        let dir = std::env::var_os("APPDATA")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join("resource-monitor");
        Self {
            config: dir.join("config.toml"),
            state: dir.join("state.toml"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rm-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn template_matches_defaults() {
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
    }

    #[test]
    fn partial_config_is_completed_and_sanitized() {
        let c = Config::parse("metrics=['gpu','cpu','gpu']\nopacity=7.0\ninterval_ms=1").unwrap();
        assert_eq!(c.metrics, [Metric::Gpu, Metric::Cpu]);
        assert_eq!(c.opacity, 1.0);
        assert_eq!(c.interval(), Duration::from_millis(250));
        assert_eq!(c.level, Level::Top);
    }

    #[test]
    fn first_run_creates_template_and_errors_keep_the_file() {
        let dir = temp_dir("config");
        let path = dir.join("config.toml");
        assert_eq!(Config::load(&path), (Config::default(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), TEMPLATE);

        let broken = "interval_ms = 500\nopacidad = 0.5\n";
        fs::write(&path, broken).unwrap();
        let (config, error) = Config::load(&path);
        assert_eq!(config, Config::default());
        assert!(error.unwrap().contains("línea 2"));
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn state_round_trips() {
        let dir = temp_dir("state");
        let path = dir.join("state.toml");
        assert_eq!(State::load(&path), State::default());
        let state = State {
            position: Some([-120.0, 33.5]),
        };
        state.save(&path).unwrap();
        assert_eq!(State::load(&path), state);
        fs::remove_dir_all(dir).unwrap();
    }
}
