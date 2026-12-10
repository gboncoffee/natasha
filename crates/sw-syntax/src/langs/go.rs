//! Go: its categories are its grammar's supertypes (`_expression`,
//! `_statement`, `_simple_statement`, `_type`…).

use super::Semantics;
use crate::templates::Template;

const fn t(name: &'static str, doc: &'static str, body: &'static str) -> Template {
    Template { name, doc, body }
}

pub(crate) const SEMANTICS: Semantics = Semantics {
    templates: &[
        t("if", "if cond { … }", "if ${cond} {\n\t${=body}\n}"),
        t("iferr", "if err != nil { return err }", "if err != nil {\n\treturn ${=err}\n}"),
        t("else", "else { … }", "else {\n\t${=body}\n}"),
        t("for", "for cond { … }", "for ${cond} {\n\t${=body}\n}"),
        t("fori", "for init; cond; post { … }", "for ${init}; ${cond}; ${post} {\n\t${=body}\n}"),
        t("forr", "for key, value := range items { … }", "for ${key}, ${value} := range ${items} {\n\t${=body}\n}"),
        t("switch", "switch value { case …: }", "switch ${=value} {\ncase ${match}:\n\t${body}\n}"),
        t("case", "case value: …", "case ${value}:\n\t${=body}"),
        t("func", "func name(params) { … }", "func ${name}(${params}) {\n\t${=body}\n}"),
        t("method", "func (r Type) name(params) { … }", "func (${r} ${Type}) ${name}(${params}) {\n\t${=body}\n}"),
        t("struct", "type Name struct { … }", "type ${Name} struct {\n\t${field} ${Type}\n}"),
        t("interface", "type Name interface { … }", "type ${Name} interface {\n\t${method}()\n}"),
        t("var", "var name = value", "var ${name} = ${=value}"),
        t("defer", "defer call()", "defer ${=call}"),
        t("go", "go call()", "go ${=call}"),
    ],
    lists: &[
        ("argument_list", ", "),
        ("parameter_list", ", "),
        ("literal_value", ", "),
        ("expression_list", ", "),
        ("type_arguments", ", "),
        ("type_parameter_list", ", "),
        ("field_declaration_list", "\n"),
        ("import_spec_list", "\n"),
        ("var_spec_list", "\n"),
        ("statement_list", "\n"),
        ("block", "\n"),
    ],
    categories: &[],
};
