//! Look of the window: Liberation fonts and the Tomorrow Night Bright palette.

use std::sync::Arc;

use eframe::egui::{self, CornerRadius, FontData, FontDefinitions, FontFamily, Shadow, Stroke, Theme, Visuals};

/// Tomorrow Night Bright (complete palette, not every color is used yet).
#[allow(dead_code)]
pub mod palette {
    use eframe::egui::Color32;

    pub const BACKGROUND: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
    pub const CURRENT_LINE: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
    pub const SELECTION: Color32 = Color32::from_rgb(0x42, 0x42, 0x42);
    pub const FOREGROUND: Color32 = Color32::from_rgb(0xea, 0xea, 0xea);
    pub const COMMENT: Color32 = Color32::from_rgb(0x96, 0x98, 0x96);
    pub const RED: Color32 = Color32::from_rgb(0xd5, 0x4e, 0x53);
    pub const ORANGE: Color32 = Color32::from_rgb(0xe7, 0x8c, 0x45);
    pub const YELLOW: Color32 = Color32::from_rgb(0xe7, 0xc5, 0x47);
    pub const GREEN: Color32 = Color32::from_rgb(0xb9, 0xca, 0x4a);
    pub const AQUA: Color32 = Color32::from_rgb(0x70, 0xc0, 0xb1);
    pub const BLUE: Color32 = Color32::from_rgb(0x7a, 0xa6, 0xda);
    pub const PURPLE: Color32 = Color32::from_rgb(0xc3, 0x97, 0xd8);
    /// Slightly lifted background for code and the source editor.
    pub const SURFACE: Color32 = Color32::from_rgb(0x14, 0x14, 0x14);
}

use palette::*;

/// Families of the document's text (rendered by `sw-text`) and of the
/// window's own widgets.
pub const SANS: &str = "Liberation Sans";
pub const MONO: &str = "Liberation Mono";

/// Path of a font file, asked to fontconfig. Only exact family matches count.
fn find_font(family: &str) -> Option<Vec<u8>> {
    let out = std::process::Command::new("fc-match").args(["-f", "%{family}\n%{file}", family]).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let (found, file) = text.split_once('\n')?;
    if !found.split(',').any(|f| f.trim() == family) {
        return None;
    }
    std::fs::read(file).ok()
}

/// Installs the widget fonts and the color scheme.
pub fn install(ctx: &egui::Context) {
    install_fonts(ctx);
    ctx.set_theme(Theme::Dark);
    ctx.set_visuals_of(Theme::Dark, visuals());
}

/// The window's widgets (buttons, status bar) are drawn by egui, with the
/// Liberation fonts first and egui's own fonts as fallback.
fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    for (family, egui_family) in [(SANS, FontFamily::Proportional), (MONO, FontFamily::Monospace)] {
        let Some(bytes) = find_font(family) else {
            eprintln!("warning: font {family} not found, using a fallback");
            continue;
        };
        defs.font_data.insert(family.to_string(), Arc::new(FontData::from_owned(bytes)));
        defs.families.entry(egui_family).or_default().insert(0, family.to_string());
    }
    ctx.set_fonts(defs);
}

fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    // Sub-pixel binning blurs glyphs; hinting snaps them to the pixel grid.
    v.text_options.subpixel_binning = false;
    v.text_options.font_hinting = true;
    v.override_text_color = Some(FOREGROUND);
    v.weak_text_color = Some(COMMENT);
    v.hyperlink_color = BLUE;
    v.faint_bg_color = SURFACE;
    v.extreme_bg_color = SURFACE;
    v.warn_fg_color = ORANGE;
    v.error_fg_color = RED;
    v.window_fill = BACKGROUND;
    v.panel_fill = BACKGROUND;
    v.window_stroke = Stroke::new(1.0, SELECTION);
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.selection.bg_fill = SELECTION;
    v.selection.stroke = Stroke::new(1.0, FOREGROUND);
    v.text_cursor.stroke = Stroke::new(2.0, FOREGROUND);

    let w = &mut v.widgets;
    for (wv, bg, stroke) in [
        (&mut w.noninteractive, BACKGROUND, CURRENT_LINE),
        (&mut w.inactive, CURRENT_LINE, CURRENT_LINE),
        (&mut w.hovered, SELECTION, COMMENT),
        (&mut w.active, SELECTION, AQUA),
        (&mut w.open, CURRENT_LINE, SELECTION),
    ] {
        wv.bg_fill = bg;
        wv.weak_bg_fill = bg;
        wv.bg_stroke = Stroke::new(1.0, stroke);
        wv.fg_stroke = Stroke::new(1.0, FOREGROUND);
        wv.corner_radius = CornerRadius::same(3);
    }
    v
}
