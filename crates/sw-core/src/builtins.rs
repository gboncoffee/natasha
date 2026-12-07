//! Built-in functions.

use std::rc::Rc;

use crate::ir::TyCon;
use crate::types::{Scheme, Ty};
use crate::value::{Action, Attr, Block, Expansion, Handler, Inline, Item, MARKUP_KINDS, Motion, Value};

macro_rules! builtins {
    ($($variant:ident => $name:literal),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        pub enum Builtin { $($variant),* }

        impl Builtin {
            pub const ALL: &'static [Builtin] = &[$(Builtin::$variant),*];

            pub fn name(self) -> &'static str {
                match self { $(Builtin::$variant => $name),* }
            }
        }
    };
}

builtins! {
    Paragraph => "paragraph",
    Heading => "heading",
    Text => "text",
    Cat => "cat",
    // ---- typographic attributes of rich text (meaning lives in std.hypertext)
    Font => "font",
    Size => "size",
    Italic => "italic",
    Bold => "bold",
    Underline => "underline",
    Strike => "strike",
    Color => "color",
    Background => "background",
    Rich => "rich",
    Key => "key",
    Button => "button",
    IntToText => "int_to_text",
    Show => "show",
    ShowInline => "show_inline",
    Chars => "chars",
    TextLength => "text_length",
    TextSlice => "text_slice",
    TextToInt => "text_to_int",
    TextReplace => "text_replace",
    // ---- files (run by the machine, which knows the module's directory)
    ReadFile => "read_file",
    WriteFile => "write_file",
    Export => "export",
    Load => "load",
    TempDir => "temp_dir",
    // ---- actions
    Command => "command",
    OpenWindow => "open_window",
    Rename => "rename",
    Goto => "goto",
    Prompt => "prompt",
    Submit => "submit",
    Cancel => "cancel",
    NewDocument => "new_document",
    OpenDocument => "open_document",
    LinkHere => "link_here",
    ToggleCheck => "toggle_check",
    MakeLink => "make_link",
    Anchor => "anchor",
    InlineButton => "inline_button",
    Copy => "copy",
    Cut => "cut",
    Paste => "paste",
    Insert => "insert",
    Seq => "seq",
    DeleteBackward => "delete_backward",
    DeleteForward => "delete_forward",
    Move => "move",
    Extend => "extend",
    AddCursor => "add_cursor",
    SingleCursor => "single_cursor",
    NoCursor => "no_cursor",
    Pass => "pass",
    OnEvent => "on_event",
    Undo => "undo",
    Redo => "redo",
    Save => "save",
    Quit => "quit",
    Return => "return",
    ToggleSource => "toggle_source",
    ToggleCode => "toggle_code",
    NextHole => "next_hole",
    PrevHole => "prev_hole",
    NewCodeCell => "new_code_cell",
    Expand => "expand",
    NextSuggestion => "next_suggestion",
    PrevSuggestion => "prev_suggestion",
    SelectParent => "select_parent",
    Unwrap => "unwrap",
    AddSibling => "add_sibling",
    Either => "either",
    // ---- expansions
    ExpansionItem => "expansion",
    ProseExpansionItem => "prose_expansion",
    MarkupItem => "markup",
}

/// Largest text size, in points.
const MAX_SIZE: i64 = 200;

fn styled(attr: Attr, body: Inline) -> Value {
    Value::Inline(Rc::new(Inline::Styled(attr, vec![body])))
}

/// `#rrggbb` or `#rrggbbaa` as RGBA.
fn parse_color(c: &str) -> Option<[u8; 4]> {
    let hex = c.trim().strip_prefix('#')?;
    if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?, if hex.len() == 8 { byte(6)? } else { 255 }])
}

impl Builtin {
    pub fn lookup(name: &str) -> Option<Builtin> {
        Builtin::ALL.iter().copied().find(|b| b.name() == name)
    }

    /// Editing actions taking no argument.
    fn nullary_action(self) -> Option<Action> {
        Some(match self {
            Builtin::DeleteBackward => Action::DeleteBackward,
            Builtin::DeleteForward => Action::DeleteForward,
            Builtin::SingleCursor => Action::SingleCursor,
            Builtin::NoCursor => Action::NoCursor,
            Builtin::Pass => Action::Pass,
            Builtin::Undo => Action::Undo,
            Builtin::Redo => Action::Redo,
            Builtin::Save => Action::Save,
            Builtin::Quit => Action::Quit,
            Builtin::Return => Action::Return,
            Builtin::Copy => Action::Copy,
            Builtin::Cut => Action::Cut,
            Builtin::Paste => Action::Paste,
            Builtin::ToggleSource => Action::ToggleSource,
            Builtin::ToggleCode => Action::ToggleCode,
            Builtin::NextHole => Action::NextHole,
            Builtin::PrevHole => Action::PrevHole,
            Builtin::NewCodeCell => Action::NewCodeCell,
            Builtin::Expand => Action::Expand,
            Builtin::NextSuggestion => Action::NextSuggestion,
            Builtin::PrevSuggestion => Action::PrevSuggestion,
            Builtin::SelectParent => Action::SelectParent,
            Builtin::Unwrap => Action::Unwrap,
            Builtin::AddSibling => Action::AddSibling,
            Builtin::Submit => Action::Submit,
            Builtin::Cancel => Action::Cancel,
            Builtin::NewDocument => Action::NewDocument,
            Builtin::LinkHere => Action::LinkHere,
            Builtin::ToggleCheck => Action::ToggleCheck(None),
            _ => return None,
        })
    }

    pub fn scheme(self) -> Scheme {
        use TyCon::*;
        let c = Ty::con;
        let f = |ps: Vec<Ty>, r: Ty| Ty::Fn(ps, Box::new(r));
        let list = |t: Ty| Ty::Con(List, vec![t]);
        if self.nullary_action().is_some() {
            return Scheme::mono(f(vec![], c(Action)));
        }
        let ty = match self {
            Builtin::Paragraph => f(vec![c(Inline)], c(Block)),
            Builtin::Heading => f(vec![c(Int), c(Inline)], c(Block)),
            Builtin::Italic | Builtin::Bold | Builtin::Underline | Builtin::Strike => f(vec![c(Inline)], c(Inline)),
            Builtin::Font | Builtin::Color | Builtin::Background => f(vec![c(Text), c(Inline)], c(Inline)),
            Builtin::Size => f(vec![c(Int), c(Inline)], c(Inline)),
            Builtin::Text => f(vec![c(Text)], c(Inline)),
            Builtin::Cat => f(vec![list(c(Inline))], c(Inline)),
            Builtin::Key | Builtin::Button => f(vec![c(Text), c(Action)], c(Item)),
            Builtin::ExpansionItem | Builtin::ProseExpansionItem | Builtin::MarkupItem => f(vec![c(Text), c(Text)], c(Item)),
            Builtin::Either => f(vec![c(Action), c(Action)], c(Action)),
            Builtin::IntToText => f(vec![c(Int)], c(Text)),
            Builtin::Show => return Scheme { vars: 1, ty: f(vec![Ty::Gen(0)], c(Text)) },
            Builtin::ShowInline => return Scheme { vars: 1, ty: f(vec![Ty::Gen(0)], c(Inline)) },
            Builtin::Chars => f(vec![c(Text)], list(c(Text))),
            Builtin::TextLength => f(vec![c(Text)], c(Int)),
            Builtin::TextSlice => f(vec![c(Text), c(Int), c(Int)], c(Text)),
            Builtin::TextToInt => f(vec![c(Text)], Ty::Con(Option, vec![c(Int)])),
            Builtin::TextReplace => f(vec![c(Text), c(Text), c(Text)], c(Text)),
            Builtin::ReadFile => f(vec![c(Text)], Ty::Con(Result, vec![c(Text), c(Text)])),
            Builtin::WriteFile => f(vec![c(Text), c(Text)], c(Action)),
            Builtin::Export => f(vec![c(Text), f(vec![list(c(Content))], c(Text))], c(Action)),
            Builtin::Load => f(vec![c(Text)], c(Doc)),
            Builtin::TempDir => f(vec![], c(Text)),
            Builtin::Rich => f(vec![c(Inline)], list(c(Rich))),
            Builtin::Insert => f(vec![c(Text)], c(Action)),
            Builtin::Command => f(vec![c(Text), c(Text)], c(Action)),
            Builtin::OpenWindow => f(vec![c(Doc)], c(Action)),
            Builtin::Rename | Builtin::Goto | Builtin::MakeLink | Builtin::OpenDocument => f(vec![c(Text)], c(Action)),
            Builtin::Prompt => f(vec![c(Text), f(vec![c(Text)], c(Action))], c(Action)),
            Builtin::Anchor => f(vec![c(Text)], c(Inline)),
            Builtin::InlineButton => f(vec![c(Text), c(Action)], c(Inline)),
            Builtin::Seq => f(vec![list(c(Action))], c(Action)),
            Builtin::Move | Builtin::Extend | Builtin::AddCursor => f(vec![c(Motion)], c(Action)),
            Builtin::OnEvent => {
                let s = Ty::Gen(0);
                let handle = f(vec![s.clone(), c(Event)], Ty::Tuple(vec![s.clone(), c(Action)]));
                return Scheme { vars: 1, ty: f(vec![s, handle], c(Item)) };
            }
            _ => unreachable!("nullary actions handled above"),
        };
        Scheme::mono(ty)
    }

    /// Applies the builtin. Arguments are already type checked.
    pub fn apply(self, args: &[Value]) -> Result<Value, String> {
        let inline = |v: &Value| match v {
            Value::Inline(i) => Ok((**i).clone()),
            other => Err(format!("expected rich text, found {other}")),
        };
        let text = |v: &Value| match v {
            Value::Text(t) => Ok(t.to_rc_str()),
            other => Err(format!("expected text, found {other}")),
        };
        let action = |v: &Value| match v {
            Value::Action(a) => Ok((**a).clone()),
            other => Err(format!("expected an action, found {other}")),
        };
        if let Some(a) = self.nullary_action() {
            return Ok(Value::Action(Rc::new(a)));
        }
        Ok(match (self, args) {
            (Builtin::Paragraph, [body]) => Value::Block(Rc::new(Block::Paragraph(inline(body)?))),
            (Builtin::Heading, [Value::Int(level), body]) => {
                Value::Block(Rc::new(Block::Line(sw_graph::Markup::Heading((*level).clamp(1, 6) as u8), None, inline(body)?)))
            }
            (Builtin::Italic | Builtin::Bold | Builtin::Underline | Builtin::Strike, [body]) => {
                let attr = match self {
                    Builtin::Italic => Attr::Italic,
                    Builtin::Bold => Attr::Bold,
                    Builtin::Underline => Attr::Underline,
                    _ => Attr::Strike,
                };
                styled(attr, inline(body)?)
            }
            (Builtin::Font, [name, body]) => {
                let name = text(name)?;
                if name.trim().is_empty() {
                    return Err("a font needs a family name".into());
                }
                styled(Attr::Font(name), inline(body)?)
            }
            (Builtin::Size, [Value::Int(points), body]) => {
                if !(1..=MAX_SIZE).contains(points) {
                    return Err(format!("size must be between 1 and {MAX_SIZE} points, got {points}"));
                }
                styled(Attr::Size(*points as u16), inline(body)?)
            }
            (Builtin::Color | Builtin::Background, [c, body]) => {
                let c = text(c)?;
                let rgba = parse_color(&c).ok_or_else(|| format!("bad color {c:?}: expected #rrggbb or #rrggbbaa"))?;
                styled(if self == Builtin::Color { Attr::Color(rgba) } else { Attr::Background(rgba) }, inline(body)?)
            }
            (Builtin::Rich, [body]) => Value::list(inline(body)?.to_rich()),
            (Builtin::Text, [t]) => Value::Inline(Rc::new(Inline::Text(text(t)?, None))),
            (Builtin::Cat, [list]) => {
                let items = list.as_list().ok_or("cat expects a list")?;
                Value::Inline(Rc::new(Inline::Seq(items.iter().map(inline).collect::<Result<_, _>>()?)))
            }
            (Builtin::Key, [k, a]) => Value::Item(Rc::new(Item::Key(text(k)?, action(a)?))),
            (Builtin::Button, [l, a]) => Value::Item(Rc::new(Item::Button(text(l)?, action(a)?))),
            (Builtin::ExpansionItem | Builtin::ProseExpansionItem, [n, t]) => {
                let (name, template) = (text(n)?, text(t)?);
                if name.is_empty() {
                    return Err("an expansion needs a name".into());
                }
                let prose = self == Builtin::ProseExpansionItem;
                Value::Item(Rc::new(Item::Expansion(Rc::new(Expansion { name, template, prose, markup: false }))))
            }
            (Builtin::MarkupItem, [n, k]) => {
                let (name, template) = (text(n)?, text(k)?);
                if name.is_empty() {
                    return Err("markup needs a marker".into());
                }
                if !MARKUP_KINDS.contains(&&*template) {
                    return Err(format!("unknown kind of markup `{template}` (one of {})", MARKUP_KINDS.join(", ")));
                }
                Value::Item(Rc::new(Item::Expansion(Rc::new(Expansion { name, template, prose: true, markup: true }))))
            }
            (Builtin::Either, [a, b]) => Value::Action(Rc::new(Action::Either(Box::new(action(a)?), Box::new(action(b)?)))),
            (Builtin::IntToText, [Value::Int(i)]) => Value::Text(i.to_string().into()),
            (Builtin::Show, [v]) => Value::Text(v.to_string().into()),
            (Builtin::ShowInline, [v]) => Value::Inline(Rc::new(crate::value::show_inline(v))),
            (Builtin::Chars, [Value::Text(t)]) => Value::list(t.chars().iter().map(|c| Value::Text(vec![*c].into())).collect()),
            (Builtin::TextLength, [Value::Text(t)]) => Value::Int(t.len() as i64),
            (Builtin::TextSlice, [Value::Text(t), Value::Int(start), Value::Int(end)]) => {
                let clamp = |i: i64| i.clamp(0, t.len() as i64) as usize;
                let (start, end) = (clamp(*start), clamp(*end));
                Value::Text(if start >= end { Default::default() } else { t.chars()[start..end].to_vec().into() })
            }
            (Builtin::TextReplace, [t, from, to]) => {
                let (t, from, to) = (text(t)?, text(from)?, text(to)?);
                if from.is_empty() { Value::text(&t) } else { Value::text(&t.replace(&*from, &to)) }
            }
            (Builtin::TextToInt, [t]) => match text(t)?.trim().parse::<i64>() {
                Ok(i) => Value::some(Value::Int(i)),
                Err(_) => Value::none(),
            },
            (Builtin::TempDir, []) => Value::text(&crate::files::temp_dir().to_string_lossy()),
            (Builtin::OpenWindow, [Value::Doc(p)]) => Value::Action(Rc::new(Action::OpenWindow(p.clone()))),
            (Builtin::MakeLink, [t]) => {
                let t = text(t)?;
                crate::docs::Target::parse(&t)?;
                Value::Action(Rc::new(Action::MakeLink(t)))
            }
            (Builtin::OpenDocument, [name]) => {
                let name = text(name)?;
                if name.trim().is_empty() {
                    return Err("`open_document` needs a name".into());
                }
                Value::Action(Rc::new(Action::OpenDocument(name.trim().into())))
            }
            (Builtin::Prompt, [q, k]) => Value::Action(Rc::new(Action::Prompt(text(q)?, Rc::new(crate::value::Callback(k.clone()))))),
            (Builtin::Anchor, [name]) => {
                let name = text(name)?;
                if name.trim().is_empty() || name.contains(['#', '@']) || name.chars().any(char::is_whitespace) {
                    return Err(format!("bad anchor name {name:?}: no spaces, `#` or `@`"));
                }
                Value::Inline(Rc::new(Inline::Anchor(name)))
            }
            (Builtin::InlineButton, [l, a]) => Value::Inline(Rc::new(Inline::Button(text(l)?, Rc::new(action(a)?)))),
            (Builtin::Insert, [t]) => Value::Action(Rc::new(Action::Insert(text(t)?))),
            (Builtin::Move | Builtin::Extend | Builtin::AddCursor, [m]) => {
                let m = Motion::from_value(m).ok_or_else(|| format!("expected a motion, found {m}"))?;
                Value::Action(Rc::new(match self {
                    Builtin::Move => Action::Move(m),
                    Builtin::Extend => Action::Extend(m),
                    _ => Action::AddCursor(m),
                }))
            }
            (Builtin::OnEvent, [init, handle]) => {
                Value::Item(Rc::new(Item::Handler(Rc::new(Handler { init: init.clone(), handle: handle.clone() }))))
            }
            (Builtin::Seq, [list]) => {
                let items = list.as_list().ok_or("seq expects a list")?;
                Value::Action(Rc::new(Action::Seq(items.iter().map(action).collect::<Result<_, _>>()?)))
            }
            (b, args) => return Err(format!("bad arguments to `{}`: {args:?}", b.name())),
        })
    }
}
