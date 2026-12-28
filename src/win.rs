//! Llamadas a Win32: monitores, posición de la ventana e instancia única.
//!
//! Se trabaja en píxeles físicos, válidos aunque los monitores tengan
//! escalas distintas.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::Thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, POINT, RECT, WAIT_OBJECT_0,
};
use windows_sys::Win32::Graphics::Dwm::{
    DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, OpenMutexW,
    SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForMultipleObjects,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, GWL_EXSTYLE, GetCursorInfo, GetWindowLongW, GetWindowRect,
    HWND_TOPMOST, IsIconic, MONITORINFOF_PRIMARY, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos, WS_EX_TOPMOST,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    fn contains(self, p: POINT) -> bool {
        (self.left..self.right).contains(&p.x) && (self.top..self.bottom).contains(&p.y)
    }
}

impl From<RECT> for Area {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    /// Zona útil, sin la barra de tareas.
    pub work: Area,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` tiene el tamaño declarado en cbSize; un monitor inválido da error.
    (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then_some(info)
}

/// Verdadero mientras se mantenga pulsado un botón del ratón, aunque el
/// arrastre lo lleve Windows y la ventana no reciba los eventos.
pub fn mouse_button_down() -> bool {
    [VK_LBUTTON, VK_RBUTTON]
        // SAFETY: solo consulta el estado de una tecla.
        .map(|key| unsafe { GetAsyncKeyState(i32::from(key)) } < 0)
        .contains(&true)
}

/// Posición del cursor, o `None` si está oculto, como en los juegos que lo
/// capturan para mover la cámara.
fn cursor() -> Option<POINT> {
    let mut info = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` tiene el tamaño declarado en cbSize.
    let ok = unsafe { GetCursorInfo(&mut info) } != 0;
    (ok && info.flags == CURSOR_SHOWING).then_some(info.ptScreenPos)
}

/// Colores de acento de Windows, del más claro al más oscuro.
pub fn accent_palette() -> Option<Vec<u8>> {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
    let value = windows_registry::CURRENT_USER
        .open(key)
        .and_then(|key| key.get_value("AccentPalette"));
    value.ok().map(|v| v.to_vec())
}

/// Vigila si el cursor está en una zona de la pantalla. Hace falta porque una
/// ventana que deja pasar los clics no recibe eventos del ratón.
pub struct CursorWatch {
    shared: Arc<WatchState>,
    thread: Thread,
}

#[derive(Default)]
struct WatchState {
    zone: Mutex<Option<Area>>,
    inside: AtomicBool,
}

impl CursorWatch {
    const PERIOD: Duration = Duration::from_millis(50);

    /// `on_change` se llama desde otro hilo cuando el cursor entra o sale.
    pub fn new(on_change: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(WatchState::default());
        let state = shared.clone();
        let handle = std::thread::Builder::new()
            .name("cursor".into())
            .spawn(move || {
                loop {
                    let zone = *state.zone.lock().unwrap_or_else(PoisonError::into_inner);
                    let inside = zone.is_some_and(|z| cursor().is_some_and(|p| z.contains(p)));
                    if state.inside.swap(inside, Ordering::Relaxed) != inside {
                        on_change();
                    }
                    if zone.is_some() {
                        std::thread::sleep(Self::PERIOD);
                    } else {
                        // Sin nada que vigilar no gasta CPU.
                        std::thread::park();
                    }
                }
            })?;
        Ok(Self {
            shared,
            thread: handle.thread().clone(),
        })
    }

    pub fn set_zone(&self, zone: Option<Area>) {
        let mut current = self
            .shared
            .zone
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *current != zone {
            *current = zone;
            self.thread.unpark();
        }
    }

    pub fn inside(&self) -> bool {
        self.shared.inside.load(Ordering::Relaxed)
    }
}

/// Monitores conectados; el principal va primero.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        // SAFETY: `list` es el puntero al Vec que pasa `monitors`, vivo durante la enumeración.
        let list = unsafe { &mut *(list as *mut Vec<Monitor>) };
        if let Some(info) = monitor_info(m) {
            list.push(Monitor {
                work: info.rcWork.into(),
                width: info.rcMonitor.right - info.rcMonitor.left,
                height: info.rcMonitor.bottom - info.rcMonitor.top,
                primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        1
    }
    let mut list: Vec<Monitor> = Vec::new();
    // SAFETY: la enumeración es síncrona, así que el puntero a `list` sigue vivo.
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(add), &raw mut list as LPARAM) };
    list.sort_by_key(|m| !m.primary);
    list
}

/// Ventana principal del widget. Solo se usa desde el hilo de la interfaz.
#[derive(Clone, Copy)]
pub struct Window(pub HWND);

impl Window {
    /// Posición y tamaño, o `None` si está minimizada.
    pub fn area(self) -> Option<Area> {
        let mut rect = RECT::default();
        // SAFETY: con un handle inválido estas funciones solo devuelven error.
        let ok = unsafe { IsIconic(self.0) == 0 && GetWindowRect(self.0, &mut rect) != 0 };
        ok.then(|| rect.into())
    }

    pub fn move_to(self, [x, y]: [i32; 2]) {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: igual que en `area`.
        unsafe { SetWindowPos(self.0, null_mut(), x, y, 0, 0, flags) };
    }

    pub fn set_area(self, [x, y]: [i32; 2], [width, height]: [i32; 2]) {
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: igual que en `area`.
        unsafe { SetWindowPos(self.0, null_mut(), x, y, width, height, flags) };
    }

    /// Quita el borde, la sombra y las esquinas redondeadas que Windows 11 añade por su
    /// cuenta: el panel ya dibuja los suyos, y escondido no debe quedar rastro.
    pub fn remove_system_frame(self) {
        let set = |attribute: i32, value: u32| {
            // SAFETY: el puntero y el tamaño son los de `value`. Windows 10 no
            // conoce estos atributos y solo devuelve error.
            unsafe {
                DwmSetWindowAttribute(
                    self.0,
                    attribute as u32,
                    (&raw const value).cast(),
                    size_of::<u32>() as u32,
                );
            }
        };
        set(DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE);
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND as u32);
        // Sin esto quedaría la sombra.
        set(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED as u32);
    }

    /// Vuelve a poner la ventana por encima de las demás si dejó de estarlo:
    /// Windows u otro programa pueden quitarle ese estado sin avisar.
    pub fn keep_on_top(self) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: igual que en `area`.
        unsafe {
            if GetWindowLongW(self.0, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST == 0 {
                SetWindowPos(self.0, HWND_TOPMOST, 0, 0, 0, 0, flags);
            }
        }
    }

    /// Zona útil del monitor que más ocupa, o del más cercano.
    pub fn work_area(self) -> Option<Area> {
        // SAFETY: igual que en `area`.
        monitor_info(unsafe { MonitorFromWindow(self.0, MONITOR_DEFAULTTONEAREST) })
            .map(|info| info.rcWork.into())
    }

    /// Falso si quedó fuera de todos los monitores (p. ej. al desconectar uno).
    pub fn is_on_a_monitor(self) -> bool {
        // SAFETY: igual que en `area`.
        !unsafe { MonitorFromWindow(self.0, MONITOR_DEFAULTTONULL) }.is_null()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Horizontal {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vertical {
    Top,
    Bottom,
}

/// Bordes de la pantalla a los que está pegada la ventana. Con los dos ejes
/// es una esquina; sin ninguno, la ventana está suelta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    pub horizontal: Option<Horizontal>,
    pub vertical: Option<Vertical>,
}

impl Dock {
    pub const fn corner(horizontal: Horizontal, vertical: Vertical) -> Self {
        Self {
            horizontal: Some(horizontal),
            vertical: Some(vertical),
        }
    }

    /// Falso si la ventana está suelta.
    pub fn is_docked(self) -> bool {
        self != Self::default()
    }

    /// Bordes que quedan a menos de `distance` de la ventana, o sobrepasados.
    pub fn near(work: Area, window: Area, distance: i32) -> Self {
        let horizontal = if window.left <= work.left + distance {
            Some(Horizontal::Left)
        } else if window.right >= work.right - distance {
            Some(Horizontal::Right)
        } else {
            None
        };
        let vertical = if window.top <= work.top + distance {
            Some(Vertical::Top)
        } else if window.bottom >= work.bottom - distance {
            Some(Vertical::Bottom)
        } else {
            None
        };
        Self {
            horizontal,
            vertical,
        }
    }

    /// Dónde va una ventana de `size`; los ejes sueltos conservan `current`.
    pub fn position(self, work: Area, size: [i32; 2], current: [i32; 2]) -> [i32; 2] {
        // Si no cabe, manda el borde izquierdo o superior.
        let right = (work.right - size[0]).max(work.left);
        let bottom = (work.bottom - size[1]).max(work.top);
        [
            match self.horizontal {
                Some(Horizontal::Left) => work.left,
                Some(Horizontal::Right) => right,
                None => current[0],
            },
            match self.vertical {
                Some(Vertical::Top) => work.top,
                Some(Vertical::Bottom) => bottom,
                None => current[1],
            },
        ]
    }
}

/// Separación entre el widget y la ventana de ajustes.
const MARGIN: i32 = 16;

/// Posición para abrir una ventana de `size` junto a `widget` sin taparse:
/// a su derecha si cabe, si no a su izquierda, y si es muy ancho, debajo o
/// encima.
pub fn beside(work: Area, widget: Area, size: [i32; 2]) -> [i32; 2] {
    let right = widget.right + MARGIN;
    let left = widget.left - MARGIN - size[0];
    let below = widget.bottom + MARGIN;
    let (x, y) = if right + size[0] <= work.right {
        (right, widget.top)
    } else if left >= work.left {
        (left, widget.top)
    } else if below + size[1] <= work.bottom {
        (widget.left, below)
    } else {
        (widget.left, widget.top - MARGIN - size[1])
    };
    let last = |start: i32, end: i32, size: i32| (end - size).max(start);
    [
        x.clamp(work.left, last(work.left, work.right, size[0])),
        y.clamp(work.top, last(work.top, work.bottom, size[1])),
    ]
}

/// Nombre de un objeto de Windows propio de esta configuración, acabado en cero.
fn object_name(config: &Path, kind: &str) -> Vec<u16> {
    let mut hasher = DefaultHasher::new();
    config.hash(&mut hasher);
    format!("Local\\resource-monitor-{kind}-{:x}\0", hasher.finish())
        .encode_utf16()
        .collect()
}

/// Lo que otro proceso puede pedir al widget abierto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Signal {
    Show,
    Quit,
}

impl Signal {
    const ALL: [Self; 2] = [Self::Show, Self::Quit];

    fn name(self, config: &Path) -> Vec<u16> {
        let kind = match self {
            Self::Show => "show",
            Self::Quit => "quit",
        };
        object_name(config, kind)
    }

    /// Falso si no hay ningún widget abierto.
    pub fn send(self, config: &Path) -> bool {
        // SAFETY: el nombre termina en cero y el handle se cierra aquí mismo.
        unsafe {
            let event = OpenEventW(EVENT_MODIFY_STATE, 0, self.name(config).as_ptr());
            if event.is_null() {
                return false;
            }
            let sent = SetEvent(event) != 0;
            CloseHandle(event);
            sent
        }
    }
}

/// Marca que este es el único widget abierto con su configuración.
pub struct Instance(PathBuf);

impl Instance {
    /// `None` si ya hay otro. Los handles se mantienen hasta que termina el
    /// proceso, así que no se cierran.
    pub fn acquire(config: &Path) -> Option<Self> {
        // SAFETY: el nombre termina en cero.
        let first = unsafe {
            CreateMutexW(null(), 0, object_name(config, "instance").as_ptr());
            GetLastError() != ERROR_ALREADY_EXISTS
        };
        first.then(|| Self(config.to_owned()))
    }

    /// Avisa de las señales de otros procesos desde un hilo propio.
    pub fn listen(self, on_signal: impl Fn(Signal) + Send + 'static) -> std::io::Result<()> {
        std::thread::Builder::new()
            .name("signals".into())
            .spawn(move || {
                // SAFETY: los nombres terminan en cero; son eventos de reinicio automático.
                let events = Signal::ALL
                    .map(|s| unsafe { CreateEventW(null(), 0, 0, s.name(&self.0).as_ptr()) });
                if events.iter().any(|e| e.is_null()) {
                    return;
                }
                loop {
                    // SAFETY: `events` contiene handles válidos que no se cierran.
                    let result = unsafe {
                        WaitForMultipleObjects(events.len() as u32, events.as_ptr(), 0, INFINITE)
                    };
                    match Signal::ALL.get((result.wrapping_sub(WAIT_OBJECT_0)) as usize) {
                        Some(signal) => on_signal(*signal),
                        None => return,
                    }
                }
            })?;
        Ok(())
    }
}

/// Pide al widget abierto que se cierre y espera a que termine.
/// Falso si sigue abierto pasado `timeout`.
pub fn quit_running(config: &Path, timeout: Duration) -> bool {
    let name = object_name(config, "instance");
    let running = || {
        // SAFETY: el nombre termina en cero y el handle se cierra aquí mismo.
        unsafe {
            let mutex = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
            !mutex.is_null() && CloseHandle(mutex) != 0
        }
    };
    let start = Instant::now();
    while running() {
        if start.elapsed() > timeout {
            return false;
        }
        // Se repite por si el widget aún estaba arrancando.
        Signal::Quit.send(config);
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    const BOTTOM_RIGHT: Dock = Dock::corner(Horizontal::Right, Vertical::Bottom);

    #[test]
    fn docked_window_stays_in_its_corner_when_resized() {
        // Segundo monitor, a la izquierda del principal.
        let work = area(-1920, 0, 0, 1040);
        let position = |size| BOTTOM_RIGHT.position(work, size, [7, 7]);
        assert_eq!(position([240, 548]), [-240, 492]);
        assert_eq!(position([176, 110]), [-176, 930]);
        // Más alta que la pantalla: se ve la parte de arriba.
        assert_eq!(position([240, 2000]), [-240, 0]);
        assert_eq!(Dock::default().position(work, [1, 1], [7, 9]), [7, 9]);
    }

    #[test]
    fn dropping_near_an_edge_docks_the_window() {
        let work = area(0, 0, 1920, 1040);
        let near = |l, t| Dock::near(work, area(l, t, l + 240, t + 500), 32);
        assert_eq!(near(800, 300), Dock::default());
        assert_eq!(near(1660, 530), BOTTOM_RIGHT);
        assert_eq!(
            near(1800, 900),
            BOTTOM_RIGHT,
            "también si se pasa del borde"
        );
        assert_eq!(
            near(20, 300),
            Dock {
                horizontal: Some(Horizontal::Left),
                vertical: None
            }
        );
        assert_eq!(near(33, 33), Dock::default());
    }

    #[test]
    fn settings_open_next_to_the_widget() {
        let work = area(0, 0, 1920, 1040);
        let size = [400, 600];
        assert_eq!(beside(work, area(40, 40, 280, 588), size), [296, 40]);
        // Sin hueco a la derecha ni por debajo.
        assert_eq!(beside(work, area(1664, 476, 1904, 1024), size), [1248, 440]);
    }

    #[test]
    fn settings_open_below_or_above_a_wide_bar() {
        let work = area(0, 0, 1920, 1032);
        let size = [396, 780];
        assert_eq!(beside(work, area(380, 0, 1540, 112), size), [380, 128]);
        assert_eq!(beside(work, area(380, 920, 1540, 1032), size), [380, 124]);
    }

    #[test]
    fn there_is_a_primary_monitor() {
        assert!(monitors()[0].primary);
    }

    #[test]
    fn second_instance_is_detected() {
        let path = std::env::temp_dir().join(format!("rm-instance-{}", std::process::id()));
        assert!(!Signal::Show.send(&path), "todavía no hay nadie");
        assert!(quit_running(&path, Duration::ZERO));

        let first = Instance::acquire(&path).unwrap();
        assert!(Instance::acquire(&path).is_none());
        let (tx, rx) = std::sync::mpsc::channel();
        first
            .listen(move |signal| {
                let _ = tx.send(signal);
            })
            .unwrap();
        while !Signal::Show.send(&path) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let wait = Duration::from_secs(5);
        assert_eq!(rx.recv_timeout(wait), Ok(Signal::Show));
        // El proceso sigue vivo, así que se agota la espera.
        assert!(!quit_running(&path, Duration::from_millis(50)));
        assert_eq!(rx.recv_timeout(wait), Ok(Signal::Quit));
    }
}
