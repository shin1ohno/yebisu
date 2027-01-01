//! A mod's Markdown on the iPad: drawn on the first frame, read as typed
//! where it is no markup, selected and copied by the person.
use super::draw_tests::{Host, SLOT_W, SLOT_X, SLOT_Y, frame, host_nodes, ok};
use super::fixtures::{Session, callback, dim, method, publication, style, with};
use super::markdown::{Body, Document};
use super::text_tests::{colour, scene};
use super::*;
use crate::shell::{style::tint, text_size};
use gpui::{
    Bounds, ClipboardItem, Hsla, LongPressEvent, Modifiers, MouseButton, Pixels, Point,
    TestAppContext, TouchPhase, VisualTestContext, point, px,
};
use yebisu_mod_wire::{Argument, Component, Node, Op, TextFormat};

fn markdown(source: &str, ops: Vec<Op>) -> Node {
    Node {
        text_format: Some(TextFormat::Markdown),
        ..with(Component::TextView, Some(source), &[], ops)
    }
}

fn on(name: &str) -> Op {
    method(name, vec![Argument::Bool(true)])
}

fn off(name: &str) -> Op {
    method(name, vec![Argument::Bool(false)])
}

/// A column that fills the region, with `children`.
fn column(children: Vec<Node>) -> Vec<Node> {
    let indices: Vec<usize> = (1..=children.len()).collect();
    let root = with(
        Component::VFlex,
        None,
        &indices,
        vec![ok(style("size_full"))],
    );
    std::iter::once(root).chain(children).collect()
}

fn document(scene: &Scene, index: usize) -> &Document {
    scene
        .document(index)
        .unwrap_or_else(|| panic!("node {index} is no text view"))
}

/// The bounds of piece `piece` of the text view at node 1.
fn piece(cx: &mut VisualTestContext, piece: usize) -> Bounds<Pixels> {
    let name: &'static str = Box::leak(format!("mod-text-1-{piece}").into_boxed_str());
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} not painted"))
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn clipboard(cx: &VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|item| item.text())
}

/// The highlights of the selection in the last frame, in GPUI pixels.
fn selected_quads(cx: &mut VisualTestContext) -> Vec<Bounds<f32>> {
    let fill = Hsla::from(tint::SELECTION).into();
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads().into_iter();
        quads
            .filter(|quad| quad.background == fill)
            .map(|quad| quad.bounds.map(|value| value.as_f32() / scale))
            .collect()
    })
}

#[gpui::test]
fn issue_1744_a_long_text_has_its_height_on_the_first_frame(cx: &mut TestAppContext) {
    let long = "0123456 89\n\n".repeat(400);
    let mut heights = Vec::new();
    for bytes in [4_090, 4_099] {
        let after = with(Component::Text, Some("after"), &[], vec![]);
        let nodes = column(vec![markdown(&long[..bytes], vec![]), after]);
        let adopted = scene(nodes);
        let window = cx.add_window(|_, _| {
            let mut state = ModViewState::default();
            state.install(Ok(adopted));
            // All of it is in sight; what is below the region is not drawn.
            Host {
                size: (SLOT_W, 100_000.),
                ..Host::of(state)
            }
        });
        // One frame, and nothing that waited for a second one.
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let (_, top, _, height) = frame(&mut cx, 1);
        assert!(height > 0., "{bytes}");
        assert!(frame(&mut cx, 2).1 >= top + height, "{bytes}");
        heights.push(height);
    }
    assert!(heights[1] >= heights[0], "{heights:?}");
}

#[gpui::test]
fn issue_1071_html_in_markdown_is_shown_as_typed(cx: &mut TestAppContext) {
    let source = "`a < b` <b>x</b> <img src=http://h/i.png> https://e.com";
    let adopted = scene(column(vec![markdown(source, vec![off("raw_html")])]));
    let piece = &document(&adopted, 1).pieces[0];
    assert_eq!(
        &*piece.text,
        "a < b <b>x</b> <img src=http://h/i.png> https://e.com"
    );
    assert!(piece.images.is_empty());
    let links: Vec<&str> = piece.links.iter().map(|link| &**link).collect();
    // The image's address is typed text too, and opens like any other.
    assert_eq!(links, ["http://h/i.png", "https://e.com"]);
    let (view, cx) = host_nodes(cx, column(vec![markdown(source, vec![off("raw_html")])]));
    assert_eq!(view.update(cx, |host, _| host.state.error.clone()), None);
    assert!(frame(cx, 1).3 > 0.);

    // Read as HTML, the tags are left out and nothing is loaded either.
    let read = scene(column(vec![markdown(source, vec![])]));
    let piece = &document(&read, 1).pieces[0];
    assert_eq!(&*piece.text, "a < b x i.png https://e.com");
    assert_eq!(piece.images[0].source, "http://h/i.png");
}

#[gpui::test]
fn issue_1071_a_press_with_command_asks_for_the_link_under_it(cx: &mut TestAppContext) {
    let nodes = column(vec![markdown("see [this](https://e.com/a)", vec![])]);
    let (view, cx) = host_nodes(cx, nodes);
    let text = piece(cx, 0);
    let command = Modifiers {
        platform: true,
        ..Modifiers::none()
    };
    for modifiers in [Modifiers::none(), command] {
        for at in [text.left() + px(2.), text.right() - px(4.)] {
            cx.simulate_click(point(at, text.center().y), modifiers);
            cx.run_until_parked();
        }
    }
    let opened = view.update(cx, |host, _| host.opened.clone());
    assert_eq!(opened, ["https://e.com/a"]);
}

/// `Count 3` on the clipboard's `old`, selected by a drag after a tap.
fn copied(cx: &mut TestAppContext, setting: bool, ops: Vec<Op>) -> [Option<String>; 3] {
    let (view, cx) = host_nodes(cx, column(vec![markdown("**Count** 3", ops)]));
    view.update(cx, |host, cx| {
        host.state.copy_on_select = setting;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("old".into())));
    let text = piece(cx, 0);
    cx.simulate_click(text.center(), Modifiers::none());
    cx.run_until_parked();
    let tapped = clipboard(cx);
    assert!(selected_quads(cx).is_empty());
    let row = text.center().y;
    drag(
        cx,
        point(text.left() + px(1.), row),
        point(text.right() + px(30.), row + px(200.)),
    );
    let dragged = clipboard(cx);
    cx.simulate_keystrokes("cmd-c");
    cx.run_until_parked();
    let keyed = clipboard(cx);
    [tapped, dragged, keyed]
}

#[gpui::test]
fn issue_1174_a_selection_is_copied_when_the_mod_and_the_person_want_it(cx: &mut TestAppContext) {
    let (old, count) = (Some("old".to_owned()), Some("Count 3".to_owned()));
    let both = || vec![on("selectable"), on("copy_on_select")];
    assert_eq!(copied(cx, true, both())[..2], [old.clone(), count.clone()]);
    let by_key = [old.clone(), old.clone(), count];
    assert_eq!(copied(cx, false, both()), by_key);
    assert_eq!(copied(cx, true, vec![on("selectable")]), by_key);
    // Text that is not selectable is never copied.
    assert_eq!(
        copied(cx, true, vec![on("copy_on_select")]),
        [old.clone(), old.clone(), old]
    );
}

#[gpui::test]
fn issue_1174_a_selection_runs_over_paragraphs_in_reading_order(cx: &mut TestAppContext) {
    let source = "# One\n\ntwo\n\n| a | b |\n|---|---|\n| c | d |\n\nlast";
    let plain = with(Component::Text, Some("plain"), &[], vec![on("selectable")]);
    let nodes = column(vec![markdown(source, vec![on("selectable")]), plain]);
    let (view, cx) = host_nodes(cx, nodes);
    let (from, to) = (piece(cx, 0), piece(cx, 6));
    drag(cx, from.origin + point(px(1.), px(4.)), to.bottom_right());
    cx.simulate_keystrokes("cmd-c");
    cx.run_until_parked();
    assert_eq!(clipboard(cx).as_deref(), Some("One\ntwo\na b\nc d\nlast"));
    // The same text in a newer scene stays selected; another text does not.
    let mut session = ok(Session::new());
    for (revision, source, kept) in [(2, source, true), (3, "other", false)] {
        let nodes = column(vec![markdown(source, vec![on("selectable")])]);
        let next = ok(session.adopt(ok(publication(revision, revision, nodes))));
        view.update(cx, |host, _| host.state.install(Ok(next)));
        let selected = view.update(cx, |host, _| host.state.selection.is_some());
        assert_eq!(selected, kept, "{source}");
    }
}

#[gpui::test]
fn issue_1174_a_finger_selects_from_a_long_press_on(cx: &mut TestAppContext) {
    let nodes = column(vec![markdown("one two three", vec![on("selectable")])]);
    let (_view, cx) = host_nodes(cx, nodes);
    let text = piece(cx, 0);
    // Characters are 7.8 points wide: inside "two", then inside "three".
    let at = |character: f32| text.origin + point(px(character * 7.8), px(8.));
    let mut press = |phase, position| {
        cx.simulate_event(LongPressEvent {
            phase,
            start_position: at(5.5),
            position,
        });
        cx.run_until_parked();
    };
    press(TouchPhase::Started, at(5.5));
    press(TouchPhase::Moved, at(10.1));
    press(TouchPhase::Ended, at(10.1));
    assert_eq!(selected_quads(cx).len(), 1);
    let expected = (4. * 7.8, 6. * 7.8);
    let quad = selected_quads(cx)[0];
    let start = quad.origin.x - f32::from(text.left());
    assert!((start - expected.0).abs() < 1., "{quad:?}");
    assert!((quad.size.width - expected.1).abs() < 1.5, "{quad:?}");
}

#[gpui::test]
fn issue_2033_a_drag_in_a_table_cell_selects_only_that_cell(cx: &mut TestAppContext) {
    let source = "| item | next step |\n|---|---|\n\
                  | some other words that wrap | check the result and then do the step after that |";
    let nodes = column(vec![markdown(source, vec![on("selectable")])]);
    let (_view, cx) = host_nodes(cx, nodes);
    let (first, second) = (piece(cx, 2), piece(cx, 3));
    let line = px(13. * 1.5);
    assert!(first.size.height > line * 2. && second.size.height > line * 2.);
    // "check " is six characters of 0.6 em.
    let from = second.origin + point(px(8. + 6. * 7.8 + 1.), px(12.));
    // Down and to the left, over the first column, then to the end.
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let over_first = first.origin + point(px(30.), px(30.));
    cx.simulate_mouse_move(over_first, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let past = selected_quads(cx);
    let to = second.bottom_right() - point(px(2.), px(8.));
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let all = selected_quads(cx);
    assert!(!past.is_empty() && all.len() > 1);
    for quad in past.iter().chain(&all) {
        assert!(quad.origin.x >= f32::from(first.right()), "{quad:?}");
    }
    cx.simulate_keystrokes("cmd-c");
    cx.run_until_parked();
    let copied = clipboard(cx);
    assert_eq!(
        copied.as_deref(),
        Some("the result and then do the step after that")
    );
}

#[gpui::test]
fn issue_1369_code_grows_and_shrinks_with_the_paragraph(cx: &mut TestAppContext) {
    let source = "let x = 1\n\n```rust\nlet x = 1\n```\n\n# let x = 1";
    let mut widths = Vec::new();
    for factor in [1.0, 0.9, 0.8] {
        text_size::set_factor(factor);
        // 20 points: large enough that the smallest interface size is not met.
        let size = Op::ParamStyle {
            name: "text_size".into(),
            args: vec![Argument::Number(20.)],
        };
        for ops in [vec![], vec![size]] {
            let (_view, cx) = host_nodes(cx, column(vec![markdown(source, ops)]));
            let width = |cx: &mut VisualTestContext, at| f32::from(piece(cx, at).size.width);
            widths.push([width(cx, 0), width(cx, 1), width(cx, 2)]);
        }
    }
    text_size::set_factor(1.0);
    let full = [widths[0], widths[1]];
    for (step, now) in widths.iter().enumerate() {
        let ratios: Vec<f32> = (0..3).map(|at| now[at] / full[step % 2][at]).collect();
        assert!(
            ratios.iter().all(|r| (r - ratios[0]).abs() < 0.02),
            "{step}: {ratios:?}"
        );
    }
    let ratio = |step: usize| widths[step][1] / full[step % 2][1];
    assert!(ratio(4) < 0.9, "{widths:?}");
    assert!((ratio(5) - 0.8).abs() < 0.02, "{widths:?}");
}

#[gpui::test]
fn issue_607_only_the_long_column_of_a_table_wraps(cx: &mut TestAppContext) {
    let long = "Zażółć gęślą jaźń, a potem jeszcze raz sprawdź całą umowę ".repeat(4);
    let source = format!(
        "| Kod | Manager | Opis |\n|---|---|---|\n| A1 | Łukasz Żak | {long} |\n| B | Ż | ok |"
    );
    let nodes = column(vec![markdown(&source, vec![])]);
    let (view, cx) = host_nodes(cx, nodes);
    view.update(cx, |host, cx| {
        host.size = (1_000., 600.);
        cx.notify();
    });
    cx.simulate_resize(gpui::size(px(1_200.), px(800.)));
    cx.run_until_parked();
    let line = 13. * 1.5;
    let (pad_x, pad_y) = (16., 12.);
    for (at, characters) in [(0, 3.), (1, 10.)] {
        let head = piece(cx, at).size;
        // The test font is 0.6 em wide for every character.
        assert!(
            f32::from(head.width) >= characters * 7.8 + pad_x,
            "{head:?}"
        );
        assert!(f32::from(head.height) < line * 1.5 + pad_y, "{head:?}");
    }
    let row = piece(cx, 3).size.height;
    let opis = piece(cx, 5);
    assert!(f32::from(row) > line * 2., "{row:?}");
    // The long column takes all the rest, and the table no more than that.
    let end = f32::from(opis.right()) - SLOT_X;
    assert!((990. ..=1_000.).contains(&end), "{end}");
    // In a region too narrow for the longest words none of them is broken.
    view.update(cx, |host, cx| {
        host.size = (150., 600.);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(f32::from(piece(cx, 0).size.width) >= 3. * 7.8 + pad_x);
    assert!(f32::from(piece(cx, 1).size.width) >= 7. * 7.8 + pad_x);
}

#[test]
fn issue_1231_a_highlight_marks_its_word_and_nothing_else() {
    let needle = |start: f64, end: f64, color: &str| {
        vec![
            Argument::Number(start),
            Argument::Number(end),
            Argument::Text(color.into()),
        ]
    };
    // Counted as the text is drawn, in UTF-16 units: the face is two.
    let source = "**fi😀nd** the needle";
    let ops = vec![method("highlights", needle(11., 17., "#ffcc0080"))];
    let adopted = scene(column(vec![markdown(source, ops)]));
    let looks = |scene: &Scene, at: usize| -> Vec<(String, bool, Option<u32>)> {
        let piece = &document(scene, 1).pieces[at];
        let parts = piece.ranges();
        parts
            .map(|(range, look)| (piece.text[range].to_owned(), look.bold, look.mark))
            .collect()
    };
    let yellow = Some(0xFFCC_0080);
    assert_eq!(
        looks(&adopted, 0),
        [
            ("fi😀nd".into(), true, None),
            (" the ".into(), false, None),
            ("needle".into(), false, yellow),
        ]
    );
    // Over the end of one block, into the next, with bold kept under it; and
    // ranges that name nothing hide nothing.
    let mut args = needle(2., 5., "#ffcc0080");
    args.extend(needle(9., 3., "#ffffff"));
    args.extend(needle(700., 900., "#ffffff"));
    args.push(Argument::Bool(true));
    let ops = vec![method("highlights", args)];
    let adopted = scene(column(vec![markdown("a**bc**\n\nde", ops)]));
    let part = |text: &str, bold, mark| (text.to_owned(), bold, mark);
    assert_eq!(
        looks(&adopted, 0),
        [
            part("a", false, None),
            part("b", true, None),
            part("c", true, yellow)
        ]
    );
    assert_eq!(
        looks(&adopted, 1),
        [part("d", false, yellow), part("e", false, None)]
    );
}

/// The code blocks: their text, language and whether they have a frame.
fn code(scene: &Scene, index: usize) -> Vec<(&str, &str, bool)> {
    let document = document(scene, index);
    let blocks = document.blocks.iter();
    blocks
        .filter_map(|block| match &block.body {
            Body::Code {
                piece,
                language,
                boxed,
            } => Some((&*document.pieces[*piece].text, &**language, *boxed)),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn issue_2051_a_mod_can_drop_the_frame_of_a_code_block(cx: &mut TestAppContext) {
    let source = "```rust\nlet a = 1;\n```";
    let nodes = |ops: Vec<Op>| {
        let label = with(Component::Text, Some("rust"), &[], vec![]);
        let copy = with(Component::Button, Some("Copy"), &[], vec![]);
        let header = with(Component::HFlex, None, &[2, 3], vec![]);
        let root = with(
            Component::VFlex,
            None,
            &[1, 4],
            vec![ok(style("size_full"))],
        );
        vec![root, header, label, copy, markdown(source, ops)]
    };
    let bounds = |cx: &mut VisualTestContext, name| {
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} not painted"))
    };
    for (ops, boxed) in [(vec![], true), (vec![off("code_block_box")], false)] {
        let adopted = scene(nodes(ops.clone()));
        assert_eq!(code(&adopted, 4), [("let a = 1;", "rust", boxed)]);
        let (_view, cx) = host_nodes(cx, nodes(ops));
        let (frame, text) = (bounds(cx, "mod-code-4-0"), bounds(cx, "mod-text-4-0"));
        assert_eq!(text.origin != frame.origin, boxed);
        // The language is never drawn, so it is not there twice.
        assert_eq!(document(&adopted, 4).pieces.len(), 1);
    }
}

#[test]
fn issue_148_an_image_the_wire_does_not_carry_is_its_words() {
    let source = "# Demo\n\n![logo](docs/logo.png)\n\n<img width=64 src='https://h/badge.svg?x'>";
    let adopted = scene(column(vec![markdown(source, vec![])]));
    let document = document(&adopted, 1);
    let texts: Vec<&str> = document.pieces.iter().map(|piece| &*piece.text).collect();
    assert_eq!(texts, ["Demo", "logo", "badge.svg"]);
    let image = &document.pieces[1].images[0];
    assert_eq!((&*image.source, &*image.alt), ("docs/logo.png", "logo"));
    let look = document.pieces[1].parts[0].look;
    assert_eq!((look.image, look.link), (Some(0), None));
}

#[test]
fn issue_1400_a_diagram_is_at_least_its_source() {
    let source = "```mermaid\ngraph TD; A-->B\n```";
    let adopted = scene(column(vec![markdown(source, vec![])]));
    assert_eq!(code(&adopted, 1), [("graph TD; A-->B", "mermaid", true)]);
}

#[gpui::test]
fn a_text_views_colour_and_box_are_the_nodes(cx: &mut TestAppContext) {
    let ops = vec![colour("text_color", 0x3D_2F00), on("scrollable")];
    let source = "word ".repeat(4_000);
    let nodes = vec![Node {
        ops: [vec![ok(style("size_full"))], ops].concat(),
        ..markdown(&source, vec![])
    }];
    let (_view, cx) = host_nodes(cx, nodes);
    assert_eq!(frame(cx, 0), (0., 0., SLOT_W, 600.));
    let text = |cx: &mut VisualTestContext| {
        cx.debug_bounds("mod-text-0-0")
            .unwrap_or_else(|| panic!("no text"))
    };
    assert!(text(cx).size.height > px(600.));
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(SLOT_X + 10.), px(SLOT_Y + 10.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-100.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(f32::from(text(cx).top()), SLOT_Y - 100.);
}

/// A table wider than its view goes on unseen over what is beside it, also
/// after a scroll. A press there is no press on a link of it.
#[gpui::test]
fn a_press_beside_a_text_is_not_on_its_cut_off_link(cx: &mut TestAppContext) {
    let wide = "m".repeat(40);
    let link = "[this link](https://e.com/a)";
    for (row, cell, order) in [
        (format!("|{wide}|x|\n|-|-|\n|a|{link}|"), 3, [1, 2]),
        (format!("|x|{wide}|\n|-|-|\n|{link}|a|"), 2, [2, 1]),
    ] {
        let mut view = markdown(&row, vec![]);
        view.ops.push(dim("w", 100.));
        let beside = vec![dim("w", 200.), dim("h", 200.), callback("on_click", 9)];
        let nodes = vec![
            with(Component::HFlex, None, &order, vec![]),
            view,
            with(Component::Button, Some("Save"), &[], beside),
        ];
        let (view, cx) = host_nodes(cx, nodes);
        if order == [2, 1] {
            let position = piece(cx, cell).center();
            cx.simulate_event(gpui::ScrollEvent {
                position,
                delta: gpui::ScrollDelta::Pixels(point(px(-80.), px(0.))),
                ..Default::default()
            });
            cx.run_until_parked();
        }
        let hidden = piece(cx, cell);
        let button = cx
            .debug_bounds("mod-node-2")
            .unwrap_or_else(|| panic!("no button"));
        let at = point(hidden.left() + px(12.), hidden.center().y);
        assert!(button.contains(&at), "{button:?} is not over {hidden:?}");
        let command = Modifiers {
            platform: true,
            ..Modifiers::none()
        };
        cx.simulate_click(at, command);
        cx.run_until_parked();
        view.update(cx, |host, _| assert!(host.opened.is_empty(), "{order:?}"));
    }
}

/// The system took the finger away, or the pointer's release was lost: as in
/// a terminal the range goes, and the clipboard keeps what it has.
#[gpui::test]
fn a_selection_cut_short_is_not_copied(cx: &mut TestAppContext) {
    let ops = vec![on("selectable"), on("copy_on_select")];
    let nodes = column(vec![markdown("one two three", ops)]);
    let (view, cx) = host_nodes(cx, nodes);
    view.update(cx, |host, cx| {
        host.state.copy_on_select = true;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("old".into())));
    let text = piece(cx, 0);
    let at = |character: f32| text.origin + point(px(character * 7.8), px(8.));
    for phase in [
        TouchPhase::Started,
        TouchPhase::Moved,
        TouchPhase::Cancelled,
    ] {
        let position = if phase == TouchPhase::Started {
            at(1.)
        } else {
            at(6.)
        };
        cx.simulate_event(LongPressEvent {
            phase,
            start_position: at(1.),
            position,
        });
        cx.run_until_parked();
    }
    assert_eq!(clipboard(cx).as_deref(), Some("old"), "cancelled touch");
    assert!(selected_quads(cx).is_empty(), "the range stayed");
    cx.simulate_mouse_down(at(1.), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(at(6.), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(selected_quads(cx).len(), 1, "fixture");
    cx.simulate_mouse_move(at(9.), None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(clipboard(cx).as_deref(), Some("old"), "lost release");
    assert!(selected_quads(cx).is_empty(), "the range stayed");
}

/// Command-C is the person's copy, also when the mod reads keys: it got a
/// plain c, and nothing was copied.
#[gpui::test]
fn issue_1122_command_c_copies_the_text_and_is_no_key_for_the_mod(cx: &mut TestAppContext) {
    let keys = callback(tables::ON_KEY_DOWN, 12);
    let text = markdown("Some text", vec![on("selectable"), keys]);
    let (view, cx) = host_nodes(cx, column(vec![text]));
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into())));
    let keys = |cx: &mut VisualTestContext| {
        let events = view.update(cx, |host, _| host.state.events.drain());
        let keys = events
            .into_iter()
            .filter(|event| event.kind == EventKind::Key);
        keys.map(|event| event.key).collect::<Vec<_>>()
    };
    let text = piece(cx, 0);
    cx.simulate_click(text.center(), Modifiers::none());
    cx.simulate_keystrokes("c");
    cx.run_until_parked();
    assert_eq!(keys(cx), [Some("c".into())], "the mod reads keys");
    drag(cx, text.origin + point(px(1.), px(4.)), text.bottom_right());
    assert_eq!(clipboard(cx).as_deref(), Some("sentinel"));
    cx.simulate_keystrokes("cmd-c");
    cx.run_until_parked();
    assert_eq!(clipboard(cx).as_deref(), Some("Some text"));
    assert_eq!(keys(cx), []);
}
