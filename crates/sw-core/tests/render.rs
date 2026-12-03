//! Render backends: std.hypertext.render and exporting with a backend.

mod common;

use common::*;

fn markdown(src: &str) -> String {
    ok(src).export_with("std/hypertext/render.markdown").unwrap().to_string()
}

fn html(src: &str) -> String {
    let page = ok(src).export_with("std/hypertext/render.html").unwrap().to_string();
    let body = page.split_once("<body>\n").expect("a body").1;
    body.split_once("\n</body>").expect("a body").0.to_string()
}

#[test]
fn line_breaks_and_paragraphs() {
    let src = "/*a\nb\n\nc\n\n\n  d  */";
    assert_eq!(markdown(src), "a\\\nb\n\nc\n\nd\n");
    assert_eq!(html(src), "<p>a<br>\nb</p>\n<p>c</p>\n<p>d</p>");
}

#[test]
fn styles_across_paragraphs_are_kept_on_both_sides() {
    assert_eq!(markdown("italic(/*a\n\nb*/)"), "*a*\n\n*b*\n");
    assert_eq!(html("italic(/*a\n\nb*/)"), "<p><em>a</em></p>\n<p><em>b</em></p>");
}

#[test]
fn titles_are_recognized_by_size() {
    let src = "title(1, /*One*/); title(2, /*Two*/); /*text*/";
    assert_eq!(markdown(src), "# One\n\n## Two\n\ntext\n");
    assert_eq!(html(src), "<h1>One</h1>\n<h2>Two</h2>\n<p>text</p>");
    let page = ok(src).export_with("std/hypertext/render.html").unwrap();
    assert!(page.contains("<title>One</title>"), "{page}");
}

#[test]
fn markdown_styles_and_escapes() {
    assert_eq!(markdown("italic(bold(/*x*/)); /* */; strike(/*s*/); /* */; underline(/*u*/)"), "***x*** ~~s~~ <u>u</u>\n");
    assert_eq!(markdown("/*a */ bold(/*b */) /*c*/"), "a **b** c\n");
    assert_eq!(markdown("/*1 * 2 <x> #*/"), "1 \\* 2 \\<x\\> \\#\n");
    assert_eq!(markdown("code(\"a*b\")"), "`a*b`\n");
    assert_eq!(markdown("color(\"#ff0000\", size(10, font(\"Serif\", /*r*/)))"), "r\n");
}

#[test]
fn html_keeps_every_attribute() {
    let out = html("color(\"#ff0000\", background(\"#00ff0080\", size(10, font(\"Serif\", /*a & b*/))))");
    assert_eq!(
        out,
        "<p><span style=\"color: #ff0000\"><span style=\"background-color: #00ff0080\"><span style=\"font-size: 10pt\">\
         <span style=\"font-family: 'Serif'\">a &amp; b</span></span></span></span></p>"
    );
    assert_eq!(html("bold(/*b*/); underline(/*u*/); strike(/*s*/)"), "<p><strong>b</strong><u>u</u><s>s</s></p>");
    assert!(html("code(\"<x>\")").starts_with("<p><code>"), "code is <code>");
}

#[test]
fn outputs_and_errors() {
    assert_eq!(markdown("1 + 2;"), "```\n3 : Int\n```\n");
    assert_eq!(html("1 + 2;"), "<pre><code>3 : Int</code></pre>");
    let e = engine("1 + true;");
    let md = e.export_with("std/hypertext/render.markdown").unwrap();
    assert!(md.starts_with("> **error:**"), "{md}");
    assert!(e.export_with("std/hypertext/render.html").unwrap().contains("<p class=\"error\">"));
}

#[test]
fn content_is_data() {
    let e = ok("title(1, /*T*/); /*x*/ underline(/*y*/); 2;");
    let content = e.document().content_value().to_string();
    assert_eq!(
        content,
        "[Paragraph([Styled(Size(24), [Styled(Bold, [Plain(\"T\")])])]), \
         Paragraph([Plain(\"x\"), Styled(Underline, [Plain(\"y\")])]), Output(\"2\", \"Int\")]"
    );
    assert_eq!(last("let hypertext = import \"std/hypertext\"; hypertext.rich(color(\"#AbCdEf\", /*c*/))"), "[Styled(Color(\"#abcdef\"), [Plain(\"c\")])]");
}

#[test]
fn any_function_of_the_content_is_a_backend() {
    let dir = std::env::temp_dir().join(format!("sw-render-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("backends.sw"), "let count = fn(content) int_to_text(length(content)) end;").unwrap();
    std::fs::write(dir.join("doc.sw"), "/*a*/ 1; /*b*/").unwrap();
    let e = sw_core::Engine::open(&dir.join("doc.sw")).unwrap();
    assert_eq!(&*e.export_with("./backends.count").unwrap(), "3");
    assert!(e.export_with("./backends.missing").is_err());
    assert!(e.export_with("nothing").is_err());
    // A backend of the document itself, through the `export` action.
    let e = ok("let render = import \"std/hypertext/render\"; /*x*/ export(\"out.md\", render.markdown);");
    let sw_core::Value::Action(a) = e.cell_value(*e.items().last().unwrap()).unwrap() else { panic!() };
    let sw_core::Action::Export(path, backend) = &**a else { panic!("{a}") };
    assert!(path.ends_with("out.md"));
    // The export cell's own value is an output block of the content.
    assert!(e.export(&backend.0).unwrap().starts_with("x\n"));
    std::fs::remove_dir_all(&dir).unwrap();
}
