//! Look of the window: Liberation fonts and the Tomorrow Night Bright palette.

use egui::{self, Color32, CornerRadius, Shadow, Stroke, Theme, Visuals};
use natasha_editor::Highlight;

/// Tomorrow Night Bright (complete palette, not every color is used yet).
#[allow(dead_code)]
pub mod palette {
    use egui::Color32;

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
    /// Background of the window's own parts (bars, panel, menus, prompt),
    /// between the text's and the current line's.
    pub const CHROME: Color32 = Color32::from_rgb(0x1d, 0x1d, 0x1d);
}

use palette::*;

/// Families of all the text of the window (rendered by `natasha-text`).
pub const SANS: &str = "Liberation Sans";
pub const MONO: &str = "Liberation Mono";

/// Size of the window's own text (menus, status bar, prompt, panel), in
/// points like the document's: the usual size of a desktop's interface.
pub const UI_POINTS: f32 = 10.0;

/// Size of the labels of blocks of code (their language and file).
pub const LABEL_POINTS: f32 = 8.0;

/// Height of the items of menus, in points.
pub const MENU_ITEM_HEIGHT: f32 = 20.0;

/// Widest the box of a prompt gets, in points.
pub const PROMPT_WIDTH: f32 = 560.0;

/// The color of a piece of code, as the palette colors code.
pub fn syntax(h: Highlight) -> Color32 {
    match h {
        Highlight::Comment => COMMENT,
        Highlight::Keyword => PURPLE,
        Highlight::String | Highlight::Added => GREEN,
        Highlight::Constant | Highlight::Attribute => ORANGE,
        Highlight::Function | Highlight::Heading => BLUE,
        Highlight::Type => YELLOW,
        Highlight::Tag | Highlight::Property | Highlight::Builtin | Highlight::Removed => RED,
        Highlight::Escape | Highlight::Operator | Highlight::Label => AQUA,
    }
}

/// The 16 colors of a terminal, as the palette has them: black, red,
/// green, yellow, blue, magenta, cyan and white, then their bright ones.
const ANSI: [Color32; 16] = [
    BACKGROUND, RED, GREEN, YELLOW, BLUE, PURPLE, AQUA, FOREGROUND,
    COMMENT, RED, GREEN, YELLOW, BLUE, PURPLE, AQUA, Color32::WHITE,
];

/// A color of a terminal (as `ls --color` gives the names of files): its
/// 16 colors as the palette has them, the others of xterm's 256 as xterm
/// has them (a cube of 6 × 6 × 6, then grays).
pub fn term(c: natasha_doc::lscolors::Color) -> Color32 {
    use natasha_doc::lscolors::Color::*;
    match c {
        Ansi(n) | Indexed(n) if n < 16 => ANSI[n as usize],
        Ansi(_) => FOREGROUND,
        Indexed(n) if n < 232 => {
            let level = |k: u8| if k == 0 { 0 } else { 55 + 40 * k };
            let n = n - 16;
            Color32::from_rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        Indexed(n) => {
            let gray = 8 + 10 * (n - 232);
            Color32::from_rgb(gray, gray, gray)
        }
        Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}

/// Installs the color scheme and the spacing of the window's parts.
pub fn install(ctx: &egui::Context) {
    ctx.set_theme(Theme::Dark);
    ctx.set_visuals_of(Theme::Dark, visuals());
    ctx.style_mut_of(Theme::Dark, |style| {
        // Lines of the window's text follow one another as closely as the
        // lines of one paragraph: no space between rows, rows no taller
        // than a line (the document spaces its blocks itself).
        let s = &mut style.spacing;
        s.item_spacing.y = 0.0;
        s.interact_size.y = 16.0;
        s.button_padding.y = 2.0;
    });
}

fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.override_text_color = Some(FOREGROUND);
    v.weak_text_color = Some(COMMENT);
    v.hyperlink_color = BLUE;
    v.faint_bg_color = SURFACE;
    v.extreme_bg_color = SURFACE;
    v.warn_fg_color = ORANGE;
    v.error_fg_color = RED;
    // The document is drawn on `BACKGROUND` (see `CentralPanel` in main.rs).
    v.window_fill = CHROME;
    v.panel_fill = CHROME;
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
