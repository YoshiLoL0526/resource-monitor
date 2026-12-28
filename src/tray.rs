//! Icono de la bandeja del sistema.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Toggle,
    Settings,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
    actions: Receiver<Action>,
}

impl Tray {
    /// Debe crearse en el hilo de la ventana.
    pub fn new(ctx: &egui::Context) -> Result<Self, Box<dyn std::error::Error>> {
        let menu = Menu::new();
        let toggle = MenuItem::new("Mostrar u ocultar", true, None);
        let settings = MenuItem::new("Configuración", true, None);
        let quit = MenuItem::new("Salir", true, None);
        menu.append_items(&[&toggle, &settings, &quit])?;

        let icon = TrayIconBuilder::new()
            .with_tooltip("Resource Monitor")
            .with_icon(Icon::from_rgba(icon_pixels(), ICON, ICON)?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;

        let (tx, actions) = channel();
        let ids = [
            (toggle.id().clone(), Action::Toggle),
            (settings.id().clone(), Action::Settings),
            (quit.id().clone(), Action::Quit),
        ];
        let (menu_tx, menu_ctx) = (tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some((_, action)) = ids.iter().find(|(id, _)| *id == event.id) {
                let _ = menu_tx.send(*action);
                menu_ctx.request_repaint();
            }
        })));
        let click_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tx.send(Action::Toggle);
                click_ctx.request_repaint();
            }
        }));
        Ok(Self {
            _icon: icon,
            actions,
        })
    }

    pub fn next(&self) -> Option<Action> {
        self.actions.try_recv().ok()
    }
}

const ICON: u32 = 32;

/// Tres barras de colores sobre fondo transparente.
fn icon_pixels() -> Vec<u8> {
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
