//! The Markdown and HTML a mod sends, as blocks and parts; and that no
//! source, however odd, breaks what drawing relies on.
use super::*;
use std::ops::Add as _;

fn read(source: &str) -> Document {
    let options = Options::default();
    Document::read(
        source,
        TextFormat::Markdown,
        options,
        &mut Budget::default(),
    )
}

fn html(source: &str) -> Document {
    let options = Options::default();
    Document::read(source, TextFormat::Html, options, &mut Budget::default())
}

fn texts(document: &Document) -> Vec<&str> {
    document.pieces.iter().map(|piece| &*piece.text).collect()
}

/// Each part's text with the letters of its styles.
fn parts(piece: &Piece) -> Vec<(&str, String)> {
    let styles = |look: Look| {
        let on = [
            (look.bold, 'b'),
            (look.italic, 'i'),
            (look.strike, 's'),
            (look.code, 'c'),
            (look.link.is_some(), 'l'),
            (look.image.is_some(), 'm'),
        ];
        on.iter().filter(|s| s.0).map(|s| s.1).collect()
    };
    piece
        .ranges()
        .map(|(range, look)| (&piece.text[range], styles(look)))
        .collect()
}

fn line(source: &str) -> Vec<(String, String)> {
    let document = read(source);
    assert_eq!(document.pieces.len(), 1, "{source}: {document:?}");
    let parts = parts(&document.pieces[0]);
    let owned = parts.into_iter().map(|(text, style)| (text.into(), style));
    owned.collect()
}

fn says(source: &str, expected: &[(&str, &str)]) {
    let line = line(source);
    let line: Vec<_> = line.iter().map(|(a, b)| (&**a, &**b)).collect();
    assert_eq!(line, expected, "{source}");
}

#[test]
fn styles_nest_and_what_does_not_close_stays_text() {
    says(
        "a **b _c_** d",
        &[("a ", ""), ("b ", "b"), ("c", "bi"), (" d", "")],
    );
    says("***both***", &[("both", "bi")]);
    says(
        "~~gone~~ `a * b*`",
        &[("gone", "s"), (" ", ""), ("a * b*", "c")],
    );
    says(
        "snake_case_name 2 * 3 * 4",
        &[("snake_case_name 2 * 3 * 4", "")],
    );
    says("**open and `open", &[("**open and `open", "")]);
    says("**強調**です", &[("強調", "b"), ("です", "")]);
    says(r"\*no\* &lt;b&gt; &#x41;", &[("*no* <b> A", "")]);
    says("one\ntwo  \nthree\\\nfour", &[("one two\nthree\nfour", "")]);
    says("``a ` b``", &[("a ` b", "c")]);
}

#[test]
fn only_checked_web_addresses_are_links() {
    let source = "[**a** b](https://e.com/x_(y) \"t\") [f](file:///etc) [j](javascript:x) \
                  <https://f.com> (https://g.com/a_b_c).";
    let document = read(source);
    let piece = &document.pieces[0];
    assert_eq!(&*piece.text, "a b f j https://f.com (https://g.com/a_b_c).");
    let links: Vec<&str> = piece.links.iter().map(|link| &**link).collect();
    let expected = [
        "https://e.com/x_(y)",
        "https://f.com",
        "https://g.com/a_b_c",
    ];
    assert_eq!(links, expected);
    let link = |offset| piece.link_at(offset).map(|link| &**link);
    assert_eq!(link(0), Some(expected[0]));
    assert_eq!(link(4), None);
    assert_eq!(link(8), Some(expected[1]));
}

#[test]
fn blocks_keep_their_depth_and_signs() {
    let source = "# Title #\n\nUnder\n===\n- a\n  more\n  - b\n\n    par\n1. one\n2. two\n\
                  - [x] done\n\n> quoted\nlazy\n\n---\n    code\n     in\n";
    let document = read(source);
    let place = |indent, quote, marker: Option<&str>| Place {
        indent,
        quote,
        marker: marker.map(str::to_owned),
    };
    let found: Vec<_> = document
        .blocks
        .iter()
        .map(|block| {
            let (kind, piece) = match &block.body {
                Body::Text(piece) => ("text", *piece),
                Body::Heading { level: 1, piece } => ("h1", *piece),
                Body::Code { piece, .. } => ("code", *piece),
                Body::Rule => return (block.place.clone(), "rule", ""),
                other => panic!("{other:?}"),
            };
            (block.place.clone(), kind, &*document.pieces[piece].text)
        })
        .collect();
    assert_eq!(
        found,
        [
            (place(0, 0, None), "h1", "Title"),
            (place(0, 0, None), "h1", "Under"),
            (place(1, 0, Some("•")), "text", "a more"),
            (place(2, 0, Some("•")), "text", "b"),
            (place(2, 0, None), "text", "par"),
            (place(1, 0, Some("1.")), "text", "one"),
            (place(1, 0, Some("2.")), "text", "two"),
            (place(1, 0, Some("☑")), "text", "done"),
            (place(0, 1, None), "text", "quoted lazy"),
            (place(0, 0, None), "rule", ""),
            (place(0, 0, None), "code", "code\n in"),
        ]
    );
}

#[test]
fn a_fence_keeps_its_text_as_it_is() {
    let source = "- x\n  ```rust title\n  let a = \"**b**\";\n\n    # no\n  ```\n~~~\nopen <b>";
    let document = read(source);
    let code: Vec<_> = document
        .blocks
        .iter()
        .filter_map(|block| match &block.body {
            Body::Code {
                piece, language, ..
            } => Some((&**language, &*document.pieces[*piece].text)),
            _ => None,
        })
        .collect();
    assert_eq!(
        code,
        [("rust", "let a = \"**b**\";\n\n  # no"), ("", "open <b>")]
    );
}

#[test]
fn a_table_has_one_piece_for_each_cell() {
    let source = "before\n| a | b |\n|:-:|--:|\n| `x \\| y` | **z** |\n| only |\n\nafter | not";
    let document = read(source);
    let expected = ["before", "a", "b", "x | y", "z", "only", "", "after | not"];
    assert_eq!(texts(&document), expected);
    let Body::Table {
        first,
        columns,
        rows,
        align,
    } = &document.blocks[1].body
    else {
        panic!("{:?}", document.blocks);
    };
    assert_eq!((*first, *columns, *rows), (1, 2, 3));
    assert_eq!(align, &[Align::Center, Align::End]);
    assert!(document.pieces[1..7].iter().all(|piece| piece.cell));
    assert!(!document.pieces[0].cell && !document.pieces[7].cell);
}

#[test]
fn html_is_read_as_its_text() {
    let source = "<style>p{}</style><h2>Hi &amp; bye</h2>\n<p>a <b>bold</b>\n word<br>next</p>\
                  <ul><li>one</li><li><a href=\"https://e.com\">two</a></li></ul>\
                  <img src=\"http://h/i.png\" alt=\"logo\"><pre>x\n  y</pre>";
    let document = html(source);
    let expected = [
        "Hi & bye",
        "a bold word\nnext",
        "one",
        "two",
        "logo",
        "x\n  y",
    ];
    assert_eq!(texts(&document), expected);
    assert!(matches!(
        document.blocks[0].body,
        Body::Heading { level: 2, .. }
    ));
    assert_eq!(document.blocks[2].place.marker.as_deref(), Some("•"));
    assert_eq!(&*document.pieces[3].links[0], "https://e.com");
    assert_eq!(document.pieces[4].images[0].source, "http://h/i.png");
}

/// What drawing takes for granted; GPUI panics on parts that do not fit.
fn holds(document: &Document, source: &str) {
    let name: String = source.chars().take(40).collect();
    for piece in &document.pieces {
        let mut end = 0;
        for (range, look) in piece.ranges() {
            assert!(piece.text.is_char_boundary(range.end), "{name}");
            assert!(look.link.is_none_or(|l| l < piece.links.len()), "{name}");
            assert!(look.image.is_none_or(|i| i < piece.images.len()), "{name}");
            end = range.end;
        }
        assert_eq!(end, piece.text.len(), "{name}");
    }
    for block in &document.blocks {
        let last = match &block.body {
            Body::Text(piece) | Body::Heading { piece, .. } | Body::Code { piece, .. } => *piece,
            Body::Table {
                first,
                columns,
                rows,
                ..
            } => first + columns * rows - 1,
            Body::Rule => continue,
        };
        assert!(last < document.pieces.len(), "{name}");
    }
}

#[test]
fn a_hostile_source_is_bounded_and_whole() {
    let size = 200_000;
    let signs = [
        "[",
        "![",
        "](",
        "[](<",
        "*a",
        "**a ",
        "`",
        "``` ",
        "<",
        "<a \"",
        "<!--",
        "&",
        "\\",
        "> ",
        "- ",
        "- a\n",
        "1. ",
        "#\n",
        "---\n",
        "|a|b|\n|-|-|\n",
        "_é_ ",
        "h",
        "https://a.b ",
        "\t",
        "é  \n",
        "`é  \n` ",
        "~~é~~",
        "<script>",
        "|",
        "[a](b)",
        "<ul><li>",
    ];
    let start = std::time::Instant::now();
    for sign in signs {
        let source = sign.repeat(size / sign.len());
        for document in [read(&source), html(&source)] {
            holds(&document, &source);
            assert!(document.blocks.len() <= UNITS, "{sign}");
            assert!(document.pieces.len() <= UNITS, "{sign}");
        }
    }
    // Pseudo-random mixes of all of them.
    let mut seed = 7u32;
    for _ in 0..400 {
        let mut source = String::new();
        for _ in 0..40 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            source.push_str(signs[(seed >> 16) as usize % signs.len()]);
        }
        holds(&read(&source), &source);
        holds(&html(&source), &source);
    }
    // Unoptimised, with every source at the size of a long reply.
    assert!(start.elapsed().as_secs() < 60, "{:?}", start.elapsed());
}

#[test]
fn text_over_the_budget_is_kept_as_typed() {
    let source = "- a\n".repeat(UNITS) + "the **end**";
    let document = read(&source);
    let last = document.pieces.last().map(|piece| &*piece.text);
    assert!(last.is_some_and(|text| text.ends_with("- a\nthe **end**")));
    let mut budget = Budget::default();
    let options = Options::default();
    for _ in 0..3 {
        let next = Document::read(&source, TextFormat::Markdown, options, &mut budget);
        assert!(
            next.pieces
                .last()
                .is_some_and(|p| p.text.ends_with("the **end**"))
        );
    }
}

#[test]
fn a_source_at_the_wires_limit_is_read_in_time() {
    let ticks: String = (1..700).map(|run| "`".repeat(run) + "a").collect();
    let repeated = [
        "http.",
        "http:///",
        "http://a'",
        "https://a.b)",
        "[](((",
        "[a](<b",
        "<a \"b",
        "<!-- ",
        "<b x='",
        "- - a ",
        "- ",
        "> > ",
        "* _",
        "a\n-\n",
        "|a",
        "&#x4",
        "\\\n",
        "<li>",
        "</b><b>",
        "<script></script>",
        "`${/* \"",
    ];
    let wide = format!("{}\n{}\n", "|a".repeat(32), "|-".repeat(32));
    let limit = yebisu_mod_wire::limits::STRING_BYTES;
    let sources = repeated.iter().flat_map(|sign| {
        let source = sign.repeat(limit / sign.len());
        [format!("```ts\n{source}"), source]
    });
    let table = wide + &"|**b**".repeat(32).add("\n").repeat(1_200);
    for source in sources.chain([ticks, table]) {
        let name: String = source.chars().take(20).collect();
        for read in [read, html] {
            let start = std::time::Instant::now();
            let document = read(&source);
            let took = start.elapsed();
            holds(&document, &source);
            assert!(document.pieces.len() <= UNITS, "{name:?}");
            // Unoptimised, on a shared machine.
            assert!(took.as_secs() < 20, "{name:?}: {took:?}");
        }
    }
}

#[test]
fn nothing_in_the_text_hides_or_turns_what_is_read() {
    let source = "a\u{202e}b [x\u{2066}y](https://e.com) &#x202e; \u{1b}[31m\0\rnext\r\n```\nif\u{202d}\u{7f}\n```";
    let expected = [
        "a\u{fffd}b x\u{fffd}y &#x202e; \u{fffd}[31m\u{fffd} next",
        "if\u{fffd}\u{fffd}",
    ];
    assert_eq!(texts(&read(source)), expected);
    assert_eq!(texts(&Document::plain("a\u{202e}b")), ["a\u{fffd}b"]);
    // Joined emoji and right-to-left words stay as they are.
    assert_eq!(
        texts(&read("👩\u{200d}💻 שלום\u{200f}")),
        ["👩\u{200d}💻 שלום\u{200f}"]
    );
}

#[test]
fn a_frame_counts_the_cells_of_a_table() {
    let table = read("a\n\n|a|b|\n|-|-|\n|c|d|\n\nb");
    assert_eq!(table.drawn_within(100), (100 - 2 - 5 - 2, 3));
    assert_eq!(table.drawn_within(6), (0, 1));
    assert_eq!(table.drawn_within(0), (0, 0));
}

fn links(source: &str) -> Vec<String> {
    let document = read(source);
    let linked = |piece: &Piece| -> Vec<String> {
        let parts = piece.ranges().filter(|(_, look)| look.link.is_some());
        parts
            .map(|(range, _)| piece.text[range].to_owned())
            .collect()
    };
    document.pieces.iter().flat_map(linked).collect()
}

/// Shown as text, `https://bank.example@evil.example/` is no link. Behind other
/// words it is one that opens nothing and says why (`mod_links.rs`).
#[test]
fn an_address_with_a_user_name_is_no_link() {
    for source in [
        "<https://me:secret@evil.example/>",
        "see https://bank.example@evil.example/ now",
    ] {
        assert_eq!(links(source), [""; 0], "{source}");
    }
    assert_eq!(links("[me](https://a.test/@me)"), ["me"]);
}

/// Words that are the address of one site never open another. The person sees
/// no other address before the browser is there.
#[test]
fn words_that_name_another_site_are_no_link() {
    for source in [
        "[https://bank.example/](https://evil.example/)",
        "[see HTTPS://Bank.example now](https://evil.example/)",
        "[https://**bank**.example/](https://evil.example/)",
        "[https://ba\u{200b}nk.example/](https://evil.example/)",
        "[ht\u{200b}tps://bank.example/](https://evil.example/)",
        "[https://evil.example https://bank.example](https://evil.example/)",
        "[https://bank.example@evil.example/](https://evil.example/)",
        "[https://bank.example.](https://bank.example.evil.example/)",
        "[http://bank.example/\u{3092}\u{958b}\u{304f}](https://evil.example/)",
    ] {
        assert_eq!(links(source), [""; 0], "{source}");
    }
    for source in [
        "[notes](https://a.test/b)",
        "[https://a.test/b](https://a.test/b?utm=1)",
        "[http://A.test](https://www.a.test/)",
        "[https://a.test\u{3092}\u{898b}\u{308b}](https://a.test/)",
        "[https://a.test/lo\u{2026}](https://a.test/long)",
        "<https://a.test/b>",
        "https://a.test/b",
    ] {
        assert_eq!(links(source).len(), 1, "{source}");
    }
}

/// The words of a link are read for addresses in time that grows with their
/// length alone, whatever a mod fills them with.
#[test]
fn long_words_full_of_addresses_are_read_at_once() {
    use crate::terminal_links::names_another_site;
    let started = std::time::Instant::now();
    let same = "https://a.test/".repeat(20_000);
    assert!(!names_another_site(&same, "https://a.test/"));
    let wide = format!("https://{}", "\u{65e5}".repeat(100_000));
    assert!(names_another_site(&wide, "https://a.test/"));
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(5), "{took:?}");
}
