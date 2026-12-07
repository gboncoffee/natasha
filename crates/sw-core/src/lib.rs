//! Core of The Software: name resolution, static typing, the virtual machine
//! and the incremental engine that keeps a document evaluated while it is
//! being edited.

pub mod builtins;
pub mod docs;
pub mod document;
pub mod engine;
pub mod eval;
pub mod files;
pub mod ir;
pub mod module;
pub mod resolve;
pub mod types;
pub mod value;

use sw_graph::NodeId;

pub use document::{DocBlock, Document};
pub use engine::{EmptyText, Engine, Stats, TextMerge};
pub use value::{Action, Value};

/// An error attached to a node of the graph.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub node: Option<NodeId>,
    pub message: String,
}
