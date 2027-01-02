//! A mod draws what it wants, so only yebisu's own preview or card says that
//! an address was seen, and seen whole.
use super::*;
use yebisu_mod_wire::Node;

const EVIL: &str = "https://good.example.evil.example/";

/// The mod in the dock draws `nodes`.
fn draws(view: &Entity<Smoke>, cx: &mut VisualTestContext, rev: u64, nodes: Vec<Node>) {
    let scene = Session::new()
        .unwrap()
        .adopt(publication(rev, rev * 10, nodes).unwrap());
    view.update(cx, |this, cx| {
        this.install_mod_scene(scene);
        assert_eq!(this.shell.mod_view.error, None);
        cx.notify();
    });
    cx.run_until_parked();
}

fn number(name: &str, value: f64) -> Op {
    Op::ParamStyle {
        name: name.into(),
        args: vec![Argument::Number(value)],
    }
}

fn text(source: &str, ops: Vec<Op>) -> Node {
    Node {
        text_format: Some(TextFormat::Markdown),
        ..with(Component::TextView, Some(source), &[], ops)
    }
}

fn previewed(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.update(cx, |this, _| {
        this.terminal.link_hover.previewed().map(str::to_owned)
    })
}

/// The words are the address, but the mod hides them or their end.
#[gpui::test]
fn an_address_the_mod_hides_is_shown_before_it_opens(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, false);
    let root = |children: &[usize]| {
        let ops = vec![style("size_full").unwrap()];
        with(Component::VFlex, None, children, ops)
    };
    // Only `https://good.example` fits the box around it.
    let cut = vec![
        root(&[2]),
        text(EVIL, vec![number("w", 600.)]),
        with(
            Component::Div,
            None,
            &[1],
            vec![number("w", 140.), style("overflow_hidden").unwrap()],
        ),
    ];
    // Nothing of it is seen, over other words.
    let clear = vec![
        root(&[2, 1]),
        text(
            EVIL,
            vec![
                style("absolute").unwrap(),
                number("left", 0.),
                number("top", 0.),
                number("opacity", 0.),
            ],
        ),
        with(Component::Text, Some("https://good.example"), &[], vec![]),
    ];
    // Its end has the colour of the words behind it.
    let mark = vec![
        Argument::Number(20.),
        Argument::Number(34.),
        Argument::Text("#000000ff".into()),
    ];
    let marked = vec![root(&[1]), text(EVIL, vec![method("highlights", mark)])];
    // It lies over another link, which the preview names.
    let mut over = clear.clone();
    over[2] = text("https://good.example", vec![]);
    for (rev, nodes) in (2_u64..).zip([cut, clear, marked]) {
        draws(&view, cx, rev, nodes);
        let link = on_link(cx);
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
        cx.simulate_click(link, command());
        cx.run_until_parked();
        assert_eq!(opened(cx), None, "{rev}: nobody saw this address");
        let shown = card(&view, cx).unwrap_or_else(|| panic!("{rev}: no card"));
        assert_eq!(shown.shown_target(), Some(EVIL), "{rev}");
        view.update(cx, |this, cx| {
            this.revoke_url_card(None);
            cx.notify();
        });
        // A pointer that rests on it shows the address first.
        cx.simulate_modifiers_change(command());
        cx.simulate_mouse_move(link, None, command());
        cx.run_until_parked();
        assert_eq!(previewed(&view, cx).as_deref(), Some(EVIL), "{rev}");
        cx.simulate_click(link, command());
        cx.run_until_parked();
        assert_eq!(opened(cx).as_deref(), Some(EVIL), "{rev}");
        cx.update(|_, cx| cx.open_url(NONE));
        cx.simulate_modifiers_change(Modifiers::none());
    }
    draws(&view, cx, 9, over);
    let link = on_link(cx);
    cx.simulate_modifiers_change(command());
    cx.simulate_mouse_move(link, None, command());
    cx.run_until_parked();
    let seen = previewed(&view, cx);
    cx.simulate_click(link, command());
    cx.run_until_parked();
    let opened = opened(cx);
    assert!(opened.is_none() || opened == seen, "{opened:?}, {seen:?}");
}

/// The preview holds three lines: what is cut there was not seen.
#[gpui::test]
fn an_address_too_long_for_the_preview_gets_the_card(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::CompactWindow, false);
    let long = format!("https://good.example/{}", "a/".repeat(300));
    let short = "https://good.example/short".to_owned();
    for (rev, url, whole) in [(2, short, true), (3, long, false)] {
        cx.update(|_, cx| cx.open_url(NONE));
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
        let source = format!("[some words]({url}) and more");
        publish(&view, cx, At::CompactWindow, rev, (&source, false));
        let link = on_link(cx);
        cx.simulate_modifiers_change(command());
        cx.simulate_mouse_move(link, None, command());
        cx.run_until_parked();
        assert!(cx.debug_bounds("link-preview").is_some(), "{rev}");
        assert_eq!(previewed(&view, cx).is_some(), whole, "{rev}");
        cx.simulate_click(link, command());
        cx.run_until_parked();
        assert_eq!(opened(cx).is_some(), whole, "{rev}");
        let card = card(&view, cx).map(|card| card.shown_target().map(str::to_owned));
        assert_eq!(card, (!whole).then_some(Some(url)), "{rev}");
    }
}

/// Words that look like an address, for another target.
#[gpui::test]
fn words_like_another_address_never_open_it_unseen(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, false);
    for (rev, (words, url)) in (2_u64..).zip([
        ("https://good.example", "https://good.example/?next=evil"),
        ("https://good.example", "https://good.example:8443"),
        ("https://good.example", "https://GOOD.example"),
        ("https://good.example", "http://good.example"),
        ("https://good.example", "https://g\u{43e}od.example"),
        ("https://good.example", "https://xn--god-jye.example"),
        (
            "https://good.example",
            "https://good.example%2eevil.example",
        ),
        ("https://good.example", "https://good.example."),
        ("https://good.example/a b", "https://good.example/a%20b"),
        ("x", "HTTPS://EVIL.EXAMPLE/"),
    ]) {
        publish(
            &view,
            cx,
            At::Dock,
            rev,
            (&format!("[{words}]({url}) and words"), false),
        );
        let link = on_link(cx);
        cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_click(link, command());
        cx.run_until_parked();
        assert_eq!(opened(cx), None, "{url}");
        let shown = card(&view, cx).unwrap_or_else(|| panic!("{url}: no card"));
        assert_eq!(shown.shown_target(), Some(url));
        assert_eq!(shown.label.as_deref(), Some(words));
        view.update(cx, |this, cx| {
            this.revoke_url_card(None);
            cx.notify();
        });
        cx.run_until_parked();
    }
}

/// Two windows of one mod: what was seen in one is not taken for the other's,
/// and the card goes with its own window alone.
#[gpui::test]
fn two_windows_of_a_mod_have_their_own_links(cx: &mut TestAppContext) {
    let (view, cx) = shown(cx, At::Dock, false);
    let window = |left: f64, source: &str| {
        let root = vec![
            number("w", 300.),
            number("h", 200.),
            number("left", left),
            number("top", 300.),
        ];
        nodes(source, false, root)
    };
    let one = |rev: u64, windows: &[(&str, f64, &str)]| {
        let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
        let mut publish = publication(rev, rev * 10, docked).unwrap();
        for (id, left, source) in windows {
            publish = overlay_window(publish, (id, id, true), window(*left, source)).unwrap();
        }
        publish
    };
    let (a, b) = (
        ("a", 60., "[here](https://a.example/) words"),
        ("b", 460., "[here](https://b.example/) words"),
    );
    let install = |cx: &mut VisualTestContext, publish| {
        let scene = Session::new().unwrap().adopt(publish);
        view.update(cx, |this, cx| {
            this.install_mod_scene(scene);
            assert_eq!(this.shell.mod_view.error, None);
            cx.notify();
        });
        cx.run_until_parked();
    };
    install(cx, one(2, &[a, b]));
    let link = |cx: &mut VisualTestContext, title: &'static str| {
        let bar = drawn(cx, title);
        point(bar.left() + px(6.), bar.bottom() + px(8.))
    };
    let (in_a, in_b) = (
        link(cx, "mod-window-a-title"),
        link(cx, "mod-window-b-title"),
    );
    cx.simulate_modifiers_change(command());
    for (at, url) in [(in_a, "https://a.example/"), (in_b, "https://b.example/")] {
        cx.simulate_mouse_move(at, None, command());
        cx.run_until_parked();
        assert_eq!(previewed(&view, cx).as_deref(), Some(url));
    }
    // A press in the other one, which the pointer never rested on.
    finger(cx, in_a);
    assert_eq!(opened(cx), None);
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.ready_target(), Some("https://a.example/"));
    view.update(cx, |this, cx| {
        this.shell.mod_windows.close_all();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(card(&view, cx).is_none());
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.url_card_open(shown.token, window, cx));
    });
    assert_eq!(opened(cx), None);
}
