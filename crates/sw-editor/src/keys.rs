//! Naming convention for keys, shared by every host.
//!
//! * A typed character is named by itself: `"a"`, `"A"`, `"ç"`, `" "`.
//! * Other keys have names: `Enter`, `Backspace`, `Delete`, `Tab`, `Escape`,
//!   `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `PageUp`, `PageDown`,
//!   `Insert`, `F1`…`F35`.
//! * Modifiers are prefixes, in the order `Ctrl+`, `Alt+`, `Shift+`
//!   (`Shift+` only for named keys, since it already changes characters):
//!   `"Ctrl+S"`, `"Ctrl+Shift+Z"`, `"Shift+Left"`.

const NAMED: &[&str] = &[
    "Enter", "Backspace", "Delete", "Tab", "Escape", "Left", "Right", "Up", "Down", "Home", "End", "PageUp", "PageDown", "Insert",
];

fn is_named(key: &str) -> bool {
    NAMED.contains(&key) || (key.len() >= 2 && key.starts_with('F') && key[1..].chars().all(|c| c.is_ascii_digit()))
}

/// Name of a key press event, or `None` when the press is delivered as
/// typed text instead (a printable key without Ctrl/Alt).
///
/// `key` is the key's name as reported by the host (`"ArrowLeft"` is
/// accepted for `"Left"`); letters are expected uppercase.
pub fn key_event_name(key: &str, ctrl: bool, alt: bool, shift: bool) -> Option<String> {
    let key = key.strip_prefix("Arrow").unwrap_or(key);
    let named = is_named(key);
    if !named && !ctrl && !alt {
        return None;
    }
    let mut name = String::new();
    if ctrl {
        name.push_str("Ctrl+");
    }
    if alt {
        name.push_str("Alt+");
    }
    if shift && (named || ctrl || alt) {
        name.push_str("Shift+");
    }
    name.push_str(key);
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::key_event_name;

    #[test]
    fn names() {
        assert_eq!(key_event_name("A", false, false, false), None);
        assert_eq!(key_event_name("A", false, false, true), None);
        assert_eq!(key_event_name("S", true, false, false).as_deref(), Some("Ctrl+S"));
        assert_eq!(key_event_name("Z", true, false, true).as_deref(), Some("Ctrl+Shift+Z"));
        assert_eq!(key_event_name("ArrowLeft", false, false, true).as_deref(), Some("Shift+Left"));
        assert_eq!(key_event_name("Enter", false, false, false).as_deref(), Some("Enter"));
        assert_eq!(key_event_name("F5", false, false, false).as_deref(), Some("F5"));
        assert_eq!(key_event_name("Space", false, false, false), None);
    }
}
