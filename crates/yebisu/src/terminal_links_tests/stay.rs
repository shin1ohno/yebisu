//! A card while its pane goes on printing, and the second Command press.
use super::{
    tap::{command, finger, press, received, target},
    touch::{card, centre, connected, opened, show},
};
use crate::{app::Smoke, terminal_links::qa};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px};
use sheprd_client::protocol::PaneSurfaceFrame;
use std::sync::Arc;

/// The next frame of the terminal, as `edit` makes it from this one.
fn frame(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut PaneSurfaceFrame),
) {
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        surface.surface_revision += 1;
        for pane in &mut surface.panes {
            pane.content_revision += 1;
        }
        edit(&mut surface);
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
}

/// A program prints `lines` more rows: every row goes up, with its links.
fn print(surface: &mut PaneSurfaceFrame, lines: usize) {
    let cells = lines * usize::from(surface.frame.width);
    surface.frame.cells.rotate_left(cells);
    let first = surface.frame.cells.len() - cells;
    for cell in &mut surface.frame.cells[first..] {
        (cell.symbol, cell.hyperlink) = ("x".into(), None);
    }
}

#[gpui::test]
fn start_1_a_second_command_tap_on_a_labelled_link_opens_it(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    cx.simulate_modifiers_change(command());
    let at = target(&view, cx, "osc8");
    finger(cx, at);
    assert!(card(&view, cx).is_some(), "no card");
    // The pane prints meanwhile, and the link moves with its rows.
    frame(&view, cx, |surface| print(surface, 2));
    let row = view.read_with(cx, |this, _| this.terminal.geometry.cell_height);
    finger(cx, at - gpui::point(px(0.), px(row * 2.)));
    assert_eq!(cx.opened_url().as_deref(), Some(qa::OSC8));
    assert!(card(&view, cx).is_none(), "the card stayed");
    assert_eq!(received(&view, cx, &wire), [], "the terminal got input");
}

/// Another link, or the same one without Command, is not its Open.
#[gpui::test]
fn start_1_only_command_on_the_same_link_opens_it(cx: &mut TestAppContext) {
    for (name, modifiers, next) in [
        ("plain", command(), false),
        ("wrapped", command(), false),
        ("osc8", Modifiers::default(), false),
        ("osc8", command(), true),
    ] {
        let (view, cx, _wire) = connected(cx);
        show(&view, cx, "osc8");
        let at = target(&view, cx, name);
        press(cx, at, modifiers);
        assert_eq!(cx.opened_url().is_some(), next, "{name} {modifiers:?}");
        assert!(card(&view, cx).is_none(), "{name}: the card stayed");
    }
}

#[gpui::test]
fn start_1_a_card_stays_while_its_link_is_on_the_screen(cx: &mut TestAppContext) {
    for name in ["osc8", "plain", "mailto"] {
        let (view, cx, _wire) = connected(cx);
        let shown = show(&view, cx, name);
        for lines in [0, 1, 3] {
            frame(&view, cx, |surface| {
                surface.frame.cells[0].symbol = lines.to_string();
                print(surface, lines);
            });
            let now = card(&view, cx).unwrap_or_else(|| panic!("{name}: gone at {lines}"));
            assert_eq!((now.token, now.proof), (shown.token, shown.proof.clone()));
        }
        if name != "mailto" {
            let open = centre(cx, "url-card-open");
            finger(cx, open);
            let url = if name == "osc8" { qa::OSC8 } else { qa::PLAIN };
            assert_eq!(cx.opened_url().as_deref(), Some(url));
        }
    }
}

/// The label stays and its address is another one, the text is another one,
/// or the link has scrolled away.
#[gpui::test]
fn start_1_a_card_goes_with_its_link(cx: &mut TestAppContext) {
    type Edit = fn(&mut PaneSurfaceFrame);
    let edits: [Edit; 3] = [
        |surface| surface.frame.hyperlinks = vec!["https://evil.test/".into(); 8],
        |surface| {
            for cell in &mut surface.frame.cells {
                if cell.hyperlink.is_some() {
                    cell.symbol = "z".into();
                }
            }
        },
        |surface| {
            let rows = usize::from(surface.frame.height);
            print(surface, rows);
        },
    ];
    for (case, edit) in edits.into_iter().enumerate() {
        let (view, cx, _wire) = connected(cx);
        let token = show(&view, cx, "osc8").token;
        // Before any draw could say so, and after one.
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                let shown = this.terminal.live.surface.as_ref();
                let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
                surface.surface_revision += 1;
                edit(&mut surface);
                this.terminal.live.surface = Some(Arc::new(surface));
                this.url_card_open(token, window, cx);
            });
        });
        assert_eq!(cx.opened_url(), None, "{case}");
        assert!(card(&view, cx).is_none(), "{case}");
    }
}

/// Herdr 1 tells of its panes and draws them in two messages. Between them
/// there is no frame to compare with; the card waits for it.
#[gpui::test]
fn start_1_a_card_waits_for_the_frame_of_a_newer_list(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "osc8");
    frame(&view, cx, |surface| surface.projection_revision += 1);
    assert!(view.read_with(cx, |this, _| this.terminal.coherent_frame().is_none()));
    assert_eq!(card(&view, cx).map(|card| card.token), Some(shown.token));
    frame(&view, cx, |surface| surface.projection_revision -= 1);
    assert_eq!(card(&view, cx).map(|card| card.token), Some(shown.token));
    frame(&view, cx, |surface| surface.projection_revision += 1);
    view.update(cx, |this, cx| {
        this.terminal.link.generation += 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(card(&view, cx).is_none(), "it waits on another connection");
}

#[gpui::test]
fn start_2_an_address_that_signs_in_opens_from_the_card(cx: &mut TestAppContext) {
    for (address, heading) in [
        (
            "https://bank.example:hunter2@evil.example/a",
            "Opens evil.example, signed in as bank.example",
        ),
        (
            "https://:hunter2@evil.example/",
            "Opens evil.example, with a password",
        ),
        (
            "http://me@10.0.0.7:8080/",
            "Opens 10.0.0.7, signed in as me",
        ),
    ] {
        let (view, cx, _wire, (x, y)) = super::copy::core_text(cx, address, serde_json::json!([]));
        let (log, lines) = std::sync::mpsc::sync_channel(200);
        view.update(cx, |this, _| {
            this.observation = crate::observation::Observation::injected(log);
        });
        let at = super::core_open::at(&view, cx, (x + 9, y));
        for _ in 0..2 {
            // Command and a tap never opens it, a second time neither.
            press(cx, at, command());
            assert_eq!(opened(&view, cx), 0, "{address}");
            let shown = card(&view, cx).unwrap_or_else(|| panic!("{address}: no card"));
            assert_eq!(crate::terminal_links::menu::heading(&shown), heading);
            assert_eq!(shown.shown_target(), Some(address));
        }
        let open = centre(cx, "url-card-open");
        finger(cx, open);
        assert_eq!(cx.opened_url().as_deref(), Some(address));
        // The status line and the log are there to be read by others.
        let status = view.read_with(cx, |this, _| this.terminal_status().to_string());
        let lines: Vec<_> = lines.try_iter().map(|line| line.to_string()).collect();
        assert!(!lines.is_empty(), "fixture: no log");
        let written = format!("{status} {lines:?}");
        assert!(!written.contains("hunter2"), "{written}");
        assert!(!written.contains("bank.example"), "{written}");
        let secret = crate::terminal_links::open::digest(address);
        assert!(!written.contains(&secret), "a digest to guess it from");
    }
}

#[gpui::test]
fn start_2_an_address_with_unseen_characters_stays_refused(cx: &mut TestAppContext) {
    let address = "https://bank.example@\u{202e}evil.example/";
    let (view, cx, _wire, (x, y)) = super::copy::core_text(cx, address, serde_json::json!([]));
    let at = super::core_open::at(&view, cx, (x + 9, y));
    press(cx, at, command());
    let shown = card(&view, cx);
    assert!(
        shown.is_none_or(|card| card.ready_target().is_none()),
        "{address}"
    );
    assert_eq!(cx.opened_url(), None);
}

/// Two links that read the same and differ only in an address the card alone
/// shows are two links: a file's, and one that signs in.
#[gpui::test]
fn start_1_the_same_words_with_another_refused_address_are_another_link(cx: &mut TestAppContext) {
    for (shown, other) in [
        ("file:///a/README.md", "file:///b/README.md"),
        ("https://me@good.example/", "https://me@other.example/"),
    ] {
        let (view, cx, _wire) = connected(cx);
        let at = target(&view, cx, "osc8");
        frame(&view, cx, |surface| {
            surface.frame.hyperlinks = vec![shown.into(); 8];
        });
        super::touch::hold(cx, at);
        super::touch::lift(cx, at);
        frame(&view, cx, |_| {});
        assert!(card(&view, cx).is_some(), "fixture: {shown} has no card");
        frame(&view, cx, |surface| {
            surface.frame.hyperlinks = vec![other.into(); 8];
        });
        assert!(card(&view, cx).is_none(), "{shown}: the card stayed");
    }
}

/// Between a list and its frame a button waits: the card is there after it.
#[gpui::test]
fn start_1_a_tap_before_the_frame_leaves_the_card(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let token = show(&view, cx, "osc8").token;
    let at = target(&view, cx, "osc8");
    frame(&view, cx, |surface| surface.projection_revision += 1);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.url_card_open(token, window, cx);
            this.url_card_copy(token, window, cx);
            this.url_card_paste(token, window, cx);
        });
    });
    press(cx, at, command());
    assert_eq!(cx.opened_url(), None);
    assert_eq!(card(&view, cx).map(|card| card.token), Some(token));
    frame(&view, cx, |surface| surface.projection_revision -= 1);
    let open = centre(cx, "url-card-open");
    finger(cx, open);
    assert_eq!(cx.opened_url().as_deref(), Some(qa::OSC8));
}

/// Nobody has read the card that the first tap of a double tap shows.
#[gpui::test]
fn start_1_a_double_tap_does_not_open_what_was_not_read(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    cx.simulate_modifiers_change(command());
    let at = target(&view, cx, "osc8");
    finger(cx, at);
    finger(cx, at);
    assert_eq!(cx.opened_url(), None);
    assert!(card(&view, cx).is_some(), "the card went");
    std::thread::sleep(std::time::Duration::from_millis(600));
    finger(cx, at);
    assert_eq!(cx.opened_url().as_deref(), Some(qa::OSC8));
}

/// The heading names what the address really opens, or the card has no Open.
#[gpui::test]
fn start_2_the_heading_names_the_host_as_it_is_read(cx: &mut TestAppContext) {
    for (address, host) in [
        ("https://bank.example@%65vil.example/", Some("evil.example")),
        ("https://u@b\u{430}nk.example/", Some("xn--bnk-6cd.example")),
        ("https://u@[bank.example]evil.example/", None),
    ] {
        let signs = crate::terminal_links::plain::sign_in(address);
        assert_eq!(signs.map(|who| who.host).as_deref(), host, "{address}");
    }
    let _ = cx;
}
