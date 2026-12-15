//! Documents of Natasha: text with markup (titles, lists, checklists,
//! links, anchors, emphasis, code), what it means, and where documents live.

pub mod docs;
pub mod document;
pub mod editorconfig;
pub mod export;
pub mod files;
pub mod folds;
pub mod format;
pub mod index;
pub mod listing;
pub mod lscolors;
pub mod markup;
pub mod rhymes;
pub mod scansion;
pub mod search;
pub mod semantics;
pub mod shell;
pub mod site;
pub mod tags;
pub mod tangle;
pub mod trash;
pub mod text;
pub mod verse;

pub use document::Document;
pub use markup::{Markup, Name};
pub use text::{Anchor, At, Mark, RichText, Shift};
