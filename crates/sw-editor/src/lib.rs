//! Editing model of The Software, independent of any user interface.
//!
//! There are no built-in key bindings: every key does what the document binds
//! it to (`key("a", insert("a"))`). A host only translates its events into key
//! names (see [`keys`]), draws the [`View`] and measures layout.

pub mod editor;
pub mod keys;
pub mod view;

pub use editor::{Editor, Layout, NoLayout, Selection, SourceView};
pub use view::{BlockKind, CellSpan, Pos, Run, Stop, Style, View, ViewBlock};
