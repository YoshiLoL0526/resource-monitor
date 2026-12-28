//! Temperatura de la CPU, leída de LibreHardwareMonitor.
//!
//! Windows no la ofrece sin un driver de kernel. En lugar de instalar uno y
//! exigir permisos de administrador, se consulta el servidor web local de
//! LibreHardwareMonitor cuando está abierto (Options → Remote Web Server).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;

use super::Error;

const TIMEOUT: Duration = Duration::from_millis(800);
/// Espera entre intentos mientras no hay servidor.
const RETRY: Duration = Duration::from_secs(10);
const MAX_RESPONSE: u64 = 8 * 1024 * 1024;

/// Consulta en un hilo propio, para que un servidor lento no retrase el resto
/// de métricas. El hilo termina al soltar este valor.
pub struct CpuTemperature {
    latest: Arc<Mutex<Option<f32>>>,
    _stop: Sender<()>,
}

impl CpuTemperature {
    /// `server` es `host:puerto`.
    pub fn new(server: &str, interval: Duration) -> Result<Self, Error> {
        let latest = Arc::new(Mutex::new(None));
        let output = Arc::clone(&latest);
        let server = server.to_owned();
        let (stop, stopped) = channel::<()>();
        std::thread::Builder::new()
            .name("cpu-temperature".into())
            .spawn(move || {
                loop {
                    let value = fetch(&server).ok().flatten();
                    *output.lock().unwrap_or_else(PoisonError::into_inner) = value;
                    let wait = if value.is_some() { interval } else { RETRY };
                    if stopped.recv_timeout(wait) != Err(RecvTimeoutError::Timeout) {
                        return;
                    }
                }
            })?;
        Ok(Self {
            latest,
            _stop: stop,
        })
    }

    pub fn latest(&self) -> Option<f32> {
        *self.latest.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn fetch(server: &str) -> Result<Option<f32>, Error> {
    let stream = server
        .to_socket_addrs()?
        .find_map(|address| TcpStream::connect_timeout(&address, TIMEOUT).ok())
        .ok_or("sin conexión")?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    // En un solo envío: hay servidores que no esperan al resto de la petición.
    let request = format!(
        "GET /data.json HTTP/1.1\r\nHost: {server}\r\n\
         Accept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
    (&stream).write_all(request.as_bytes())?;
    let mut response = Vec::new();
    stream.take(MAX_RESPONSE).read_to_end(&mut response)?;
    if !response.starts_with(b"HTTP/1.1 200") {
        return Err("respuesta inesperada".into());
    }
    let body = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("respuesta incompleta")?
        + 4;
    let json: Value = serde_json::from_slice(&response[body..])?;
    Ok(cpu_temperature(&json))
}

/// Sensores preferidos, de mejor a peor. `Tctl` a solas puede incluir un
/// desfase respecto a la temperatura real, así que va después de los demás.
const PREFERRED: [&str; 5] = [
    "Core (Tctl/Tdie)",
    "Core (Tdie)",
    "CPU Package",
    "Core (Tctl)",
    "Core Average",
];

fn cpu_temperature(root: &Value) -> Option<f32> {
    let mut sensors = Vec::new();
    collect(root, &mut sensors);
    PREFERRED
        .iter()
        .find_map(|name| sensors.iter().find(|(text, _)| text == name))
        .or(sensors.first())
        .map(|(_, value)| *value)
}

fn collect<'a>(node: &'a Value, sensors: &mut Vec<(&'a str, f32)>) {
    let text = |key| node.get(key).and_then(Value::as_str).unwrap_or_default();
    let id = text("SensorId");
    let is_cpu = id.starts_with("/amdcpu/") || id.starts_with("/intelcpu/");
    // "Distance to TjMax" es un margen, no una temperatura.
    if is_cpu && id.contains("/temperature/") && !text("Text").contains("Distance") {
        let value = node
            .get("RawValue")
            .and_then(Value::as_f64)
            .map(|v| v as f32)
            .or_else(|| parse_formatted(text("Value")));
        if let Some(value) = value.filter(|v| (1.0..150.0).contains(v)) {
            sensors.push((text("Text"), value));
        }
    }
    if let Some(children) = node.get("Children").and_then(Value::as_array) {
        for child in children {
            collect(child, sensors);
        }
    }
}

/// Versiones antiguas solo dan texto: `45.5 °C`, o `45,5 °C` según el idioma.
fn parse_formatted(text: &str) -> Option<f32> {
    let (number, unit) = text.split_once(' ')?;
    let value: f32 = number.replace(',', ".").parse().ok()?;
    if unit.contains('F') {
        Some((value - 32.0) / 1.8)
    } else {
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Instant;

    const AMD: &str = r#"{"id":0,"Text":"Sensor","Children":[{"Text":"PC","Children":[
        {"Text":"AMD Ryzen 5 5500","HardwareId":"/amdcpu/0","Children":[
            {"Text":"Temperatures","Children":[
                {"Text":"CCD1 (Tdie)","SensorId":"/amdcpu/0/temperature/3","Type":"Temperature","Value":"50,0 °C","RawValue":50.0,"Children":[]},
                {"Text":"Core (Tctl/Tdie)","SensorId":"/amdcpu/0/temperature/2","Type":"Temperature","Value":"61,3 °C","RawValue":61.25,"Children":[]}]},
            {"Text":"Load","Children":[
                {"Text":"CPU Total","SensorId":"/amdcpu/0/load/0","Type":"Load","Value":"12 %","RawValue":12.0,"Children":[]}]}]},
        {"Text":"GPU","Children":[
            {"Text":"GPU Core","SensorId":"/gpu-nvidia/0/temperature/0","Type":"Temperature","RawValue":70.0,"Children":[]}]}]}]}"#;

    #[test]
    fn best_cpu_sensor_is_chosen() {
        assert_eq!(
            cpu_temperature(&serde_json::from_str(AMD).unwrap()),
            Some(61.25)
        );

        let intel = r#"{"Children":[
            {"Text":"CPU Core #1 Distance to TjMax","SensorId":"/intelcpu/0/temperature/9","RawValue":40.0},
            {"Text":"CPU Core #1","SensorId":"/intelcpu/0/temperature/0","Value":"55,5 °C"},
            {"Text":"CPU Package","SensorId":"/intelcpu/0/temperature/1","RawValue":"NaN","Value":"58.0 °C"}]}"#;
        assert_eq!(
            cpu_temperature(&serde_json::from_str(intel).unwrap()),
            Some(58.0)
        );
        assert_eq!(cpu_temperature(&serde_json::from_str("{}").unwrap()), None);
        assert_eq!(parse_formatted("212.0 °F"), Some(100.0));
    }

    /// Servidor local que responde como LibreHardwareMonitor.
    #[test]
    fn temperature_is_read_over_http() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut request = [0; 1024];
                let n = stream.read(&mut request).unwrap();
                assert!(request[..n].starts_with(b"GET /data.json "));
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{AMD}",
                    AMD.len()
                )
                .unwrap();
            }
        });
        let source = CpuTemperature::new(&address, Duration::from_millis(50)).unwrap();
        let start = Instant::now();
        let value = loop {
            let value = source.latest();
            if value.is_some() || start.elapsed() > Duration::from_secs(5) {
                break value;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(value, Some(61.25));
    }
}
