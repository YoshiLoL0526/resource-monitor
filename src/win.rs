//! Llamadas a Win32: monitores, posición de la ventana e instancia única.
//!
//! Se trabaja en píxeles físicos, válidos aunque los monitores tengan
//! escalas distintas.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO,
    MonitorFromWindow,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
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

/// Falso si ya hay otro widget abierto con la misma configuración.
/// El mutex se mantiene hasta que termina el proceso.
pub fn is_first_instance(config: &Path) -> bool {
    let mut hasher = DefaultHasher::new();
    config.hash(&mut hasher);
    let name = format!("Local\\resource-monitor-{:x}\0", hasher.finish());
    let name: Vec<u16> = name.encode_utf16().collect();
    // SAFETY: `name` termina en cero. El handle no se cierra a propósito.
    unsafe {
        CreateMutexW(null(), 0, name.as_ptr());
        GetLastError() != ERROR_ALREADY_EXISTS
    }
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
        assert!(is_first_instance(&path));
        assert!(!is_first_instance(&path));
    }
}
