//! Llamadas a Win32: monitores, posición de la ventana e instancia única.
//!
//! Se trabaja en píxeles físicos, válidos aunque los monitores tengan
//! escalas distintas.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, RECT, WAIT_OBJECT_0,
};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO,
    MonitorFromWindow,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, OpenMutexW,
    SYNCHRONIZATION_SYNCHRONIZE, SetEvent, WaitForMultipleObjects,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, IsIconic, MONITORINFOF_PRIMARY, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPos,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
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

/// Monitores conectados; el principal va primero.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        // SAFETY: `list` es el puntero al Vec que pasa `monitors`, vivo durante la enumeración.
        let list = unsafe { &mut *(list as *mut Vec<Monitor>) };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` tiene el tamaño declarado en cbSize.
        if unsafe { GetMonitorInfoW(m, &mut info) } != 0 {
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

    /// Falso si quedó fuera de todos los monitores (p. ej. al desconectar uno).
    pub fn is_on_a_monitor(self) -> bool {
        // SAFETY: igual que en `area`.
        !unsafe { MonitorFromWindow(self.0, MONITOR_DEFAULTTONULL) }.is_null()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

const MARGIN: i32 = 16;

/// Posición para dejar una ventana en una esquina de la zona útil.
pub fn corner_position(work: Area, window: Area, corner: Corner) -> [i32; 2] {
    let left = work.left + MARGIN;
    let top = work.top + MARGIN;
    let right = work.right - MARGIN - (window.right - window.left);
    let bottom = work.bottom - MARGIN - (window.bottom - window.top);
    // Si no cabe, manda la esquina superior izquierda: siempre queda visible.
    let (right, bottom) = (right.max(left), bottom.max(top));
    match corner {
        Corner::TopLeft => [left, top],
        Corner::TopRight => [right, top],
        Corner::BottomLeft => [left, bottom],
        Corner::BottomRight => [right, bottom],
    }
}

/// Posición para abrir una ventana de `size` junto a `widget` sin taparse:
/// a su derecha si cabe, y si no, a su izquierda.
pub fn beside(work: Area, widget: Area, size: [i32; 2]) -> [i32; 2] {
    let right = widget.right + MARGIN;
    let x = if right + size[0] <= work.right {
        right
    } else {
        (widget.left - MARGIN - size[0]).max(work.left)
    };
    let lowest = (work.bottom - size[1]).max(work.top);
    [x, widget.top.clamp(work.top, lowest)]
}

/// Zona útil del monitor donde está la esquina de la ventana (o del principal).
pub fn work_area_of(window: Area) -> Option<Area> {
    let list = monitors();
    let inside = |a: &Area| {
        (a.left..a.right).contains(&window.left) && (a.top..a.bottom).contains(&window.top)
    };
    list.iter()
        .map(|m| m.work)
        .find(inside)
        .or(list.first().map(|m| m.work))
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

    #[test]
    fn corners_respect_monitor_origin_and_window_size() {
        // Segundo monitor, a la izquierda del principal.
        let work = area(-1920, 0, 0, 1040);
        let window = area(5, 5, 245, 505);
        assert_eq!(corner_position(work, window, Corner::TopLeft), [-1904, 16]);
        assert_eq!(corner_position(work, window, Corner::TopRight), [-256, 16]);
        assert_eq!(
            corner_position(work, window, Corner::BottomRight),
            [-256, 524]
        );
    }

    #[test]
    fn oversized_window_keeps_its_top_visible() {
        let work = area(0, 0, 800, 400);
        let window = area(0, 0, 240, 600);
        assert_eq!(corner_position(work, window, Corner::BottomLeft), [16, 16]);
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
