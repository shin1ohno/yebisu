//! Markdown and HTML nested without end (issue 2154): read on a small stack
//! and drawn, with what is past the depth limit flattened, never dropped.
use super::draw_tests::{SLOT_W, SLOT_X, host_scene, ok};
use super::fixtures::{style, with};
use super::text_tests::scene;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use std::time::{Duration, Instant};
use yebisu_mod_wire::{Component, Node, TextFormat};

const LEVELS: usize = 3_000;
/// The stack of a dispatch worker on iOS, where a publication is decoded.
const STACK: usize = 512 * 1024;
/// Unoptimised, on a shared machine.
const BOUND: Duration = Duration::from_secs(20);
/// The word at the bottom of each source.
const WORD: &str = "deepest";

fn read(source: &str, format: TextFormat) -> Scene {
    let view = Node {
        text_format: Some(format),
        ..with(Component::TextView, Some(source), &[], vec![])
    };
    let root = with(Component::VFlex, None, &[1], vec![ok(style("size_full"))]);
    let nodes = vec![root, view];
    let reader = std::thread::Builder::new()
        .stack_size(STACK)
        .spawn(move || scene(nodes))
        .unwrap_or_else(|e| panic!("{e}"));
    reader.join().unwrap_or_else(|_| panic!("not read"))
}

/// Reads and draws `source`; its deepest word has to stand in the region.
fn survives(cx: &mut TestAppContext, source: &str, format: TextFormat) {
    let name: String = source.chars().take(24).collect();
    let start = Instant::now();
    let scene = read(source, format);
    let document = scene.document(1).unwrap_or_else(|| panic!("no text view"));
    let deepest = document
        .pieces
        .iter()
        .position(|piece| piece.text.contains(WORD))
        .unwrap_or_else(|| panic!("{name:?}: the text was dropped"));
    let selector: &'static str = Box::leak(format!("mod-text-1-{deepest}").into_boxed_str());
    let (view, cx): (_, &mut VisualTestContext) = host_scene(cx, scene);
    let drawn = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{name:?} not drawn"));
    let left = f32::from(drawn.left()) - SLOT_X;
    assert!((0. ..SLOT_W - 20.).contains(&left), "{name:?}: {drawn:?}");
    assert!(drawn.size.height > gpui::px(0.), "{name:?}: {drawn:?}");
    assert_eq!(view.update(cx, |host, _| host.state.error.clone()), None);
    assert!(start.elapsed() < BOUND, "{name:?}: {:?}", start.elapsed());
}

fn around(open: &str, inside: &str, close: &str) -> String {
    format!("{}{inside}{}", open.repeat(LEVELS), close.repeat(LEVELS))
}

#[gpui::test]
fn issue_2154_lists_and_quotes_without_end_are_flattened(cx: &mut TestAppContext) {
    // The report's own text, then one line for each level.
    survives(
        cx,
        &format!("{}{WORD}", "- ".repeat(300)),
        TextFormat::Markdown,
    );
    let ladder: String = (0..400)
        .map(|level| format!("{}- a\n", "  ".repeat(level)))
        .collect();
    survives(cx, &format!("{ladder}\n- {WORD}"), TextFormat::Markdown);
    survives(
        cx,
        &format!("{ladder}{}- {WORD}", "  ".repeat(400)),
        TextFormat::Markdown,
    );
    for sign in ["- ", "1. ", "> ", ">", "> - ", "- > "] {
        survives(cx, &around(sign, WORD, ""), TextFormat::Markdown);
    }
}

#[gpui::test]
fn issue_2154_emphasis_links_and_tables_without_end_are_read(cx: &mut TestAppContext) {
    let link = format!("[{WORD}](https://e.com)");
    let table = format!("|{link}|b|\n");
    let quotes = "> ".repeat(LEVELS);
    let sources = [
        around("*", WORD, "*"),
        around("**a _b ", WORD, "_**"),
        around("~~a ", WORD, "~~"),
        around("[", WORD, "](https://e.com)"),
        around("![", WORD, "](a.png)"),
        around("- ", &around("**", &link, "**"), ""),
        around("> ", &format!("{table}{quotes}|-|-|\n{quotes}|c|d|"), ""),
        around("- ", &format!("```\n{WORD}"), ""),
    ];
    for source in sources {
        survives(cx, &source, TextFormat::Markdown);
    }
}

#[gpui::test]
fn issue_2154_html_without_end_is_flattened(cx: &mut TestAppContext) {
    for (open, close) in [
        ("<ul><li>", "</li></ul>"),
        ("<ol>", ""),
        ("<blockquote>", "</blockquote>"),
        ("<blockquote><ul><li>", "</li></ul></blockquote>"),
        ("<div>", "</div>"),
        ("<b><i>", "</i></b>"),
        ("<a href='https://e.com'>", "</a>"),
        ("<table><tr><td>", "</td></tr></table>"),
        ("<pre>", "</pre>"),
    ] {
        let source = around(open, WORD, close);
        for format in [TextFormat::Html, TextFormat::Markdown] {
            survives(cx, &source, format);
        }
    }
}
