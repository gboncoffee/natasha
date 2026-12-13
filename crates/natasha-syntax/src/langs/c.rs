//! C: its categories are its grammar's supertypes (`expression`,
//! `statement`, `type_specifier`, the declarators…).

use super::Semantics;
use crate::templates::Template;

const fn t(name: &'static str, doc: &'static str, body: &'static str) -> Template {
    Template { name, doc, body }
}

pub(crate) const SEMANTICS: Semantics = Semantics {
    templates: &[
        t("if", "if (cond) { … }", "if (${cond}) {\n\t${=body}\n}"),
        t("else", "else { … }", "else {\n\t${=body}\n}"),
        t("for", "for (init; cond; step) { … }", "for (${init}; ${cond}; ${step}) {\n\t${=body}\n}"),
        t("while", "while (cond) { … }", "while (${cond}) {\n\t${=body}\n}"),
        t("do", "do { … } while (cond);", "do {\n\t${=body}\n} while (${cond});"),
        t("switch", "switch (value) { case …: }", "switch (${=value}) {\ncase ${match}:\n\t${body}\n\tbreak;\n}"),
        t("case", "case value: … break;", "case ${value}:\n\t${=body}\n\tbreak;"),
        t("fn", "type name(params) { … }", "${type} ${name}(${params}) {\n\t${=body}\n}"),
        t("main", "int main(int argc, char **argv) { … }", "int main(int argc, char **argv) {\n\t${=body}\n\treturn 0;\n}"),
        t("struct", "struct name { … };", "struct ${name} {\n\t${type} ${field};\n};"),
        t("enum", "enum name { … };", "enum ${name} {\n\t${VALUE},\n};"),
        t("typedef", "typedef struct { … } name;", "typedef struct {\n\t${type} ${field};\n} ${name};"),
        t("include", "#include <header>", "#include <${header}>"),
        t("define", "#define NAME value", "#define ${NAME} ${value}"),
    ],
    lists: &[
        ("argument_list", ", "),
        ("parameter_list", ", "),
        ("initializer_list", ", "),
        ("enumerator_list", ",\n"),
        ("field_declaration_list", "\n"),
        ("compound_statement", "\n"),
        ("translation_unit", "\n"),
    ],
    categories: &[],
};
