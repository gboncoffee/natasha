//! Built-in functions. Their types live in [`crate::types::builtin_scheme`].

use std::rc::Rc;

use crate::value::{Action, Block, Inline, Item, Value};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Builtin {
    Title,
    Paragraph,
    Italic,
    Bold,
    Text,
    Code,
    Cat,
    Key,
    Button,
    Command,
    IntToText,
    Show,
    ShowInline,
}

impl Builtin {
    pub const ALL: [Builtin; 13] = [
        Builtin::Title,
        Builtin::Paragraph,
        Builtin::Italic,
        Builtin::Bold,
        Builtin::Text,
        Builtin::Code,
        Builtin::Cat,
        Builtin::Key,
        Builtin::Button,
        Builtin::Command,
        Builtin::IntToText,
        Builtin::Show,
        Builtin::ShowInline,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Builtin::Title => "title",
            Builtin::Paragraph => "paragraph",
            Builtin::Italic => "italic",
            Builtin::Bold => "bold",
            Builtin::Text => "text",
            Builtin::Code => "code",
            Builtin::Cat => "cat",
            Builtin::Key => "key",
            Builtin::Button => "button",
            Builtin::Command => "command",
            Builtin::IntToText => "int_to_text",
            Builtin::Show => "show",
            Builtin::ShowInline => "show_inline",
        }
    }

    pub fn lookup(name: &str) -> Option<Builtin> {
        Builtin::ALL.into_iter().find(|b| b.name() == name)
    }

    /// Applies the builtin. Arguments are already type checked.
    pub fn apply(self, args: &[Value]) -> Result<Value, String> {
        let inline = |v: &Value| match v {
            Value::Inline(i) => Ok((**i).clone()),
            other => Err(format!("expected rich text, found {other}")),
        };
        let text = |v: &Value| match v {
            Value::Text(t) => Ok(t.clone()),
            other => Err(format!("expected text, found {other}")),
        };
        let action = |v: &Value| match v {
            Value::Action(a) => Ok((**a).clone()),
            other => Err(format!("expected an action, found {other}")),
        };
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
            (Builtin::Text, [t]) => Value::Inline(Rc::new(Inline::Text(text(t)?))),
            (Builtin::Code, [t]) => Value::Inline(Rc::new(Inline::Code(text(t)?))),
            (Builtin::Cat, [list]) => {
                let items = list.as_list().ok_or("cat expects a list")?;
                Value::Inline(Rc::new(Inline::Seq(items.iter().map(inline).collect::<Result<_, _>>()?)))
            }
            (Builtin::Key, [k, a]) => Value::Item(Rc::new(Item::Key(text(k)?, action(a)?))),
            (Builtin::Button, [l, a]) => Value::Item(Rc::new(Item::Button(text(l)?, action(a)?))),
            (Builtin::Command, [c]) => Value::Action(Rc::new(Action::Command(text(c)?))),
            (Builtin::IntToText, [Value::Int(i)]) => Value::Text(i.to_string().into()),
            (Builtin::Show, [v]) => Value::Text(v.to_string().into()),
            (Builtin::ShowInline, [v]) => Value::Inline(Rc::new(match v {
                Value::Inline(i) => (**i).clone(),
                Value::Text(t) => Inline::Text(t.clone()),
                other => Inline::Text(other.to_string().into()),
            })),
            (b, args) => return Err(format!("bad arguments to `{}`: {args:?}", b.name())),
        })
    }
}
