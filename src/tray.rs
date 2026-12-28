//! Icono de la bandeja del sistema y menú del programa.

use std::sync::Arc;
use std::sync::mpsc::Sender;

use eframe::egui;
use tray_icon::menu::{ContextMenu, Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::win::Window;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Show,
    Toggle,
    Compact,
    Settings,
    Quit,
}

/// Menú nativo, común a la bandeja y al clic derecho sobre el widget. Al no
/// dibujarse dentro de la ventana, no se corta aunque esta sea pequeña.
pub struct AppMenu {
    menu: Menu,
    toggle: MenuItem,
    compact: MenuItem,
}

impl AppMenu {
    /// Debe crearse en el hilo de la ventana.
    pub fn new(ctx: &egui::Context, tx: Sender<Action>) -> tray_icon::menu::Result<Self> {
        let menu = Menu::new();
        let toggle = MenuItem::new("Ocultar", true, None);
        let compact = MenuItem::new("", true, None);
        let settings = MenuItem::new("Configuración", true, None);
        let quit = MenuItem::new("Salir", true, None);
        menu.append_items(&[&toggle, &compact, &settings, &quit])?;

        let ids = [
            (toggle.id().clone(), Action::Toggle),
            (compact.id().clone(), Action::Compact),
            (settings.id().clone(), Action::Settings),
            (quit.id().clone(), Action::Quit),
        ];
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some((_, action)) = ids.iter().find(|(id, _)| *id == event.id) {
                let _ = tx.send(*action);
                ctx.request_repaint();
            }
        })));
        Ok(Self {
            menu,
            toggle,
            compact,
        })
    }

    pub fn update(&self, visible: bool, compact: bool) {
        self.toggle
            .set_text(if visible { "Ocultar" } else { "Mostrar" });
        self.compact
            .set_text(if compact { "Expandir" } else { "Modo compacto" });
    }

    /// Lo abre junto al cursor y espera a que se cierre.
    pub fn popup(&self, window: Window) {
        // SAFETY: el handle es el de nuestra ventana, viva mientras corre la app.
        unsafe {
            self.menu
                .show_context_menu_for_hwnd(window.0 as isize, None);
        }
    }
}

/// El icono desaparece al soltar este valor.
pub struct Tray {
    icon: TrayIcon,
    tooltip: String,
}

impl Tray {
    /// Texto que sale al pasar el ratón por el icono.
    pub fn set_tooltip(&mut self, text: String) {
        if self.tooltip != text {
            // Si falla, se queda el texto anterior.
            let _ = self.icon.set_tooltip(Some(&text));
            self.tooltip = text;
        }
    }

    /// Debe crearse en el hilo de la ventana.
    pub fn new(
        ctx: &egui::Context,
        menu: &AppMenu,
        tx: Sender<Action>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let icon = TrayIconBuilder::new()
            .with_tooltip("Resource Monitor")
            .with_icon(Icon::from_rgba(icon_pixels(), ICON, ICON)?)
            .with_menu(Box::new(menu.menu.clone()))
            .with_menu_on_left_click(false)
            .build()?;
        let ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tx.send(Action::Toggle);
                ctx.request_repaint();
            }
        }));
        Ok(Self {
            icon,
            tooltip: String::new(),
        })
    }
}

pub const ICON: u32 = 32;

/// Tres barras de colores sobre fondo transparente.
pub fn icon_pixels() -> Vec<u8> {
    const BARS: [(u32, u32, [u8; 3]); 3] = [
        (3, 16, [86, 180, 255]),
        (12, 5, [120, 215, 120]),
        (21, 11, [190, 140, 255]),
    ];
    let mut pixels = Vec::with_capacity((ICON * ICON * 4) as usize);
    for y in 0..ICON {
        for x in 0..ICON {
            let bar = BARS
                .iter()
                .find(|(left, top, _)| (*left..left + 8).contains(&x) && (*top..29).contains(&y));
            match bar {
                Some((_, _, [r, g, b])) => pixels.extend([*r, *g, *b, 255]),
                None => pixels.extend([0; 4]),
            }
        }
    }
    pixels
}
