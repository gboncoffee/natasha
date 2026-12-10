//! SystemVerilog: its grammar declares no supertypes, but names its
//! categories as nodes of their own (`expression`, `statement_item`,
//! `module_item`…), which are its categories here.

use super::Semantics;
use crate::templates::Template;

const fn t(name: &'static str, doc: &'static str, body: &'static str) -> Template {
    Template { name, doc, body }
}

pub(crate) const SEMANTICS: Semantics = Semantics {
    templates: &[
        t("module", "module name (…); … endmodule", "module ${name} (\n\tinput logic ${clk}\n);\n\t${=items}\nendmodule"),
        t("always_ff", "always_ff @(posedge clk) begin … end", "always_ff @(posedge ${clk}) begin\n\t${=body}\nend"),
        t("always_comb", "always_comb begin … end", "always_comb begin\n\t${=body}\nend"),
        t("always_latch", "always_latch begin … end", "always_latch begin\n\t${=body}\nend"),
        t("initial", "initial begin … end", "initial begin\n\t${=body}\nend"),
        t("begin", "begin … end", "begin\n\t${=body}\nend"),
        t("if", "if (cond) begin … end", "if (${cond}) begin\n\t${=body}\nend"),
        t("else", "else begin … end", "else begin\n\t${=body}\nend"),
        t("case", "case (value) … endcase", "case (${=value})\n\t${match}: ${body};\n\tdefault: ${otherwise};\nendcase"),
        t("for", "for (init; cond; step) begin … end", "for (${init}; ${cond}; ${step}) begin\n\t${=body}\nend"),
        t("foreach", "foreach (array[i]) begin … end", "foreach (${array}[${i}]) begin\n\t${=body}\nend"),
        t("function", "function type name(…); … endfunction", "function ${type} ${name}(${args});\n\t${=body}\nendfunction"),
        t("task", "task name(…); … endtask", "task ${name}(${args});\n\t${=body}\nendtask"),
        t("assign", "assign name = value;", "assign ${name} = ${=value};"),
        t("logic", "logic [msb:0] name;", "logic [${msb}:0] ${name};"),
        t("generate", "generate … endgenerate", "generate\n\t${=items}\nendgenerate"),
    ],
    lists: &[
        ("list_of_port_declarations", ",\n"),
        ("list_of_port_connections", ",\n"),
        ("parameter_port_list", ",\n"),
        ("list_of_arguments", ", "),
        ("seq_block", "\n"),
    ],
    categories: &[
        (
            "expression",
            &["expression", "constant_expression", "primary", "mintypmax_expression", "constant_mintypmax_expression", "conditional_expression"],
        ),
        ("statement", &["statement_or_null", "statement", "statement_item", "function_statement_or_null", "function_statement"]),
        ("item", &["module_item", "package_item", "interface_item", "generate_region"]),
    ],
};
