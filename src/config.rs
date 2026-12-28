//! Configuración del usuario (`config.toml`) y estado del widget (`state.toml`),
//! ambos en `%APPDATA%\resource-monitor`.
//!
//! Al guardar desde los ajustes solo se modifican las claves que han cambiado,
//! para conservar los comentarios. Lo que cambia solo (la posición) va en
//! `state.toml`.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::win::Dock;
use serde::{Deserialize, Serialize};
use toml_edit::{Array, DocumentMut, Item, TableLike, Value};

pub const TEMPLATE: &str = r#"# Configuración de Resource Monitor.
# Los cambios se aplican al guardar el archivo.

# Métricas visibles, de arriba abajo. Quita una para ocultarla.
# Opciones: "cpu", "ram", "gpu", "network", "disk"
metrics = ["cpu", "ram", "gpu", "network", "disk"]

# Milisegundos entre lecturas (de 250 a 60000).
interval_ms = 1000

# Opacidad del fondo (de 0.1 a 1.0).
opacity = 0.85

# "system" = como Windows, "dark" (oscuro) o "light" (claro).
theme = "system"

# true = CPU, RAM y GPU con el color de acento de Windows en vez de uno propio.
accent = false

# Transiciones suaves en las barras.
animations = true

# Tamaño del widget (de 0.5 a 3.0).
scale = 1.0

# "top" = siempre visible, "normal" = como cualquier ventana, "bottom" = al fondo.
level = "top"

# true = los clics atraviesan el widget. Se desactiva aquí o desde la bandeja.
click_through = false

# true = pegado a un borde, se esconde y solo deja una pestaña; se muestra al
# llevar el cursor hasta ella. Arriba y abajo es una barra horizontal. Mientras
# está pegado, siempre queda por encima.
auto_hide = false

[alerts]
# Colorea en rojo los valores que alcanzan estos límites.
enabled = true
# Porcentaje de CPU, RAM, GPU y espacio ocupado en disco.
usage = 90
# Grados centígrados de CPU y GPU.
temperature = 85

[cpu]
# La temperatura de la CPU se lee de LibreHardwareMonitor si está abierto y con
# "Options > Remote Web Server" activado. Vacío = no consultarla.
temperature_server = "127.0.0.1:8085"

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

impl Metric {
    pub const ALL: [Self; 5] = [Self::Cpu, Self::Ram, Self::Gpu, Self::Network, Self::Disk];

    fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Ram => "ram",
            Self::Gpu => "gpu",
            Self::Network => "network",
            Self::Disk => "disk",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Top,
    Normal,
    Bottom,
}

impl Level {
    fn key(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Normal => "normal",
            Self::Bottom => "bottom",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Dark,
    Light,
}

impl Theme {
    fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AlertsConfig {
    pub enabled: bool,
    pub usage: u8,
    pub temperature: u8,
}

impl Default for AlertsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            usage: 90,
            temperature: 85,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CpuConfig {
    pub temperature_server: String,
}

impl Default for CpuConfig {
    fn default() -> Self {
        Self {
            temperature_server: "127.0.0.1:8085".into(),
        }
    }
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
    pub theme: Theme,
    pub accent: bool,
    pub animations: bool,
    pub scale: f32,
    pub level: Level,
    pub click_through: bool,
    pub auto_hide: bool,
    pub alerts: AlertsConfig,
    pub cpu: CpuConfig,
    pub network: NetworkConfig,
    pub disk: DiskConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            metrics: Metric::ALL.to_vec(),
            interval_ms: 1000,
            opacity: 0.85,
            level: Level::Top,
            click_through: false,
            auto_hide: false,
            theme: Theme::System,
            accent: false,
            animations: true,
            scale: 1.0,
            alerts: AlertsConfig::default(),
            cpu: CpuConfig::default(),
            network: NetworkConfig::default(),
            disk: DiskConfig::default(),
        }
    }
}

impl Config {
    fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let mut config: Self = toml::from_str(text)?;
        config.opacity = config.opacity.clamp(0.1, 1.0);
        config.scale = config.scale.clamp(0.5, 3.0);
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

    /// Lee la configuración. `None` si el archivo no existe; `Err` con el
    /// mensaje que hay que mostrar si no se puede usar.
    pub fn read(path: &Path) -> Result<Option<Self>, String> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map(Some).map_err(|e| {
                let line = e
                    .span()
                    .map_or(1, |s| text[..s.start].matches('\n').count() + 1);
                format!("config.toml, línea {line}: {}", e.message())
            }),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("No se pudo leer config.toml: {e}")),
        }
    }

    /// Carga inicial: crea la plantilla si falta y, ante un error, usa los
    /// valores por defecto.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match Self::read(path) {
            Ok(Some(config)) => (config, None),
            Ok(None) => {
                let error = write(path, TEMPLATE).err();
                (
                    Self::default(),
                    error.map(|e| format!("No se pudo crear config.toml: {e}")),
                )
            }
            Err(message) => (Self::default(), Some(message)),
        }
    }

    /// Guarda solo las claves que difieren del archivo. Si el archivo no es
    /// válido falla sin tocarlo.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => TEMPLATE.to_owned(),
            Err(e) => return Err(e.to_string()),
        };
        write(path, &self.edit(&text)?).map_err(|e| e.to_string())
    }

    fn edit(&self, text: &str) -> Result<String, String> {
        let old = Self::parse(text).map_err(|e| e.message().to_owned())?;
        let mut doc: DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
        let root = doc.as_table_mut();
        if old.metrics != self.metrics {
            let list: Array = self.metrics.iter().map(|m| m.key()).collect();
            set(root, "metrics", list);
        }
        if old.interval_ms != self.interval_ms {
            set(root, "interval_ms", self.interval_ms as i64);
        }
        if old.opacity != self.opacity {
            set(root, "opacity", two_decimals(self.opacity));
        }
        if old.level != self.level {
            set(root, "level", self.level.key());
        }
        if old.click_through != self.click_through {
            set(root, "click_through", self.click_through);
        }
        if old.auto_hide != self.auto_hide {
            set(root, "auto_hide", self.auto_hide);
        }
        if old.theme != self.theme {
            set(root, "theme", self.theme.key());
        }
        if old.accent != self.accent {
            set(root, "accent", self.accent);
        }
        if old.animations != self.animations {
            set(root, "animations", self.animations);
        }
        if old.scale != self.scale {
            set(root, "scale", two_decimals(self.scale));
        }
        if old.alerts != self.alerts {
            let table = section(root, "alerts")?;
            if old.alerts.enabled != self.alerts.enabled {
                set(table, "enabled", self.alerts.enabled);
            }
            if old.alerts.usage != self.alerts.usage {
                set(table, "usage", i64::from(self.alerts.usage));
            }
            if old.alerts.temperature != self.alerts.temperature {
                set(table, "temperature", i64::from(self.alerts.temperature));
            }
        }
        if old.cpu != self.cpu {
            let table = section(root, "cpu")?;
            set(
                table,
                "temperature_server",
                self.cpu.temperature_server.as_str(),
            );
        }
        if old.network != self.network {
            let table = section(root, "network")?;
            set(table, "interface", self.network.interface.as_str());
        }
        if old.disk != self.disk {
            let list: Array = self.disk.drives.iter().map(String::as_str).collect();
            set(section(root, "disk")?, "drives", list);
        }
        Ok(doc.to_string())
    }

    /// Vuelve a la plantilla y deja el archivo anterior en `config.toml.bak`.
    pub fn reset(path: &Path) -> std::io::Result<()> {
        if path.exists() {
            fs::copy(path, path.with_extension("toml.bak"))?;
        }
        write(path, TEMPLATE)
    }
}

/// Evita escribir 0.8500000238418579.
fn two_decimals(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

fn section<'a>(
    root: &'a mut toml_edit::Table,
    name: &str,
) -> Result<&'a mut dyn TableLike, String> {
    root.entry(name)
        .or_insert(toml_edit::table())
        .as_table_like_mut()
        .ok_or_else(|| format!("`{name}` no es una sección"))
}

/// Cambia un valor conservando el comentario que tenga al lado.
fn set(table: &mut dyn TableLike, key: &str, value: impl Into<Value>) {
    let mut value = value.into();
    match table.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        None => {
            table.insert(key, Item::Value(value));
        }
    }
}

/// Escribe en un archivo temporal y lo renombra: un corte a medias no deja
/// el archivo incompleto.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension("toml.tmp");
    fs::write(&temp, text)?;
    fs::rename(&temp, path)
}

/// Estado que el propio widget guarda entre ejecuciones.
/// La posición está en píxeles físicos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub position: Option<[f32; 2]>,
    /// Tamaño en puntos, para abrir la ventana ya con él.
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub compact: bool,
    pub dock: Dock,
}

impl State {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        write(path, &text)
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
    use crate::win::Horizontal;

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
    fn saving_changes_only_modified_keys() {
        let text = "# mío\ninterval_ms = 500 # rápido\n\n[disk]\ndrives = ['c'] # solo C\n";
        let mut c = Config::parse(text).unwrap();
        assert_eq!(c.edit(text).unwrap(), text);

        c.interval_ms = 2000;
        c.opacity = 0.7;
        c.metrics = vec![Metric::Gpu];
        c.click_through = true;
        c.level = Level::Bottom;
        c.network.interface = "Wi-Fi".into();
        c.theme = Theme::Light;
        c.auto_hide = true;
        c.accent = true;
        c.animations = false;
        c.scale = 1.25;
        c.alerts.usage = 75;
        c.cpu.temperature_server = String::new();
        let saved = c.edit(text).unwrap();
        assert!(saved.contains("# mío\ninterval_ms = 2000 # rápido"));
        assert!(saved.contains("drives = ['c'] # solo C"));
        assert!(saved.contains("opacity = 0.7\n"));
        assert_eq!(Config::parse(&saved).unwrap(), c);
    }

    #[test]
    fn broken_file_is_not_overwritten_but_can_be_reset() {
        let dir = temp_dir("reset");
        let path = dir.join("config.toml");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, "esto no es toml").unwrap();
        assert!(Config::default().save(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "esto no es toml");

        Config::reset(&path).unwrap();
        assert_eq!(Config::read(&path), Ok(Some(Config::default())));
        let backup = fs::read_to_string(dir.join("config.toml.bak")).unwrap();
        assert_eq!(backup, "esto no es toml");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn state_round_trips() {
        let dir = temp_dir("state");
        let path = dir.join("state.toml");
        assert_eq!(State::load(&path), State::default());
        let state = State {
            position: Some([-120.0, 33.5]),
            width: Some(184.0),
            height: Some(110.0),
            compact: true,
            dock: Dock {
                horizontal: Some(Horizontal::Right),
                vertical: None,
            },
        };
        state.save(&path).unwrap();
        assert_eq!(State::load(&path), state);
        // Archivo de una versión anterior, solo con la posición.
        fs::write(&path, "position = [1.0, 2.0]").unwrap();
        assert_eq!(State::load(&path).position, Some([1.0, 2.0]));
        fs::remove_dir_all(dir).unwrap();
    }
}
