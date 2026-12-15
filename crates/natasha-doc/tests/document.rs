use natasha_doc::format::{parse, print};
use natasha_doc::semantics::{self, anchor_offset};
use natasha_doc::{Document, Markup, Name, export};

fn round_trip(src: &str) {
    let t = parse(src).unwrap();
    assert_eq!(print(&t), src, "{t:?}");
}

#[test]
fn text_round_trips() {
    round_trip("plain\n\n<b>bold</b> <i>it <b>both</b></i> <a href=\"notes#x\">link</a>");
    round_trip("<h1>Title</h1>\nafter");
    round_trip("<ul>\n<li>a\n  <ul>\n  <li><input type=\"checkbox\" checked/> b</li>\n  </ul>\n</li>\n</ul>\n<ol start=\"3\">\n<li>c</li>\n</ol>");
    round_trip("a &lt;b&gt; &amp;lt; c");
    round_trip("");
    round_trip("\n");
}

#[test]
fn code_is_verbatim() {
    let src = "text\n<pre lang=\"rust\">\nfn main() { if a &lt; b && c { } }\n\n  *x*\n</pre>\nmore <code>&lt;b&gt;x&lt;/b&gt;</code> end";
    let t = parse(src).unwrap();
    assert_eq!(t.text, "text\nfn main() { if a < b && c { } }\n\n  *x*\nmore <b>x</b> end");
    let rust = Markup::Pre { lang: Name::new("rust"), tangle: Name::new(""), tags: Name::new("") };
    assert_eq!(t.line_kind(5), Some(rust));
    assert_eq!(t.line_kind(t.text.find("  *x*").unwrap()), Some(rust));
    assert_eq!(t.line_kind(t.text.find("more").unwrap()), None);
    assert!(t.marks.iter().any(|m| m.kind == Markup::Code && &t.text[m.start..m.end] == "<b>x</b>"));
    round_trip(src);
    // Old documents: code written as it was, in `<pre>` and `<pre closed>`.
    let t = parse("<pre closed>\nlet x = 1 < 2;\n</pre>\n").unwrap();
    assert_eq!(t.text, "let x = 1 < 2;");
    assert_eq!(print(&t), "<pre>\nlet x = 1 &lt; 2;\n</pre>\n");
    // An empty block is an empty line of code.
    let t = parse("<pre>\n</pre>\n").unwrap();
    assert_eq!((t.text.as_str(), t.line_kind(0)), ("", Some(Markup::Pre { lang: Name::new(""), tangle: Name::new(""), tags: Name::new("") })));
    // Two languages are two blocks.
    round_trip("<pre lang=\"a\">\nx\n</pre>\n<pre lang=\"b\">\ny\n</pre>\n");
}

#[test]
fn verses_are_lines_of_text() {
    let src = "before\n<verse>\nA line, <i>with a span</i>,\n\n  and &lt;another&gt;\n</verse>\nafter";
    let t = parse(src).unwrap();
    assert_eq!(t.text, "before\nA line, with a span,\n\n  and <another>\nafter");
    // Every line of it is a line of the verse, the empty one too.
    let kinds: Vec<Option<Markup>> = t.lines().map(|(s, _)| t.line_kind(s)).collect();
    assert_eq!(kinds, [None, Some(Markup::Verse { quote: false }), Some(Markup::Verse { quote: false }), Some(Markup::Verse { quote: false }), None]);
    assert!(t.marks.iter().any(|m| m.kind == Markup::Italic && &t.text[m.start..m.end] == "with a span"));
    round_trip(src);
    round_trip("<verse>\nalone\n</verse>\n");
    // An empty verse is an empty line of it; one not closed does not read.
    let t = parse("<verse>\n</verse>\n").unwrap();
    assert_eq!((t.text.as_str(), t.line_kind(0)), ("", Some(Markup::Verse { quote: false })));
    assert!(parse("<verse>\nnot closed\n").is_err());
    // A verse and a block of code after it are two blocks.
    round_trip("<verse>\nx\n</verse>\n<pre>\ny\n</pre>\n");
    // Exported, its lines stay broken, its stanzas apart.
    let t = parse("<verse>\none\n<b>two</b>\n\nthree\n</verse>\n").unwrap();
    assert_eq!(export::to_markdown(&t), "one\\\n**two**\n\nthree\n");
    assert!(export::to_html(&t, "V").contains("<p class=\"verse\">one\n<strong>two</strong>\n\nthree</p>"));
}

#[test]
fn quotes_hold_paragraphs_and_verses() {
    let src = "before\n<quote>\nA <i>quoted</i> paragraph.\n\n<verse>\nˈAs‧ˈ ar‧mas\n\nsecond stanza\n</verse>\nAnd &lt;another&gt;.\n</quote>\nafter";
    let t = parse(src).unwrap();
    assert_eq!(t.text, "before\nA quoted paragraph.\n\nˈAs‧ˈ ar‧mas\n\nsecond stanza\nAnd <another>.\nafter");
    let quoted = Some(Markup::Verse { quote: true });
    let kinds: Vec<Option<Markup>> = t.lines().map(|(s, _)| t.line_kind(s)).collect();
    assert_eq!(kinds, [None, Some(Markup::Quote), Some(Markup::Quote), quoted, quoted, quoted, Some(Markup::Quote), None]);
    // Its verse is a verse, scanned as any.
    let second = t.text.find("second").unwrap();
    assert!(natasha_doc::verse::in_scanned_verse(&t, second));
    let mas = t.text.find("mas").unwrap();
    assert_eq!(natasha_doc::verse::prev_syllable(&t, mas + 1), Some(mas));
    round_trip(src);
    round_trip("<quote>\n<verse>\nonly a verse\n</verse>\n</quote>\n");
    // A verse out of it and one in it are two verses.
    round_trip("<verse>\nout\n</verse>\n<quote>\n<verse>\nin\n</verse>\n</quote>\n");
    // An empty quote is an empty line of it; one not closed does not read.
    let t = parse("<quote>\n</quote>\n").unwrap();
    assert_eq!((t.text.as_str(), t.line_kind(0)), ("", Some(Markup::Quote)));
    assert!(parse("<quote>\nnot closed\n").is_err());
    assert!(parse("<quote>\n<verse>\nnot closed\n</quote>\n").is_err());
    // Exported: a blockquote of its paragraphs and verses; in Markdown,
    // each line after `>`.
    let t = parse("<quote>\nSaid:\n<verse>\none\n<b>two</b>\n</verse>\n</quote>\n").unwrap();
    assert_eq!(export::to_markdown(&t), "> Said:\n>\n> one\\\n> **two**\n");
    assert!(
        export::to_html(&t, "Q").contains("<blockquote>\n<p>Said:</p>\n<p class=\"verse\">one\n<strong>two</strong></p>\n</blockquote>\n"),
        "{}",
        export::to_html(&t, "Q")
    );
}

#[test]
fn verses_are_scanned_in_their_text() {
    // A stress anywhere in a syllable stresses it from its start.
    let t = parse("<verse>\nAsˈ‧ ar‧ˈma<b>s</b>\n</verse>\nnot aˈ verse").unwrap();
    assert_eq!(t.text, "ˈAs‧ ar‧ˈmas\nnot aˈ verse");
    round_trip("<verse>\nˈAs‧ˈ ar‧mas\n</verse>\n");
    // Exported, a verse is read without its scansion.
    let t = parse("<verse>\nˈAs‧ˈ ar‧<b>mas</b>\n</verse>\n").unwrap();
    assert_eq!(export::to_markdown(&t), "As ar**mas**\n");
    assert!(export::to_html(&t, "V").contains("<p class=\"verse\">As ar<strong>mas</strong></p>"));
}

#[test]
fn blocks_of_code_name_the_files_they_are_tangled_to() {
    let src = "<pre lang=\"rust\" tangle=\"src/a.rs\">\nx\n</pre>\n<pre lang=\"rust\" tangle=\"src/b.rs\">\ny\n</pre>\n<pre tangle=\"no\">\nz\n</pre>\n";
    round_trip(src);
    let t = parse(src).unwrap();
    assert_eq!(t.line_kind(0), Some(Markup::Pre { lang: Name::new("rust"), tangle: Name::new("src/a.rs"), tags: Name::new("") }));
    // The same language, but two files: two blocks.
    let blocks = semantics::code_blocks(&t);
    let seen: Vec<(&str, &str, &str)> = blocks.iter().map(|b| (b.lang.as_str(), b.tangle.as_str(), b.text.as_str())).collect();
    assert_eq!(seen, [("rust", "src/a.rs", "x"), ("rust", "src/b.rs", "y"), ("", "no", "z")]);
    // Rendered, they are code as any other.
    assert_eq!(export::to_markdown(&t).matches("```rust").count(), 2);
    // Their tags, as written; other tags, another block.
    let t = parse("<pre lang=\"sh\" tags=\"task raw\">\nmake\n</pre>\n<pre lang=\"sh\">\nls\n</pre>\n").unwrap();
    let blocks = semantics::code_blocks(&t);
    let seen: Vec<(&str, &str)> = blocks.iter().map(|b| (b.tags.as_str(), b.text.as_str())).collect();
    assert_eq!(seen, [("task raw", "make"), ("", "ls")]);
}

#[test]
fn anchors() {
    let src = "one <a id=\"here\"></a>two\n<h2>Next steps</h2>";
    let t = parse(src).unwrap();
    assert_eq!(t.text, "one two\nNext steps");
    round_trip(src);
    assert_eq!(anchor_offset(&t, "here"), Some(4));
    assert_eq!(anchor_offset(&t, "next-steps"), Some(8));
    let t = parse("<a id=\"x\"/>a").unwrap();
    assert_eq!((t.text.as_str(), t.anchors.len()), ("a", 1));
}

#[test]
fn metadata() {
    let d = Document::parse("<meta creation=\"2026\"/>\n<b>x</b>").unwrap();
    assert_eq!(d.meta("creation"), Some("2026"));
    assert_eq!(d.text.text, "x");
    assert_eq!(d.source(), "<meta creation=\"2026\"/>\n<b>x</b>");
}

#[test]
fn errors() {
    assert!(parse("<pre>\nx").is_err());
    assert!(parse("<ul>\n<li>a").is_err());
}

#[test]
fn what_the_text_means() {
    let src = "<h1>Plan</h1>\nIntro with <a href=\"notes#ideas\">ideas</a>.\n<h2>Today</h2>\n<ul>\n<li><input type=\"checkbox\"/> write</li>\n<li><input type=\"checkbox\" checked/> read</li>\n</ul>\n<h2>Today</h2>\n<pre lang=\"sh\">\nls\npwd\n</pre>\n";
    let t = parse(src).unwrap();
    let outline = semantics::outline(&t);
    let slugs: Vec<&str> = outline.iter().map(|h| h.slug.as_str()).collect();
    assert_eq!(slugs, ["plan", "today", "today-1"]);
    assert_eq!(outline.iter().map(|h| (h.level, h.line)).collect::<Vec<_>>(), [(1, 1), (2, 3), (2, 6)]);
    let tasks = semantics::tasks(&t);
    assert_eq!(tasks.len(), 2);
    assert_eq!((tasks[0].text.as_str(), tasks[0].done, tasks[0].section.clone()), ("write", false, vec!["Plan".to_string(), "Today".into()]));
    assert!(tasks[1].done);
    let links = semantics::links(&t);
    assert_eq!((links[0].text.as_str(), links[0].target.as_str(), links[0].line), ("ideas", "notes#ideas", 2));
    let code = semantics::code_blocks(&t);
    assert_eq!((code[0].lang.as_str(), code[0].text.as_str(), code[0].line, code[0].lines), ("sh", "ls\npwd", 7, 2));
    let s = semantics::summary(&t);
    assert_eq!((s.tasks, s.done, s.headings, s.links, s.code_blocks), (2, 1, 3, 1, 1));
}

#[test]
fn images_are_spans_described_by_their_text() {
    let src = "see <img src=\"pics/cat.png\" alt=\"A &quot;cat&quot; &lt;3\"/> and <b><img src=\"~/x.jpg\"/></b> here";
    let t = parse(src).unwrap();
    assert_eq!(t.text, "see A \"cat\" <3 and ~/x.jpg here");
    assert!(t.marks.iter().any(|m| m.kind == Markup::Image(Name::new("pics/cat.png"), Name::new("")) && &t.text[m.start..m.end] == "A \"cat\" <3"));
    assert!(t.marks.iter().any(|m| m.kind == Markup::Image(Name::new("~/x.jpg"), Name::new("")) && &t.text[m.start..m.end] == "~/x.jpg"));
    round_trip(src);
    // As HTML writes it, without a slash nor a text: its path is its text.
    let t = parse("<img src=\"a.png\" alt=\"\">").unwrap();
    assert_eq!(t.text, "a.png");
    assert_eq!(print(&t), "<img src=\"a.png\"/>");
    // Without a path, it is text.
    assert_eq!(parse("<img alt=\"x\"/>").unwrap().text, "<img alt=\"x\"/>");
    // Its text is plain: no span inside it, nor an image holding one.
    let mut t = parse("an image").unwrap();
    assert!(t.wrap(3, 8, Markup::Image(Name::new("i.png"), Name::new(""))));
    assert!(!t.wrap(4, 6, Markup::Bold) && !t.wrap(3, 8, Markup::Link(Name::new("x"))));
    let mut t = parse("<b>a</b>b").unwrap();
    assert!(!t.wrap(0, 2, Markup::Image(Name::new("i.png"), Name::new(""))));
    // Exported, as Markdown and HTML images.
    let t = parse("<img src=\"c.png\" alt=\"A *cat*\"/>").unwrap();
    assert_eq!(export::to_markdown(&t), "![A \\*cat\\*](c.png)\n");
    let html = export::to_html(&t, "x");
    assert!(html.contains("<p><img src=\"c.png\" alt=\"A *cat*\"></p>"), "{html}");
}

#[test]
fn exports() {
    let src = "<h1>T</h1>\na <b>b</b> <code>c</code>\nnext\n\npara <a href=\"x#y\">l</a>\n<ul>\n<li>i</li>\n  <ol>\n  <li>n</li>\n  </ol>\n<li><input type=\"checkbox\" checked/> d</li>\n</ul>\n<pre lang=\"rs\">\nlet a = 1;\n</pre>\n";
    let t = parse(src).unwrap();
    assert_eq!(
        export::to_markdown(&t),
        "# T\n\na **b** `c`\n\nnext\n\npara [l](x#y)\n\n- i\n  1. n\n- [x] d\n\n```rs\nlet a = 1;\n```\n"
    );
    let html = export::to_html(&t, "T");
    assert!(html.contains("<h1 id=\"t\">T</h1>"), "{html}");
    // Every line is a paragraph; an empty one is left out.
    assert!(html.contains("<p>a <strong>b</strong> <code>c</code></p>\n<p>next</p>\n<p>para "), "{html}");
    assert!(html.contains("<a href=\"x.html#y\">l</a>"), "{html}");
    assert!(html.contains("<ul><li>i\n<ol><li>n</li></ol></li>\n<li><input type=\"checkbox\" checked disabled> d</li></ul>"), "{html}");
    assert!(html.contains("<pre><code class=\"language-rs\">let a = 1;</code></pre>"), "{html}");
}

#[test]
fn titles_blocks_of_code_images_and_documents_have_tags() {
    round_trip("<h2 tags=\"sidebar footer\">Navigation</h2>\nx");
    round_trip("<pre lang=\"html\" tangle=\"a.html\" tags=\"raw\">\n&lt;hr&gt;\n</pre>\n");
    round_trip("a <img src=\"me.png\" alt=\"Me\" tags=\"favicon hidden\"/> b <img src=\"i.png\" tags=\"x\"/>");
    let t = parse("<img src=\"i.png\" tags=\" x \"/>").unwrap();
    assert_eq!(t.marks[0].kind, Markup::Image(Name::new("i.png"), Name::new("x")));
    // Each once, one space between them.
    let t = parse("<h1 tags=\" a  b a \">T</h1>").unwrap();
    assert_eq!(print(&t), "<h1 tags=\"a b\">T</h1>");
    assert_eq!(t.marks[0].kind.tags().map(|n| n.get().to_string()).as_deref(), Some("a b"));
    // A block of code is lines of the same tags too.
    let t = parse("<pre tags=\"raw\">\na\n</pre>\n<pre>\nb\n</pre>\n").unwrap();
    assert_eq!(semantics::code_blocks(&t).len(), 2);
    let doc = Document::parse("<meta tags=\"no_date\"/>\nx").unwrap();
    assert_eq!(doc.meta("tags"), Some("no_date"));
}

#[test]
fn what_is_tagged_hidden_is_not_exported() {
    // A title with its section, an image (a paragraph of only hidden images
    // is none), a block of code; an image tagged `favicon` is the icon, and
    // shown.
    let src = "<h1 tags=\"hidden\">Draft</h1>\nnot yet <a href=\"x\">x</a>\n<h2>Under it</h2>\nnor this\n<h1>Done</h1>\nshown <img src=\"me.png\" alt=\"Me\" tags=\"hidden\"/>here\n<img src=\"i.png\" tags=\"hidden\"/> \n<pre lang=\"sh\" tags=\"hidden\">\nsecret\n</pre>\n<pre lang=\"sh\">\nls\n</pre>\n<img src=\"i.png\" alt=\"Icon\" tags=\"favicon\"/>\n";
    let t = parse(src).unwrap();
    let html = export::to_html(&t, "T");
    assert!(
        html.contains("<main>\n<h1 id=\"done\">Done</h1>\n<p>shown here</p>\n<pre><code class=\"language-sh\">ls</code></pre>\n<p><img src=\"i.png\" alt=\"Icon\"></p>\n</main>"),
        "{html}"
    );
    assert!(html.contains("<link rel=\"icon\" href=\"i.png\">"), "{html}");
    assert_eq!(export::title(&t).as_deref(), Some("Done"));
    assert_eq!(export::to_markdown(&t), "# Done\n\nshown here\n\n```sh\nls\n```\n\n![Icon](i.png)\n");
    // A sidebar whose title is hidden is none.
    let t = parse("<h1 tags=\"sidebar hidden\">Nav</h1>\n<a href=\"a\">A</a>\n<h1>T</h1>\n").unwrap();
    let html = export::to_html(&t, "T");
    assert!(!html.contains("<nav") && !html.contains("A</a>"), "{html}");
}

#[test]
fn blocks_of_code_tagged_raw_are_exported_as_they_are() {
    let src = "a\n<pre lang=\"html\" tags=\"raw\">\n&lt;div class=\"x\"&gt;&amp;amp; *b*&lt;/div&gt;\n&lt;br&gt;\n</pre>\nb\n";
    let t = parse(src).unwrap();
    assert_eq!(t.text, "a\n<div class=\"x\">&amp; *b*</div>\n<br>\nb\n");
    let html = export::to_html(&t, "R");
    assert!(html.contains("<main>\n<p>a</p>\n<div class=\"x\">&amp; *b*</div>\n<br>\n<p>b</p>\n</main>"), "{html}");
    assert_eq!(export::to_markdown(&t), "a\n\n<div class=\"x\">&amp; *b*</div>\n<br>\n\nb\n");
    // Without the tag, it is code.
    let t = parse("<pre>\n<b>\n</pre>\n").unwrap();
    let html = export::to_html(&t, "R");
    assert!(html.contains("<pre><code>&lt;b&gt;</code></pre>"), "{html}");
    // In a sidebar too.
    let t = parse("<h1 tags=\"sidebar\">Nav</h1>\n<pre tags=\"raw\">\n<hr>\n</pre>\n<h1>T</h1>\n").unwrap();
    let html = export::to_html(&t, "T");
    assert!(html.contains("<nav id=\"sidebar\">\n<hr>\n<button"), "{html}");
}
