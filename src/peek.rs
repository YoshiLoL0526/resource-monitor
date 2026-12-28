//! Esconder el widget en su borde: cuándo se abre y se cierra, y dónde queda
//! la pestaña que lo hace reaparecer.
//!
//! La ventana no se mueve ni cambia de tamaño: el panel se desliza por dentro
//! y ella lo recorta. Así nunca invade el monitor de al lado.

use std::time::{Duration, Instant};

use eframe::egui::{Rect, Vec2, pos2, vec2};

use crate::win::{Area, Dock, Horizontal, Vertical};

/// Lo que hay que esperar en la pestaña, para que no salte al pasar de largo.
const OPEN_DELAY: Duration = Duration::from_millis(200);
/// Lo que tarda en esconderse al salir, por si el cursor vuelve.
const CLOSE_DELAY: Duration = Duration::from_millis(400);

const TAB_THICKNESS: f32 = 9.0;
const TAB_LENGTH: f32 = 72.0;
/// Píxeles alrededor de la pestaña que también cuentan.
const TAB_MARGIN: i32 = 4;

pub struct Peek {
    open: bool,
    /// Desde cuándo se quiere cambiar de estado.
    since: Option<Instant>,
}

impl Default for Peek {
    fn default() -> Self {
        Self {
            open: true,
            since: None,
        }
    }
}

impl Peek {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Acerca el estado a `wanted`. Devuelve cuánto falta para que cambie.
    pub fn update(&mut self, wanted: bool, now: Instant) -> Option<Duration> {
        if wanted == self.open {
            self.since = None;
            return None;
        }
        let delay = if wanted { OPEN_DELAY } else { CLOSE_DELAY };
        let since = *self.since.get_or_insert(now);
        let left = delay.saturating_sub(now.saturating_duration_since(since));
        if left.is_zero() {
            self.open = wanted;
            self.since = None;
            return None;
        }
        Some(left)
    }
}

/// Lo que se desplaza el panel cuando está escondido del todo. En una esquina
/// sale por arriba o por abajo.
pub fn hidden_offset(dock: Dock, size: Vec2) -> Vec2 {
    match (dock.horizontal, dock.vertical) {
        (_, Some(Vertical::Top)) => vec2(0.0, -size.y),
        (_, Some(Vertical::Bottom)) => vec2(0.0, size.y),
        (Some(Horizontal::Left), None) => vec2(-size.x, 0.0),
        (Some(Horizontal::Right), None) => vec2(size.x, 0.0),
        (None, None) => Vec2::ZERO,
    }
}

/// Hueco de la pestaña dentro de la ventana `area`: en la esquina o, si solo
/// toca un borde, en su centro. Arriba y abajo es horizontal; en los lados,
/// vertical.
pub fn tab(area: Rect, dock: Dock, scale: f32) -> Rect {
    let thickness = TAB_THICKNESS * scale;
    let size = if dock.vertical.is_none() {
        vec2(thickness, (TAB_LENGTH * scale).min(area.height()))
    } else {
        vec2((TAB_LENGTH * scale).min(area.width()), thickness)
    };
    let x = match dock.horizontal {
        Some(Horizontal::Left) => area.left(),
        Some(Horizontal::Right) => area.right() - size.x,
        None => area.center().x - size.x / 2.0,
    };
    let y = match dock.vertical {
        Some(Vertical::Top) => area.top(),
        Some(Vertical::Bottom) => area.bottom() - size.y,
        None => area.center().y - size.y / 2.0,
    };
    Rect::from_min_size(pos2(x, y), size)
}

/// Zona de la pantalla, en píxeles, que muestra el widget escondido.
pub fn tab_zone(window: Area, tab: Rect, pixels_per_point: f32) -> Area {
    let px = |v: f32| (v * pixels_per_point).round() as i32;
    Area {
        left: window.left + px(tab.left()) - TAB_MARGIN,
        top: window.top + px(tab.top()) - TAB_MARGIN,
        right: window.left + px(tab.right()) + TAB_MARGIN,
        bottom: window.top + px(tab.bottom()) + TAB_MARGIN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_and_closes_after_a_delay() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut peek = Peek::default();
        assert_eq!(peek.update(false, at(0)), Some(CLOSE_DELAY));
        assert_eq!(
            peek.update(false, at(300)),
            Some(Duration::from_millis(100))
        );
        // Volver cancela el cierre y la espera empieza de nuevo.
        assert_eq!(peek.update(true, at(350)), None);
        assert_eq!(peek.update(false, at(390)), Some(CLOSE_DELAY));
        assert!(peek.is_open());
        assert_eq!(peek.update(false, at(790)), None);
        assert!(!peek.is_open());

        // Pasar de largo por la pestaña no lo abre.
        assert!(peek.update(true, at(800)).is_some());
        assert!(peek.update(false, at(900)).is_none());
        assert!(peek.update(true, at(1050)).is_some());
        assert!(!peek.is_open());
        assert_eq!(peek.update(true, at(1250)), None);
        assert!(peek.is_open());
    }

    #[test]
    fn tab_touches_the_docked_edge() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(240.0, 500.0));
        let corner = Dock::corner(Horizontal::Right, Vertical::Bottom);
        let t = tab(area, corner, 1.0);
        assert_eq!(t.max, area.max);
        assert_eq!(t.size(), vec2(72.0, 9.0));

        let right = Dock {
            horizontal: Some(Horizontal::Right),
            vertical: None,
        };
        let t = tab(area, right, 1.0);
        assert_eq!((t.right(), t.center().y), (240.0, 250.0));
        assert_eq!(t.size(), vec2(9.0, 72.0));

        let top = Dock {
            horizontal: None,
            vertical: Some(Vertical::Top),
        };
        let t = tab(area, top, 1.0);
        assert_eq!((t.top(), t.center().x), (0.0, 120.0));
        assert_eq!(t.size(), vec2(72.0, 9.0));

        let window = Area {
            left: 1000,
            top: 10,
            right: 1480,
            bottom: 1010,
        };
        let zone = tab_zone(window, t, 2.0);
        assert_eq!([zone.left, zone.right], [1164, 1316]);
        assert_eq!([zone.top, zone.bottom], [6, 32]);
    }

    #[test]
    fn hidden_panel_is_completely_outside() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(240.0, 500.0));
        for horizontal in [None, Some(Horizontal::Left), Some(Horizontal::Right)] {
            for vertical in [None, Some(Vertical::Top), Some(Vertical::Bottom)] {
                let dock = Dock {
                    horizontal,
                    vertical,
                };
                if dock.is_docked() {
                    let hidden = area.translate(hidden_offset(dock, area.size()));
                    assert!(!hidden.intersect(area).is_positive(), "{dock:?}");
                }
            }
        }
    }
}
