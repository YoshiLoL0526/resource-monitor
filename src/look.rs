//! Colores y escala con los que se dibuja el widget.

use eframe::egui::{Color32, Theme};

use crate::config::Config;

pub struct Look {
    pub scale: f32,
    pub background: Color32,
    /// Borde del panel, para que no se pierda sobre un fondo parecido.
    pub border: Color32,
    pub track: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub warning: Color32,
    pub alert: Color32,
    pub cpu: Color32,
    pub ram: Color32,
    pub gpu: Color32,
    /// Bajada de red y lectura de disco.
    pub input: Color32,
    /// Subida de red y escritura de disco.
    pub output: Color32,
    /// Segundos que tarda una barra en llegar a su valor.
    pub transition: f32,
    usage_limit: f32,
    temperature_limit: f32,
}

/// Color de acento de Windows, en las variantes que se leen sobre cada tema.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accent {
    pub on_dark: Color32,
    pub on_light: Color32,
}

impl Accent {
    /// `palette` son ocho colores RGBA, del más claro al más oscuro; el cuarto
    /// es el elegido por el usuario.
    pub fn from_palette(palette: &[u8]) -> Option<Self> {
        let color = |i: usize| {
            let c = palette.get(i * 4..i * 4 + 3)?;
            Some(Color32::from_rgb(c[0], c[1], c[2]))
        };
        Some(Self {
            on_dark: color(1)?,
            on_light: color(4)?,
        })
    }
}

impl Look {
    /// `theme` es el que se ve: con el tema del sistema, el de Windows.
    pub fn new(config: &Config, theme: Theme, accent: Option<Accent>) -> Self {
        let rgb = Color32::from_rgb;
        let alpha = (config.opacity * 255.0) as u8;
        let limit = |value: u8| {
            if config.alerts.enabled {
                f32::from(value)
            } else {
                f32::INFINITY
            }
        };
        let (usage_limit, temperature_limit) =
            (limit(config.alerts.usage), limit(config.alerts.temperature));
        let transition = if config.animations { 0.2 } else { 0.0 };
        let mut look = match theme {
            Theme::Dark => Self {
                scale: config.scale,
                background: Color32::from_rgba_unmultiplied(14, 16, 21, alpha),
                border: Color32::from_white_alpha(22),
                track: Color32::from_white_alpha(20),
                text: rgb(235, 238, 245),
                dim: rgb(160, 168, 184),
                warning: rgb(255, 180, 90),
                alert: rgb(255, 95, 95),
                cpu: rgb(86, 180, 255),
                ram: rgb(190, 140, 255),
                gpu: rgb(120, 215, 120),
                input: rgb(70, 210, 200),
                output: rgb(255, 165, 95),
                transition,
                usage_limit,
                temperature_limit,
            },
            Theme::Light => Self {
                scale: config.scale,
                background: Color32::from_rgba_unmultiplied(246, 247, 250, alpha),
                border: Color32::from_black_alpha(30),
                track: Color32::from_black_alpha(24),
                text: rgb(24, 28, 36),
                dim: rgb(80, 88, 102),
                warning: rgb(160, 85, 0),
                alert: rgb(200, 30, 30),
                cpu: rgb(15, 105, 200),
                ram: rgb(125, 65, 205),
                gpu: rgb(25, 130, 45),
                input: rgb(0, 125, 118),
                output: rgb(190, 80, 0),
                transition,
                usage_limit,
                temperature_limit,
            },
        };
        if let Some(accent) = accent.filter(|_| config.accent) {
            let color = match theme {
                Theme::Dark => accent.on_dark,
                Theme::Light => accent.on_light,
            };
            (look.cpu, look.ram, look.gpu) = (color, color, color);
        }
        look
    }

    /// Color de alerta si el uso alcanza el límite; si no, `normal`.
    pub fn usage(&self, percent: f32, normal: Color32) -> Color32 {
        self.pick(percent, self.usage_limit, normal)
    }

    pub fn temperature(&self, celsius: f32, normal: Color32) -> Color32 {
        self.pick(celsius, self.temperature_limit, normal)
    }

    fn pick(&self, value: f32, limit: f32, normal: Color32) -> Color32 {
        // Se compara lo que se ve: 89.6 se muestra como 90.
        if value.round() >= limit {
            self.alert
        } else {
            normal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_follow_the_configured_limits() {
        let mut config = Config::default();
        config.alerts.usage = 80;
        let look = Look::new(&config, Theme::Dark, None);
        assert_eq!(look.usage(79.0, look.text), look.text);
        assert_eq!(look.usage(79.6, look.text), look.alert);
        assert_eq!(look.temperature(84.0, look.dim), look.dim);
        assert_eq!(look.temperature(85.0, look.dim), look.alert);

        config.alerts.enabled = false;
        let look = Look::new(&config, Theme::Dark, None);
        assert_eq!(look.usage(100.0, look.text), look.text);
    }

    #[test]
    fn accent_replaces_the_metric_colors_only_if_wanted() {
        let palette: Vec<u8> = (0..32).collect();
        let accent = Accent::from_palette(&palette);
        assert_eq!(Accent::from_palette(&palette[..12]), None);

        let mut config = Config::default();
        let own = Look::new(&config, Theme::Dark, None).cpu;
        assert_eq!(Look::new(&config, Theme::Dark, accent).cpu, own);
        config.accent = true;
        assert_eq!(Look::new(&config, Theme::Dark, None).cpu, own);
        let look = Look::new(&config, Theme::Dark, accent);
        assert_eq!([look.cpu, look.ram], [Color32::from_rgb(4, 5, 6); 2]);
        let look = Look::new(&config, Theme::Light, accent);
        assert_eq!(look.gpu, Color32::from_rgb(16, 17, 18));
    }

    /// Contraste WCAG de los textos sobre el fondo opaco de cada tema.
    #[test]
    fn text_is_readable_in_both_themes() {
        fn luminance(c: Color32) -> f32 {
            let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| {
                let v = f32::from(v) / 255.0;
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        }
        for theme in [Theme::Dark, Theme::Light] {
            let config = Config {
                opacity: 1.0,
                ..Config::default()
            };
            let l = Look::new(&config, theme, None);
            for color in [l.text, l.dim, l.warning, l.alert, l.input, l.output] {
                let (a, b) = (luminance(color), luminance(l.background));
                let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(contrast >= 4.5, "{theme:?} {color:?}: {contrast:.1}");
            }
        }
    }
}
