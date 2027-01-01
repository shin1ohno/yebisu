use super::{Block, Document, Inline, Kind, inline::Style, parse};
use std::time::{Duration, Instant};

fn kinds(source: &str) -> Vec<Kind> {
    let Document { blocks, .. } = parse(source);
    blocks.into_iter().map(|block| block.kind).collect()
}

fn only(source: &str) -> Inline {
    match kinds(source).as_slice() {
        [Kind::Paragraph(text)] => text.clone(),
        other => panic!("{source:?}: {other:?}"),
    }
}

fn texts(cells: &[Inline]) -> Vec<&str> {
    cells.iter().map(|cell| cell.text.as_str()).collect()
}

#[test]
fn an_agents_plan_reads_as_its_parts() {
    let source = "# Plan\n\nFirst *line*\nand second.\n\n- one\n  - [x] two\n1. three\n   goes on\n\n\
        > quoted\n\n| a | b \\| c |\n|---|:-:|\n| 1 | `x` |\n| 2 |\n\n```mermaid\ngraph TD;\n\n  A-->B\n```\n---\nEnd\n===";
    let blocks = kinds(source);
    let [
        Kind::Heading { level: 1, text },
        Kind::Paragraph(first),
        Kind::Item {
            depth: 0,
            marker: dot,
            ..
        },
        Kind::Item {
            depth: 1,
            marker: done,
            text: two,
        },
        Kind::Item {
            marker: number,
            text: three,
            ..
        },
        Kind::Paragraph(quoted),
        Kind::Table { head, rows },
        Kind::Code {
            language, lines, ..
        },
        Kind::Rule,
        Kind::Heading {
            level: 1,
            text: end,
        },
    ] = blocks.as_slice()
    else {
        panic!("{blocks:#?}")
    };
    assert_eq!(text.text, "Plan");
    assert_eq!(first.text, "First line and second.");
    assert_eq!(
        (dot.as_str(), done.as_str(), number.as_str()),
        ("•", "☑", "1.")
    );
    assert_eq!(
        (two.text.as_str(), three.text.as_str()),
        ("two", "three goes on")
    );
    assert_eq!(quoted.text, "quoted");
    assert_eq!(texts(head), ["a", "b | c"]);
    assert_eq!(
        rows.iter().map(|row| texts(row)).collect::<Vec<_>>(),
        [["1", "x"], ["2", ""]]
    );
    assert_eq!(
        (language.as_str(), lines.as_slice()),
        (
            "mermaid",
            ["graph TD;", "", "  A-->B"].map(String::from).as_slice()
        )
    );
    assert_eq!(end.text, "End");
}

#[test]
fn emphasis_and_code_keep_words_whole() {
    let text = only("a **bold** _it_ `co*de*` ~~no~~ snake_case_name 2 * 3 * 4 **open \\*x\\*");
    assert_eq!(
        text.text,
        "a bold it co*de* no snake_case_name 2 * 3 * 4 **open *x*"
    );
    let looks: Vec<_> = text
        .spans
        .iter()
        .map(|span| (&text.text[span.range.clone()], span.style))
        .collect();
    let plain = Style::default();
    assert_eq!(
        looks,
        [
            (
                "bold",
                Style {
                    bold: true,
                    ..plain
                }
            ),
            (
                "it",
                Style {
                    italic: true,
                    ..plain
                }
            ),
            (
                "co*de*",
                Style {
                    code: true,
                    ..plain
                }
            ),
            (
                "no",
                Style {
                    strike: true,
                    ..plain
                }
            ),
        ]
    );
}

#[test]
fn only_web_addresses_are_links_and_pictures_are_text() {
    let text = only(
        "[site](https://a.test/x \"t\") [run](javascript:alert(1)) [doc](docs/b.md) \
         ![shot](https://evil.test/p.png) see https://b.test/y. [](https://c.test/)",
    );
    assert_eq!(
        text.text,
        "site run (javascript:alert(1)) doc (docs/b.md) [image: shot] see https://b.test/y. https://c.test/"
    );
    assert_eq!(
        text.links,
        ["https://a.test/x", "https://b.test/y", "https://c.test/"]
    );
    let linked: Vec<_> = text
        .spans
        .iter()
        .filter_map(|span| Some((&text.text[span.range.clone()], span.link?)))
        .collect();
    assert_eq!(
        linked,
        [("site", 0), ("https://b.test/y", 1), ("https://c.test/", 2)]
    );
}

#[test]
fn a_fence_in_a_quote_ends_with_it_and_an_open_one_with_the_file() {
    let Document { blocks, .. } = parse("> ```\n> a\nb\n~~~sh\nc");
    let code = |line: &str, language: &str| Kind::Code {
        language: language.into(),
        lines: vec![line.into()],
        colours: vec![Vec::new()],
    };
    assert_eq!(
        blocks[0],
        Block {
            quote: 1,
            kind: code("a", "")
        }
    );
    assert!(
        matches!(&blocks[1], Block { quote: 0, kind: Kind::Paragraph(text) } if text.text == "b")
    );
    assert_eq!(blocks[2].kind, code("c", "sh"));
}

#[test]
fn front_matter_is_shown_as_fields() {
    let blocks = kinds("---\ntitle: x\n---\n# T");
    assert!(
        matches!(&blocks[0], Kind::Code { language, lines, .. } if language == "yaml" && lines == &["title: x"])
    );
    assert!(matches!(&blocks[1], Kind::Heading { .. }));
}

/// Hostile text of every shape: deep nesting and unclosed marks end soon,
/// use no recursion, and every span stays on its text.
#[test]
fn hostile_markdown_neither_hangs_nor_overflows() {
    let many = 300_000;
    let mut hostile: Vec<String> = [
        ">", "> ", "- ", "[", "](", "[a](", "![", "*", "**a", "_a ", "`", "~~", "|", "| ", "#",
        "\\", "&", "<", "http://", "1. ", "  - a\n", "> > a\n", "```\n", "*a_b`c~~", "|a\n|-\n",
        "- [ ] ", "[a](b)", "é*", "\u{202e}",
    ]
    .iter()
    .map(|part| part.repeat(many / part.len()))
    .collect();
    // Runs of growing length never pair.
    hostile.push((1..700).map(|n| format!("{} ", "`".repeat(n))).collect());
    hostile.push("[".repeat(many) + &"](x)".repeat(many / 4));
    hostile.push(
        (0..5000)
            .map(|n| format!("{}- a\n", " ".repeat(n % 400)))
            .collect(),
    );
    let run = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            for source in hostile {
                let start = Instant::now();
                let document = parse(&source);
                let shape = &source[..source.len().min(12)];
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "{shape:?} took too long"
                );
                assert!(document.blocks.len() <= 4001, "{shape:?}");
                for block in document.blocks {
                    let (Kind::Paragraph(text) | Kind::Item { text, .. }) = block.kind else {
                        continue;
                    };
                    let mut end = 0;
                    for span in text.spans {
                        assert!(
                            span.range.start >= end && text.text.get(span.range.clone()).is_some()
                        );
                        end = span.range.end;
                    }
                }
            }
        })
        .unwrap_or_else(|e| panic!("{e}"));
    run.join().unwrap_or_else(|_| panic!("a hostile document"));
}

#[test]
fn a_long_document_says_that_it_was_cut() {
    let document = parse(&"a\n\n".repeat(5000));
    assert_eq!((document.blocks.len(), document.cut), (4000, true));
}

#[test]
fn a_huge_table_or_code_block_is_short_enough_to_draw() {
    let table = format!("|a|\n|-|\n{}", "|1|\n".repeat(1000));
    for source in [table, format!("```\n{}```", "x\n".repeat(1000))] {
        let blocks = kinds(&source);
        assert!(
            matches!(&blocks[0], Kind::Table { rows, .. } if rows.len() == 300)
                || matches!(&blocks[0], Kind::Code { lines, .. } if lines.len() == 300)
        );
        assert!(
            matches!(&blocks[1], Kind::Paragraph(text) if text.text == "… 700 more lines in Source")
        );
    }
}

#[test]
fn issue_1049_a_fenced_block_is_coloured_as_its_language() {
    let blocks = kinds("```rust\nfn a() {}\n```");
    let Kind::Code { colours, .. } = &blocks[0] else {
        panic!("{blocks:?}")
    };
    assert_eq!(
        colours,
        &[vec![(0..2, crate::host_files::lexer::Colour::Keyword)]]
    );
}

/// What a block lays out is bounded, as the list draws a block whole; so is
/// what is read of one that goes on for the whole file.
#[test]
fn a_block_is_short_enough_to_draw_whatever_its_shape() {
    let letters = |blocks: &[Block]| {
        let block = |block: &Block| match &block.kind {
            Kind::Table { rows, .. } => {
                let cells: usize = rows.iter().map(Vec::len).sum();
                let text = rows.iter().flatten().map(|cell| cell.text.len());
                (cells, text.sum::<usize>())
            }
            Kind::Code { lines, colours, .. } => {
                assert_eq!(lines.len(), colours.len());
                (0, lines.iter().map(String::len).sum())
            }
            _ => (0, 0),
        };
        let sizes: Vec<_> = blocks.iter().map(block).collect();
        (
            sizes.iter().map(|size| size.0).max().unwrap_or(0),
            sizes.iter().map(|size| size.1).max().unwrap_or(0),
        )
    };
    let head = |columns: usize| format!("{}|\n{}|\n", "|a".repeat(columns), "|-".repeat(columns));
    for (what, source) in [
        (
            "cells",
            head(24) + &("|[b](https://c.d)".repeat(24) + "|\n").repeat(400),
        ),
        ("empty rows", head(24) + &"|\n".repeat(500_000)),
        (
            "long cells",
            head(2) + &(format!("|{}|x|\n", "y ".repeat(3000))).repeat(100),
        ),
        (
            "long lines",
            "```\n".to_owned() + &("z".repeat(1980) + "\n").repeat(300),
        ),
        ("empty lines", "```\n".to_owned() + &"\n".repeat(900_000)),
        (
            "indented",
            "\n".to_owned() + &(format!("    {}\n", "z".repeat(1980))).repeat(300),
        ),
    ] {
        let started = Instant::now();
        let document = parse(&source);
        assert!(started.elapsed() < Duration::from_secs(3), "{what}: slow");
        let (cells, text) = letters(&document.blocks);
        assert!(cells <= 600, "{what}: {cells} cells");
        assert!(text <= 34_000, "{what}: {text} letters");
        let Some(Kind::Paragraph(last)) = document.blocks.last().map(|block| &block.kind) else {
            panic!("{what}: nothing says it is cut")
        };
        assert!(
            last.text.contains("more lines in Source"),
            "{what}: {}",
            last.text
        );
    }
}

/// A code span wins over a link that ends in it, and a link never takes the
/// text after it.
#[test]
fn a_link_ends_where_it_is_drawn_to_end() {
    let evil = "https://evil.test/";
    for source in [
        "[`a](https://evil.test/) b` see https://good.test/ and [docs](https://good.test/x)",
        "[![a](x]y)](https://evil.test/) see https://good.test/ and [docs](https://good.test/x)",
        "[![a](x](https://evil.test/)y)] see https://good.test/ and [docs](https://good.test/x)",
    ] {
        let inline = only(source);
        for span in &inline.spans {
            let Some(link) = span.link else { continue };
            let text = &inline.text[span.range.clone()];
            let good = inline.links[link] != evil;
            assert!(good || !text.contains("good.test"), "{source}: {text:?}");
        }
        assert!(
            inline
                .links
                .iter()
                .any(|link| link == "https://good.test/x"),
            "{source}"
        );
    }
}

#[test]
fn openings_that_lead_nowhere_do_not_keep_the_reader() {
    for opening in ["![](", "[](", "[a]("] {
        let paragraph = opening.repeat(15_000 / opening.len()) + "\n\n";
        let source = paragraph.repeat(70);
        let started = Instant::now();
        parse(&source);
        assert!(started.elapsed() < Duration::from_secs(2), "{opening}");
    }
}
