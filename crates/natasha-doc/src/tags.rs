//! Tags: words given to a title, a block of code, an image or a whole
//! document, which say what it is for, as org-mode's tags do. They are
//! written in a `tags` attribute, several separated by spaces: on a title
//! (`<h2 tags="sidebar">Navigation</h2>`), on a block of code
//! (`<pre lang="html" tags="raw">`), on an image
//! (`<img src="me.png" tags="favicon hidden"/>`) and in the document's
//! metadata (`<meta tags="no_date"/>`). Any word is a tag; those of
//! [`TITLE`], [`BLOCK`], [`IMAGE`] and [`DOCUMENT`] mean something when the
//! document is exported (see `export` and `site`), and [`READ_ONLY`] and
//! [`TASK`] while it is edited.

/// A title's section is the page's sidebar.
pub const SIDEBAR: &str = "sidebar";
/// A title's section is the page's footer.
pub const FOOTER: &str = "footer";
/// An image's picture is the page's icon.
pub const FAVICON: &str = "favicon";
/// What is tagged is not exported: a title with its section, a block of
/// code, an image, or a document (its page is not made, a link to it is
/// only its text).
pub const HIDDEN: &str = "hidden";
/// A block of code is exported as it is (HTML of one's own, say).
pub const RAW: &str = "raw";
/// The document's page does not say when it was created.
pub const NO_DATE: &str = "no_date";
/// The document cannot be edited: its only edit is taking this tag away.
pub const READ_ONLY: &str = "read_only";

/// A document whose verses are scanned by hand only, not as they are
/// typed (see `verse::rescan`).
pub const MANUAL_SCANSION: &str = "manual_scansion";
/// A block of shell is a task: listed to run (`run-task`) from its document
/// and from those linking to it (see `shell::tasks`).
pub const TASK: &str = "task";

/// The metadata holding the document's tags.
pub const META: &str = "tags";

/// The tags meaning something on a title, and what.
pub const TITLE: &[(&str, &str)] = &[
    (SIDEBAR, "its section is the page's sidebar"),
    (FOOTER, "its section is the page's footer"),
    (HIDDEN, "it and its section are not exported"),
];

/// The tags meaning something on a block of code, and what.
pub const BLOCK: &[(&str, &str)] = &[
    (RAW, "exported as it is, not as code"),
    (HIDDEN, "not exported"),
    (TASK, "a block of shell listed by run-task (F5), here and where this document is linked from"),
];

/// The tags meaning something on an image, and what.
pub const IMAGE: &[(&str, &str)] = &[(FAVICON, "its picture is the page's icon"), (HIDDEN, "not exported")];

/// The tags meaning something on a document, and what.
pub const DOCUMENT: &[(&str, &str)] = &[
    (NO_DATE, "its page does not say when it was created"),
    (HIDDEN, "not exported when linked to"),
    (READ_ONLY, "it cannot be edited, but to untag it"),
    (MANUAL_SCANSION, "its verses are scanned by hand only, not as they are typed"),
];

/// The tags of a list of them (`"sidebar footer"`).
pub fn list(tags: &str) -> impl Iterator<Item = &str> {
    tags.split_whitespace()
}

/// Whether a list of tags has `tag`.
pub fn has(tags: &str, tag: &str) -> bool {
    list(tags).any(|t| t == tag)
}

/// A list of tags as it is written: each once, one space between them.
pub fn normalize(tags: &str) -> String {
    let mut out: Vec<&str> = vec![];
    for t in list(tags) {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out.join(" ")
}

/// A list of tags with `tag` added, or taken away when it has it already;
/// and whether it has it now.
pub fn toggle(tags: &str, tag: &str) -> (String, bool) {
    if has(tags, tag) {
        (list(tags).filter(|t| *t != tag).collect::<Vec<_>>().join(" "), false)
    } else {
        (normalize(&format!("{tags} {tag}")), true)
    }
}

/// A list of tags as org-mode shows them (`:sidebar:footer:`; nothing for
/// none).
pub fn shown(tags: &str) -> String {
    let all: Vec<&str> = list(tags).collect();
    if all.is_empty() { String::new() } else { format!(":{}:", all.join(":")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        assert!(has("sidebar footer", "footer") && !has("sidebar", "side"));
        assert_eq!(normalize("  a b  a "), "a b");
        assert_eq!(toggle("a b", "c"), ("a b c".into(), true));
        assert_eq!(toggle("a b c", "b"), ("a c".into(), false));
        assert_eq!(toggle("", "a"), ("a".into(), true));
        assert_eq!(shown("sidebar footer"), ":sidebar:footer:");
        assert_eq!(shown(" "), "");
    }
}
