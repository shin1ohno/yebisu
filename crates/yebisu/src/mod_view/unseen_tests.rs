//! Characters nobody sees in what a mod publishes: a sign stands for each,
//! wherever the text comes in, and what points into the text still fits it.
use super::draw_tests::{Host, host_nodes, ok};
use super::fixtures::{Session, method, overlay_window, publication, style, with, with_field};
use super::markdown::{Budget, Document, Options};
use super::text_tests::scene;
use super::*;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use yebisu_mod_wire::{Argument, Component, EntityConfig, Node, Op, TextFormat};

/// No width, a hidden tag, a blank letter, a soft hyphen, and a joiner that
/// joins nothing.
const UNSEEN: &str = "a\u{200b}b\u{e0041}c\u{3164}d\u{ad}e\u{200d}f";
/// One sign for each UTF-16 unit: a tag has two.
const SHOWN: &str = "a\u{fffd}b\u{fffd}\u{fffd}c\u{fffd}d\u{fffd}e\u{fffd}f";
/// Emoji and a script that need their joiners.
const JOINED: &str = "👩\u{200d}💻 ❤\u{fe0f} क्\u{200d}ष";

fn text_of(document: &Document) -> String {
    document.words(usize::MAX)
}

fn read(source: &str, format: TextFormat) -> Document {
    Document::read(source, format, Options::default(), &mut Budget::default())
}

fn formatted(source: &str, format: TextFormat, ops: Vec<Op>) -> Vec<Node> {
    vec![
        with(Component::VFlex, None, &[1], vec![ok(style("size_full"))]),
        Node {
            text_format: Some(format),
            ..with(Component::TextView, Some(source), &[], ops)
        },
    ]
}

fn selectable() -> Op {
    method("selectable", vec![Argument::Bool(true)])
}

#[test]
fn a_sign_stands_for_them_in_every_kind_of_text() {
    let markdown = |source: &str| text_of(&read(source, TextFormat::Markdown));
    let html = |source: &str| text_of(&read(source, TextFormat::Html));
    for (from, to) in [(UNSEEN, SHOWN), (JOINED, JOINED)] {
        assert_eq!(text_of(&Document::plain(from)), to);
        for (before, after) in [("", ""), ("# ", ""), ("- ", ""), ("> ", ""), ("**", "**")] {
            assert_eq!(markdown(&format!("{before}{from}{after}")), to, "{before}");
        }
        assert_eq!(markdown(&format!("`{from}`")), to);
        assert_eq!(markdown(&format!("```rust\n{from}\n```")), to);
        assert_eq!(
            markdown(&format!("|{from}|x|\n|-|-|\n|y|{from}|")),
            format!("{to}\nx\ny\n{to}")
        );
        assert_eq!(
            html(&format!("<p>{from}</p><pre>{from}</pre>")),
            format!("{to}\n{to}")
        );
        assert_eq!(html(&format!("<img alt=\"{from}\">")), to);
    }
}

/// Named by its number it stays as it was typed; an emoji's joiner is read.
#[test]
fn an_entity_brings_none_in() {
    for format in [TextFormat::Markdown, TextFormat::Html] {
        let read = |source: &str| text_of(&read(source, format));
        assert_eq!(read("a&#x200b;b&#917569;"), "a&#x200b;b&#917569;");
        assert_eq!(read("a&#x200d;b"), "a&#x200d;b");
        assert_eq!(read("a<b>&#x200d;</b>b"), "a&#x200d;b");
        assert_eq!(read("👩&#x200d;💻"), "👩\u{200d}💻");
        assert_eq!(read("👩&#x200d;&#x200d;💻"), "👩\u{200d}&#x200d;💻");
        // It would go to the clipboard, and with a paste to a shell.
        assert_eq!(read("<pre>ls&#13;rm&#xd;</pre>"), "ls&#13;rm&#xd;");
    }
}

#[test]
fn labels_titles_names_and_placeholders_have_none() {
    let nodes = |text: &str| {
        vec![
            with(Component::VFlex, None, &[1, 2, 3], vec![]),
            with(Component::Button, Some(text), &[], vec![]),
            with(
                Component::Button,
                Some("x"),
                &[],
                vec![method(
                    "accessibility_label",
                    vec![Argument::Text(text.into())],
                )],
            ),
            with(Component::Input, None, &[], vec![]),
        ]
    };
    let field = |placeholder: &str| EntityConfig::Input {
        placeholder: placeholder.into(),
        masked: false,
        loading: false,
        readonly: false,
        number: None,
    };
    let adopt = |text: &str, typed: &str| {
        let publish = ok(publication(1, 1, nodes(text)));
        let publish = ok(with_field(publish, 3, field(text), typed));
        let root = vec![with(Component::Div, None, &[], vec![])];
        let publish = ok(overlay_window(publish, ("w", text, true), root));
        ok(ok(Session::named(text)).adopt(publish))
    };
    // The app's own bars and lists drop them, as before.
    let dropped = UNSEEN.replace(|c: char| !c.is_ascii(), "");
    for (from, to, plain) in [(UNSEEN, SHOWN, &*dropped), (JOINED, JOINED, JOINED)] {
        let scene = adopt(from, "");
        assert_eq!(scene.nodes[1].text.as_deref(), Some(to));
        let spoken = |index: usize| scene.nodes[index].spoken().map(|(_, words)| words);
        assert_eq!(spoken(1).as_deref(), Some(to));
        assert_eq!(spoken(2).as_deref(), Some(to));
        let placeholder = scene.nodes[3].field.as_ref().map(|field| &*field.text);
        assert_eq!(placeholder, Some(to));
        assert_eq!(scene.windows[0].title, plain);
        assert_eq!(plain_name(scene.source.name().unwrap_or_default()), plain);
        // What was typed is the person's, to the byte.
        let typed = adopt("x", from);
        let value = typed.nodes[3].field.as_ref().map(|field| &*field.text);
        assert_eq!(value, Some(from));
    }
}

/// Coloured parts that became one line keep their lengths.
#[test]
fn the_parts_of_a_line_still_add_up() {
    let part = |text: &str| with(Component::Text, Some(text), &[], vec![]);
    let row = with(Component::HFlex, None, &[1, 2], vec![]);
    // The second one would join the first one's last letter to its own.
    let line = scene(vec![row, part(UNSEEN), part("\u{200d}z")]);
    let node = &line.nodes[0];
    let text = node.text.clone().unwrap_or_default();
    assert_eq!(text, format!("{SHOWN}\u{fffd}z"));
    let runs: usize = node.runs.iter().map(|run| run.len).sum();
    assert_eq!((node.runs.len(), runs), (2, text.len()));
}

#[test]
fn a_highlight_after_them_stays_on_its_word() {
    // In UTF-16 units of the mod's own text, where a tag has two.
    let source = format!("{UNSEEN} here");
    let start = source.encode_utf16().count() - 4;
    let args = vec![
        Argument::Number(start as f64),
        Argument::Number((start + 4) as f64),
        Argument::Text("#ffcc0080".into()),
    ];
    let ops = vec![method("highlights", args)];
    let scene = scene(formatted(&source, TextFormat::Markdown, ops));
    let piece = &scene
        .document(1)
        .unwrap_or_else(|| panic!("no text"))
        .pieces[0];
    let marked: Vec<&str> = piece
        .ranges()
        .filter(|(_, look)| look.mark.is_some())
        .filter_map(|(range, _)| piece.text.get(range))
        .collect();
    assert_eq!(marked, ["here"]);
}

/// An address with one is not the address the mod wrote, so it opens nothing.
#[test]
fn an_address_with_one_is_no_link() {
    let markdown = "[a](https://e.com/\u{200b}x) <https://e.com/\u{e0041}> https://e.com/\u{ad}y [b](https://e.com)";
    let html = "<a href='https://e.com/\u{200b}x'>a</a> <a href='https://e.com'>b</a>";
    for (source, format) in [(markdown, TextFormat::Markdown), (html, TextFormat::Html)] {
        let document = read(source, format);
        let links: Vec<&str> = document.pieces[0].links.iter().map(|url| &**url).collect();
        assert_eq!(links, ["https://e.com"]);
    }
}

fn copied(view: &Entity<Host>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|window, cx| {
        let focus = view.read(cx).state.focus.clone();
        focus
            .unwrap_or_else(|| panic!("no focus"))
            .focus(window, cx);
    });
    cx.simulate_keystrokes("cmd-c");
    cx.run_until_parked();
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// A link and a word after them are where they are drawn, and what is copied
/// is what is seen.
#[gpui::test]
fn the_link_and_the_selection_after_them_are_where_they_are_drawn(cx: &mut TestAppContext) {
    let source = format!("{UNSEEN} [there](https://e.com/a) end");
    let nodes = formatted(&source, TextFormat::Markdown, vec![selectable()]);
    let (view, cx) = host_nodes(cx, nodes);
    let text = cx
        .debug_bounds("mod-text-1-0")
        .unwrap_or_else(|| panic!("no text"));
    let command = Modifiers {
        platform: true,
        ..Modifiers::none()
    };
    let row = text.top() + px(8.);
    let mut on = Vec::new();
    let mut x = text.left() + px(1.);
    while x < text.right() {
        view.update(cx, |host, _| host.opened.clear());
        cx.simulate_click(point(x, row), command);
        cx.run_until_parked();
        if view.update(cx, |host, _| !host.opened.is_empty()) {
            on.push(x);
        }
        x += px(2.);
    }
    let (first, last) = (on[0], on[on.len() - 1]);
    // A double click selects the word it is on.
    for (x, word) in [
        (first, "there"),
        (last, "there"),
        (text.right() - px(4.), "end"),
    ] {
        cx.simulate_event(gpui::MouseDownEvent {
            position: point(x, row),
            click_count: 2,
            ..Default::default()
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: point(x, row),
            click_count: 2,
            ..Default::default()
        });
        cx.run_until_parked();
        assert_eq!(copied(&view, cx).as_deref(), Some(word));
    }
    // All of it.
    cx.simulate_mouse_down(
        point(text.left() + px(1.), row),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    cx.run_until_parked();
    let end = point(text.right() + px(20.), row);
    cx.simulate_mouse_move(end, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(copied(&view, cx), Some(format!("{SHOWN} there end")));
}
