//! Built-in functions.

use std::rc::Rc;

use crate::ir::TyCon;
use crate::types::{Scheme, Ty};
use crate::value::{Action, Block, Expansion, Handler, Inline, Item, Motion, Value};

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
    Title => "title",
    Paragraph => "paragraph",
    Italic => "italic",
    Bold => "bold",
    Text => "text",
    Code => "code",
    Cat => "cat",
    Key => "key",
    Button => "button",
    IntToText => "int_to_text",
    Show => "show",
    ShowInline => "show_inline",
    Chars => "chars",
    TextLength => "text_length",
    TextSlice => "text_slice",
    TextToInt => "text_to_int",
    // ---- files (run by the machine, which knows the module's directory)
    ReadFile => "read_file",
    WriteFile => "write_file",
    // ---- actions
    Command => "command",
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
    ToggleSource => "toggle_source",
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
            Builtin::ToggleSource => Action::ToggleSource,
            Builtin::NewCodeCell => Action::NewCodeCell,
            Builtin::Expand => Action::Expand,
            Builtin::NextSuggestion => Action::NextSuggestion,
            Builtin::PrevSuggestion => Action::PrevSuggestion,
            Builtin::SelectParent => Action::SelectParent,
            Builtin::Unwrap => Action::Unwrap,
            Builtin::AddSibling => Action::AddSibling,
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
            Builtin::Title => f(vec![c(Int), c(Inline)], c(Block)),
            Builtin::Paragraph => f(vec![c(Inline)], c(Block)),
            Builtin::Italic | Builtin::Bold => f(vec![c(Inline)], c(Inline)),
            Builtin::Text | Builtin::Code => f(vec![c(Text)], c(Inline)),
            Builtin::Cat => f(vec![list(c(Inline))], c(Inline)),
            Builtin::Key | Builtin::Button => f(vec![c(Text), c(Action)], c(Item)),
            Builtin::ExpansionItem | Builtin::ProseExpansionItem => f(vec![c(Text), c(Text)], c(Item)),
            Builtin::Either => f(vec![c(Action), c(Action)], c(Action)),
            Builtin::IntToText => f(vec![c(Int)], c(Text)),
            Builtin::Show => return Scheme { vars: 1, ty: f(vec![Ty::Gen(0)], c(Text)) },
            Builtin::ShowInline => return Scheme { vars: 1, ty: f(vec![Ty::Gen(0)], c(Inline)) },
            Builtin::Chars => f(vec![c(Text)], list(c(Text))),
            Builtin::TextLength => f(vec![c(Text)], c(Int)),
            Builtin::TextSlice => f(vec![c(Text), c(Int), c(Int)], c(Text)),
            Builtin::TextToInt => f(vec![c(Text)], Ty::Con(Option, vec![c(Int)])),
            Builtin::ReadFile => f(vec![c(Text)], Ty::Con(Result, vec![c(Text), c(Text)])),
            Builtin::WriteFile => f(vec![c(Text), c(Text)], c(Action)),
            Builtin::Command | Builtin::Insert => f(vec![c(Text)], c(Action)),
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
            (Builtin::Title, [Value::Int(level), body]) => {
                if !(1..=6).contains(level) {
                    return Err(format!("title level must be between 1 and 6, got {level}"));
                }
                Value::Block(Rc::new(Block::Heading(*level as u8, inline(body)?)))
            }
            (Builtin::Paragraph, [body]) => Value::Block(Rc::new(Block::Paragraph(inline(body)?))),
            (Builtin::Italic, [body]) => Value::Inline(Rc::new(Inline::Italic(vec![inline(body)?]))),
            (Builtin::Bold, [body]) => Value::Inline(Rc::new(Inline::Bold(vec![inline(body)?]))),
            (Builtin::Text, [t]) => Value::Inline(Rc::new(Inline::Text(text(t)?, None))),
            (Builtin::Code, [t]) => Value::Inline(Rc::new(Inline::Code(text(t)?))),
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
                Value::Item(Rc::new(Item::Expansion(Rc::new(Expansion { name, template, prose }))))
            }
            (Builtin::Either, [a, b]) => Value::Action(Rc::new(Action::Either(Box::new(action(a)?), Box::new(action(b)?)))),
            (Builtin::IntToText, [Value::Int(i)]) => Value::Text(i.to_string().into()),
            (Builtin::Show, [v]) => Value::Text(v.to_string().into()),
            (Builtin::ShowInline, [v]) => Value::Inline(Rc::new(match v {
                Value::Inline(i) => (**i).clone(),
                Value::Text(t) => Inline::Text(t.to_rc_str(), None),
                other => Inline::Text(other.to_string().into(), None),
            })),
            (Builtin::Chars, [Value::Text(t)]) => Value::list(t.chars().iter().map(|c| Value::Text(vec![*c].into())).collect()),
            (Builtin::TextLength, [Value::Text(t)]) => Value::Int(t.len() as i64),
            (Builtin::TextSlice, [Value::Text(t), Value::Int(start), Value::Int(end)]) => {
                let clamp = |i: i64| i.clamp(0, t.len() as i64) as usize;
                let (start, end) = (clamp(*start), clamp(*end));
                Value::Text(if start >= end { Default::default() } else { t.chars()[start..end].to_vec().into() })
            }
            (Builtin::TextToInt, [t]) => match text(t)?.trim().parse::<i64>() {
                Ok(i) => Value::some(Value::Int(i)),
                Err(_) => Value::none(),
            },
            (Builtin::Command, [c]) => Value::Action(Rc::new(Action::Command(text(c)?))),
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
