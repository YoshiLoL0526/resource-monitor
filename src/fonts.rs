//! Letra de Windows en lugar de la que trae egui. Se lee de la carpeta de
//! fuentes del sistema; si falta, queda la de egui.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::epaint::text::{FontTweak, VariationCoords};
use eframe::egui::{Context, FontData, FontDefinitions, FontFamily};

const TITLE: &str = "title";

/// Familia de los títulos, algo más gruesa. Requiere haber llamado a `install`.
pub fn title() -> FontFamily {
    FontFamily::Name(TITLE.into())
}

/// La fuente de un archivo de Windows, con el grosor indicado si es variable.
fn load(file: &str, weight: Option<f32>) -> Option<FontData> {
    let windows =
        std::env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    let bytes = std::fs::read(windows.join("Fonts").join(file)).ok()?;
    let coords = VariationCoords::new(weight.map(|w| (b"wght", w)));
    Some(FontData::from_owned(bytes).tweak(FontTweak {
        coords,
        ..FontTweak::default()
    }))
}

pub fn install(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    // Windows 11 trae Segoe UI Variable; Windows 10, solo Segoe UI.
    let normal = load("SegUIVar.ttf", Some(400.0)).or_else(|| load("segoeui.ttf", None));
    let bold = load("SegUIVar.ttf", Some(600.0)).or_else(|| load("seguisb.ttf", None));

    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (family, data) in [(FontFamily::Proportional, normal), (title(), bold)] {
        let mut names = fallback.clone();
        if let Some(data) = data {
            let name = format!("segoe-{family}");
            fonts.font_data.insert(name.clone(), Arc::new(data));
            names.insert(0, name);
        }
        fonts.families.insert(family, names);
    }
    ctx.set_fonts(fonts);
}
