//! Look of the window: casement's (Liberation fonts and the Tomorrow Night
//! Bright palette), and what only Natasha shows in it.

pub use casement::theme::*;

use casement::egui::Color32;
use natasha_editor::Highlight;
use palette::*;

/// Size of the labels of blocks of code (their language and file).
pub const LABEL_POINTS: f32 = 8.0;

/// Widest the box of a prompt gets, in points.
pub const PROMPT_WIDTH: f32 = 560.0;

/// Behind the matches of what is found (see the find bar).
pub fn found() -> Color32 {
    Color32::from_rgba_unmultiplied(0xe7, 0xc5, 0x47, 64)
}

/// Behind the match of what is found that is selected, over the selection.
pub fn found_selected() -> Color32 {
    Color32::from_rgba_unmultiplied(0xe7, 0x8c, 0x45, 96)
}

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

/// A color of a terminal (as `ls --color` gives the names of files): its
/// 16 colors as the palette has them, the others of xterm's 256 as xterm
/// has them (see `xterm`).
pub fn term(c: natasha_doc::lscolors::Color) -> Color32 {
    use natasha_doc::lscolors::Color::*;
    match c {
        Ansi(n) if n < 16 => xterm(n),
        Ansi(_) => FOREGROUND,
        Indexed(n) => xterm(n),
        Rgb(r, g, b) => Color32::from_rgb(r, g, b),
    }
}
