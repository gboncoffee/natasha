//! The editing kernel of Natasha, independent of any GUI: the view of a
//! document (styled blocks and the places a cursor can be), several
//! selections kept valid across edits, the editing actions and the keys and
//! clicks that run them.

pub mod action;
pub mod editor;
pub mod fuzzy;
pub mod keys;
pub mod view;

pub use action::{Action, FindField, FindMode, FindOption, Motion, NodeMotion, PromptKind};
pub use fuzzy::Match;
pub use editor::{Editor, Expansion, Find, Layout, LineEdit, Listing, Menu, MenuItem, NoLayout, Prompt, Row, Selection, SourceView};
pub use natasha_doc::{Markup, Name};
pub use natasha_syntax::Highlight;
pub use view::{BlockKind, CodeLook, Folding, Pos, Run, Stop, Style, View, ViewBlock};
