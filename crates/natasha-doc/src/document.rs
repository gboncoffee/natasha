//! A document: its metadata and its text.

use std::path::Path;

use crate::format::{self, Metadata, ParseError};
use crate::text::RichText;
use crate::files;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub meta: Metadata,
    pub text: RichText,
}

impl Document {
    /// Reads a document from its source: its metadata line, then its text.
    pub fn parse(src: &str) -> Result<Document, ParseError> {
        let (meta, body) = format::split_metadata(src);
        Ok(Document { meta, text: format::parse(body)? })
    }

    pub fn open(path: &Path) -> Result<Document, String> {
        let src = files::read_text(path)?;
        Document::parse(&src).map_err(|e| format!("{}:{e}", path.display()))
    }

    /// The text, with its markup.
    pub fn body(&self) -> String {
        format::print(&self.text)
    }

    /// The whole source: metadata, then text.
    pub fn source(&self) -> String {
        format!("{}{}", format::print_metadata(&self.meta), self.body())
    }

    pub fn meta(&self, key: &str) -> Option<&str> {
        self.meta.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn set_meta(&mut self, key: &str, value: &str) {
        match self.meta.iter_mut().find(|(k, _)| k == key) {
            Some(kv) => kv.1 = value.to_string(),
            None => self.meta.push((key.to_string(), value.to_string())),
        }
    }

    pub fn remove_meta(&mut self, key: &str) {
        self.meta.retain(|(k, _)| k != key);
    }

    /// Whether it is tagged `read_only` (see `tags::READ_ONLY`): it cannot
    /// be edited, but to take that tag away.
    pub fn read_only(&self) -> bool {
        self.meta(crate::tags::META).is_some_and(|t| crate::tags::has(t, crate::tags::READ_ONLY))
    }

    /// Whether it is tagged `manual_scansion` (see `tags::MANUAL_SCANSION`):
    /// its verses are scanned by hand only, not as they are typed.
    pub fn manual_scansion(&self) -> bool {
        self.meta(crate::tags::META).is_some_and(|t| crate::tags::has(t, crate::tags::MANUAL_SCANSION))
    }
}
