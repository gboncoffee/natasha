//! Rust: its categories are its grammar's supertypes (`_expression`,
//! `_pattern`, `_type`, `_declaration_statement`…).

use super::Semantics;
use crate::templates::Template;

const fn t(name: &'static str, doc: &'static str, body: &'static str) -> Template {
    Template { name, doc, body }
}

pub(crate) const SEMANTICS: Semantics = Semantics {
    templates: &[
        t("let", "let name = value;", "let ${name} = ${=value};"),
        t("letmut", "let mut name = value;", "let mut ${name} = ${=value};"),
        t("if", "if cond { … }", "if ${cond} {\n\t${=body}\n}"),
        t("iflet", "if let pattern = value { … }", "if let ${pattern} = ${value} {\n\t${=body}\n}"),
        t("else", "else { … }", "else {\n\t${=body}\n}"),
        t("match", "match value { pattern => result, }", "match ${=value} {\n\t${pattern} => ${result},\n}"),
        t("arm", "pattern => result,", "${pattern} => ${=result},"),
        t("for", "for item in iter { … }", "for ${item} in ${iter} {\n\t${=body}\n}"),
        t("while", "while cond { … }", "while ${cond} {\n\t${=body}\n}"),
        t("whilelet", "while let pattern = value { … }", "while let ${pattern} = ${value} {\n\t${=body}\n}"),
        t("loop", "loop { … }", "loop {\n\t${=body}\n}"),
        t("fn", "fn name(params) { … }", "fn ${name}(${params}) {\n\t${=body}\n}"),
        t("struct", "struct Name { field: Type, }", "struct ${Name} {\n\t${field}: ${Type},\n}"),
        t("enum", "enum Name { Variant, }", "enum ${Name} {\n\t${Variant},\n}"),
        t("impl", "impl Type { … }", "impl ${Type} {\n\t${=items}\n}"),
        t("impltrait", "impl Trait for Type { … }", "impl ${Trait} for ${Type} {\n\t${=items}\n}"),
        t("trait", "trait Name { … }", "trait ${Name} {\n\t${=items}\n}"),
        t("mod", "mod name { … }", "mod ${name} {\n\t${=items}\n}"),
        t("test", "#[test] fn name() { … }", "#[test]\nfn ${name}() {\n\t${=body}\n}"),
        t("closure", "|args| body", "|${args}| ${=body}"),
        t("Some", "Some(value)", "Some(${=value})"),
        t("Ok", "Ok(value)", "Ok(${=value})"),
        t("Err", "Err(value)", "Err(${=value})"),
        t("dbg", "dbg!(value)", "dbg!(${=value})"),
    ],
    lists: &[
        ("arguments", ", "),
        ("parameters", ", "),
        ("tuple_expression", ", "),
        ("array_expression", ", "),
        ("type_arguments", ", "),
        ("type_parameters", ", "),
        ("use_list", ", "),
        ("field_declaration_list", ",\n"),
        ("field_initializer_list", ",\n"),
        ("enum_variant_list", ",\n"),
        ("match_block", "\n"),
        ("block", "\n"),
        ("declaration_list", "\n"),
    ],
    categories: &[],
};
