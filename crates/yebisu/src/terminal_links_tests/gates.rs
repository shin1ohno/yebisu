//! Option B's gates, one case each, through the production handlers: who
//! owns a long press (T3), which targets a card may open (T5), and every
//! context change that revokes a shown card (T7). Each gate has a positive
//! case beside its negative one, so removing the gate fails a named case.
use super::{
    tap::{finger, received, target},
    touch::{card, centre, connected, hold, lift, opened, pane_context, show, tap_button},
};
use crate::{
    app::Smoke,
    edit_menu::{Availability, MenuPresenter, MenuToken},
    terminal::{HIDDEN, UNDERLINE},
    terminal_links::{Refusal, qa, touch::Proof},
};
use gpui::{AnyWindowHandle, Entity, Pixels, Point, TestAppContext, VisualTestContext, point, px};
use sheprd_client::protocol::{PaneSurfacePane, SurfaceRect};
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// The native edit menu's presentations, recorded instead of UIKit's.
#[derive(Default)]
struct Calls {
    presented: Vec<Point<Pixels>>,
}
struct Recorder(Rc<RefCell<Calls>>);
impl MenuPresenter for Recorder {
    fn publish(&mut self, _: AnyWindowHandle, _: Option<Availability>) {}
    fn present(&mut self, _: AnyWindowHandle, at: Point<Pixels>) -> Option<MenuToken> {
        let mut calls = self.0.borrow_mut();
        calls.presented.push(at);
        Some(MenuToken::Recorded(calls.presented.len() as u64))
    }
    fn dismiss(&mut self, _: AnyWindowHandle, _: MenuToken) {}
    fn revoked(&self, _: AnyWindowHandle, _: MenuToken) -> Option<String> {
        None
    }
}

fn record(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Rc<RefCell<Calls>> {
    let calls = Rc::new(RefCell::new(Calls::default()));
    view.update(cx, |this, _| {
        this.edit_menu.presenter = Box::new(Recorder(calls.clone()));
    });
    calls
}

/// Edits the shown surface, in the drawn copy and the reader's mailbox.
pub(super) fn edit_surface(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut sheprd_client::protocol::PaneSurfaceFrame),
) {
    view.update(cx, |this, cx| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface");
        };
        let mut surface = (**shown).clone();
        edit(&mut surface);
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        if let Ok(mut live) = this.terminal.link.inbox.lock() {
            live.surface = Some(surface);
        }
        cx.notify();
    });
    cx.run_until_parked();
}

/// T3: Select mode and an active selection keep the selection's menu, the
/// edit bar, with no iPadOS menu beside it (SH1-758); no card.
#[gpui::test]
fn t3_select_mode_keeps_the_edit_bar_as_its_menu(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let calls = record(&view, cx);
    view.update(cx, |this, _| this.handoff.select_mode = true);
    let at = target(&view, cx, "plain");
    hold(cx, at);
    lift(cx, at);
    assert!(card(&view, cx).is_none(), "a card over Select mode");
    assert_eq!(
        calls.borrow().presented.len(),
        0,
        "an iPadOS menu beside the edit bar"
    );
    assert!(
        view.read_with(cx, |this, _| this.is_selecting()),
        "the edit bar left"
    );
    assert_eq!(cx.opened_url(), None);
    view.update(cx, |this, _| this.handoff.select_mode = false);
    assert_eq!(received(&view, cx, &wire), []);
}

/// T3: a selection a double tap started (not passive) keeps its menu, the
/// edit bar, with no iPadOS menu beside it (SH1-758); the selection is
/// untouched.
#[gpui::test]
fn t3_an_active_selection_keeps_the_edit_bar_as_its_menu(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let calls = record(&view, cx);
    let word = target(&view, cx, "path");
    finger(cx, word);
    finger(cx, word);
    let before = view.update(cx, |this, _| {
        assert!(this.handoff.blocks_input(), "the double tap did not select");
        this.handoff.selection.as_ref().and_then(|s| s.text())
    });
    let at = target(&view, cx, "plain");
    hold(cx, at);
    lift(cx, at);
    assert!(card(&view, cx).is_none(), "a card over a selection");
    assert_eq!(
        calls.borrow().presented.len(),
        0,
        "an iPadOS menu beside the edit bar"
    );
    assert!(
        view.read_with(cx, |this, _| this.is_selecting()),
        "the edit bar left"
    );
    let after = view.update(cx, |this, _| {
        this.handoff.selection.as_ref().and_then(|s| s.text())
    });
    assert_eq!(before, after, "the selection changed");
}

/// T3: a passive highlight from an ordinary tap does not block the card,
/// and the card leaves it as it was.
#[gpui::test]
fn t3_a_passive_highlight_allows_the_card_and_stays(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let calls = record(&view, cx);
    let word = target(&view, cx, "path");
    finger(cx, word);
    view.update(cx, |this, _| {
        assert!(this.handoff.passive_highlight, "no passive highlight");
        assert!(!this.handoff.blocks_input());
    });
    let shown = show(&view, cx, "plain");
    assert_eq!(shown.ready_target(), Some(qa::PLAIN));
    assert!(calls.borrow().presented.is_empty(), "native menu shown too");
    tap_button(cx, "url-card-cancel");
    view.update(cx, |this, _| {
        assert!(
            this.handoff.passive_highlight,
            "the card ended the highlight"
        );
    });
    assert_eq!(received(&view, cx, &wire), []);
}

/// T3: a long press on text that is no link, also SGR-underlined text,
/// is the native menu as before.
#[gpui::test]
fn t3_non_links_and_sgr_underlines_keep_the_native_menu(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let calls = record(&view, cx);
    let plain = target(&view, cx, "plain");
    let row = view.update(cx, |this, _| this.terminal.geometry.cell_height);
    // The row above the plain address: the peer's own text.
    let text = plain - point(px(0.), px(row * 2.));
    hold(cx, text);
    lift(cx, text);
    assert!(card(&view, cx).is_none(), "a card on plain text");
    // Underline every cell of the row the path is on, past the path.
    let path = target(&view, cx, "path");
    edit_surface(&view, cx, |surface| {
        let width = usize::from(surface.frame.width);
        for cell in surface.frame.cells.iter_mut().skip(17 * width).take(width) {
            cell.modifier |= UNDERLINE;
        }
    });
    let underlined = path
        + point(
            px(view.update(cx, |this, _| this.terminal.geometry.cell_width) * 14.),
            px(0.),
        );
    hold(cx, underlined);
    lift(cx, underlined);
    assert!(card(&view, cx).is_none(), "a card on SGR underline");
    assert_eq!(calls.borrow().presented.len(), 2, "native menu each time");
    assert_eq!(cx.opened_url(), None);
}

/// T3/B8: Copy/Paste… closes the card and opens the native menu where the
/// press was.
#[gpui::test]
fn t3_copy_paste_opens_the_native_menu_at_the_press(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let calls = record(&view, cx);
    let at = target(&view, cx, "osc8");
    show(&view, cx, "osc8");
    tap_button(cx, "url-card-copy-paste");
    assert!(card(&view, cx).is_none(), "card stayed");
    assert_eq!(calls.borrow().presented.as_slice(), &[at], "native menu");
    assert_eq!(cx.opened_url(), None);
    assert_eq!(received(&view, cx, &wire), []);
}

/// T5: an explicit hyperlink whose destination is no `http`/`https`
/// address, or is malformed, shows the refusal and the literal target and
/// opens nothing.
#[gpui::test]
fn t5_disallowed_targets_never_open(cx: &mut TestAppContext) {
    let long = format!("https://example.com/{}", "a".repeat(8200));
    let cases: Vec<(String, Refusal)> = vec![
        (
            "mailto:qa@example.com".into(),
            Refusal::Scheme("mailto".into()),
        ),
        (
            "javascript:alert(1)".into(),
            Refusal::Scheme("javascript".into()),
        ),
        (
            "JavaScript:alert(1)".into(),
            Refusal::Scheme("javascript".into()),
        ),
        ("data:text/html,hi".into(), Refusal::Scheme("data".into())),
        ("ssh://host.example".into(), Refusal::Scheme("ssh".into())),
        (
            "custom-app://open".into(),
            Refusal::Scheme("custom-app".into()),
        ),
        ("file:///etc/passwd".into(), Refusal::Path),
        ("/etc/hosts".into(), Refusal::Path),
        ("https://".into(), Refusal::Malformed),
        ("http:///nohost".into(), Refusal::Malformed),
        ("https://exa mple.com/".into(), Refusal::Malformed),
        ("https://example.com/\u{7}bell".into(), Refusal::Malformed),
        (long, Refusal::Malformed),
    ];
    let (view, cx, wire) = connected(cx);
    let at = target(&view, cx, "osc8");
    for (destination, refusal) in cases {
        let named = destination.chars().take(40).collect::<String>();
        let shown = destination.clone();
        edit_surface(&view, cx, |surface| {
            let index = surface
                .frame
                .hyperlinks
                .iter()
                .position(|link| link == qa::OSC8)
                .unwrap_or_else(|| panic!("fixture hyperlink"));
            surface.frame.hyperlinks[index] = shown;
        });
        hold(cx, at);
        lift(cx, at);
        let card = card(&view, cx).unwrap_or_else(|| panic!("{named}: no card"));
        assert_eq!(card.proof, Proof::Refused(refusal), "{named}");
        assert_eq!(card.ready_target(), None, "{named}");
        assert_eq!(
            card.destination.as_deref(),
            Some(destination.as_str()),
            "{named}"
        );
        // A path offers the file on its host instead (#958).
        if card.names_path() {
            assert!(cx.debug_bounds("url-card-open").is_none(), "{named}");
        } else {
            tap_button(cx, "url-card-open");
        }
        assert_eq!(cx.opened_url(), None, "{named} opened");
        tap_button(cx, "url-card-cancel");
        edit_surface(&view, cx, |surface| {
            if let Some(link) = surface
                .frame
                .hyperlinks
                .iter_mut()
                .find(|l| **l == destination)
            {
                *link = qa::OSC8.into();
            }
        });
    }
    assert_eq!(opened(&view, cx), 0);
    assert_eq!(received(&view, cx, &wire), []);
}

/// T5: an OSC 8 link drawn as one address and naming another: the card
/// shows both, Open opens the destination, never the drawn text.
#[gpui::test]
fn t5_the_destination_not_the_label_opens(cx: &mut TestAppContext) {
    const DRAWN: &str = "https://good.example/";
    const DESTINATION: &str = "https://other.example/x?y=1";
    let (view, cx, wire) = connected(cx);
    let at = target(&view, cx, "osc8");
    edit_surface(&view, cx, |surface| {
        let width = usize::from(surface.frame.width);
        let index = surface
            .frame
            .hyperlinks
            .iter()
            .position(|link| link == qa::OSC8)
            .unwrap_or_else(|| panic!("fixture hyperlink"));
        surface.frame.hyperlinks[index] = DESTINATION.into();
        let start = 15 * width + 1;
        for (offset, ch) in DRAWN.chars().enumerate() {
            let cell = &mut surface.frame.cells[start + offset];
            cell.symbol = ch.to_string();
            cell.hyperlink = u32::try_from(index).ok();
        }
    });
    hold(cx, at);
    lift(cx, at);
    let shown = card(&view, cx).unwrap_or_else(|| panic!("no card"));
    assert_eq!(shown.ready_target(), Some(DESTINATION));
    assert_eq!(shown.label.as_deref(), Some(DRAWN));
    tap_button(cx, "url-card-open");
    assert_eq!(cx.opened_url().as_deref(), Some(DESTINATION));
    assert_eq!(received(&view, cx, &wire), []);
}

/// T5: a hyperlink index the frame's table lacks is refused; concealed
/// text is no link at all.
#[gpui::test]
fn t5_missing_table_entries_and_concealed_text(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let calls = record(&view, cx);
    let osc8 = target(&view, cx, "osc8");
    edit_surface(&view, cx, |surface| {
        for cell in &mut surface.frame.cells {
            if cell.hyperlink.is_some() {
                cell.hyperlink = Some(99);
            }
        }
    });
    let missing = {
        hold(cx, osc8);
        lift(cx, osc8);
        card(&view, cx).unwrap_or_else(|| panic!("no card"))
    };
    assert_eq!(missing.proof, Proof::Refused(Refusal::Malformed));
    tap_button(cx, "url-card-cancel");
    let at = target(&view, cx, "plain");
    edit_surface(&view, cx, |surface| {
        let width = usize::from(surface.frame.width);
        for cell in surface.frame.cells.iter_mut().skip(12 * width).take(width) {
            cell.modifier |= HIDDEN;
        }
    });
    hold(cx, at);
    lift(cx, at);
    assert!(card(&view, cx).is_none(), "a card on concealed text");
    assert_eq!(calls.borrow().presented.len(), 1, "native menu");
    assert_eq!(cx.opened_url(), None);
}

/// One T7 change, applied after the card is Ready.
type Change = fn(&mut Smoke, &mut gpui::Window);

/// T7: each change between showing a card and pressing Open revokes it;
/// an Open callback captured before the change opens nothing.
fn revoked_by(cx: &mut TestAppContext, name: &str, change: Change) {
    let (view, cx, wire) = connected(cx);
    let shown = show(&view, cx, "plain");
    assert_eq!(shown.ready_target(), Some(qa::PLAIN), "{name}");
    let open = centre(cx, "url-card-open");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            change(this, window);
            // The captured callback, before any draw could revoke it.
            this.url_card_open(shown.token, window, cx);
        })
    });
    assert_eq!(opened(&view, cx), 0, "{name}: opened after the change");
    assert_eq!(cx.opened_url(), None, "{name}");
    cx.run_until_parked();
    finger(cx, open);
    assert_eq!(opened(&view, cx), 0, "{name}: a later tap opened");
    assert!(
        card(&view, cx).is_none_or(|card| card.token != shown.token),
        "{name}: card came back"
    );
    view.update(cx, |this, _| {
        this.handoff.select_mode = false;
        this.terminal.live.connected = true;
    });
    let _ = received(&view, cx, &wire);
}

fn bump_surface(
    this: &mut Smoke,
    edit: impl FnOnce(&mut sheprd_client::protocol::PaneSurfaceFrame),
) {
    let Some(shown) = this.terminal.live.surface.as_ref() else {
        panic!("surface");
    };
    let mut surface = (**shown).clone();
    edit(&mut surface);
    this.terminal.live.surface = Some(Arc::new(surface));
}

#[gpui::test]
fn t7_same_identity_control_opens(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "plain");
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_open(shown.token, window, cx)));
    assert_eq!(opened(&view, cx), 1, "the unchanged card did not open");
    assert_eq!(cx.opened_url().as_deref(), Some(qa::PLAIN));
}

#[gpui::test]
fn t7_board_selection(cx: &mut TestAppContext) {
    revoked_by(cx, "board", |this, _| this.board.selection += 1);
}

#[gpui::test]
fn t7_generation(cx: &mut TestAppContext) {
    revoked_by(cx, "generation", |this, _| {
        this.terminal.link.generation += 1
    });
}

#[gpui::test]
fn t7_input_epoch(cx: &mut TestAppContext) {
    revoked_by(cx, "epoch", |this, _| this.terminal.live.input_epoch += 1);
}

#[gpui::test]
fn t7_host(cx: &mut TestAppContext) {
    revoked_by(cx, "host", |this, _| {
        this.terminal.reconnect.target = "other".into()
    });
}

#[gpui::test]
fn t7_boot(cx: &mut TestAppContext) {
    revoked_by(cx, "boot", |this, _| {
        bump_surface(this, |s| s.boot_id = "boot-v2".into())
    });
}

#[gpui::test]
fn t7_surface_revision(cx: &mut TestAppContext) {
    kept_by(cx, "surface", |this, _| {
        bump_surface(this, |s| s.surface_revision += 1)
    });
}

/// A list of panes without its frame: the card waits for that, and nothing
/// opens meanwhile.
#[gpui::test]
fn t7_projection_revision(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "plain");
    let open = centre(cx, "url-card-open");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            bump_surface(this, |s| s.projection_revision += 1);
            this.url_card_open(shown.token, window, cx);
        })
    });
    cx.run_until_parked();
    finger(cx, open);
    assert_eq!(opened(&view, cx), 0, "opened without a frame");
    assert_eq!(cx.opened_url(), None);
    let token = card(&view, cx).map(|card| card.token);
    assert_eq!(token, Some(shown.token), "the card waits");
}

/// Other content of the pane may change while the card is read, as long as
/// its link is there.
fn kept_by(cx: &mut TestAppContext, name: &str, change: Change) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "plain");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            change(this, window);
            this.url_card_open(shown.token, window, cx);
        })
    });
    assert_eq!(opened(&view, cx), 1, "{name}: the card went");
    assert_eq!(cx.opened_url().as_deref(), Some(qa::PLAIN), "{name}");
}

/// T7 on a surface with a pane: its rectangle and its ID. Its content may
/// change.
fn in_pane(cx: &mut TestAppContext, name: &str, opens: u64, change: fn(&mut PaneSurfacePane)) {
    let (view, cx, _wire) = connected(cx);
    edit_surface(&view, cx, |surface| {
        let rect = SurfaceRect {
            x: 0,
            y: 0,
            width: surface.frame.width,
            height: surface.frame.height,
        };
        surface.panes = vec![PaneSurfacePane {
            pane_id: "w1:p1".into(),
            content_revision: 1,
            rect,
            inner_rect: rect,
            scrollbar_rect: None,
            scroll: None,
            focused: true,
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            alternate_screen_active: false,
            pixel_width: 0,
            pixel_height: 0,
        }];
    });
    let shown = show(&view, cx, "plain");
    assert!(pane_context(&shown).pane.is_some(), "{name}: no pane read");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            bump_surface(this, |s| {
                if let Some(pane) = s.panes.first_mut() {
                    change(pane);
                }
            });
            this.url_card_open(shown.token, window, cx);
        })
    });
    assert_eq!(opened(&view, cx), opens, "{name}");
}

#[gpui::test]
fn t7_pane_content_revision(cx: &mut TestAppContext) {
    in_pane(cx, "content", 1, |pane| pane.content_revision += 1);
}

#[gpui::test]
fn t7_pane_rect(cx: &mut TestAppContext) {
    in_pane(cx, "rect", 0, |pane| pane.inner_rect.height -= 1);
}

#[gpui::test]
fn t7_pane_id(cx: &mut TestAppContext) {
    in_pane(cx, "id", 0, |pane| pane.pane_id = "w1:p2".into());
}

#[gpui::test]
fn t7_link_text(cx: &mut TestAppContext) {
    revoked_by(cx, "text", |this, _| {
        bump_surface(this, |s| {
            let width = usize::from(s.frame.width);
            for cell in s.frame.cells.iter_mut().skip(12 * width).take(width) {
                if cell.symbol == "?" {
                    cell.symbol = "#".into();
                }
            }
        })
    });
}

#[gpui::test]
fn t7_geometry(cx: &mut TestAppContext) {
    revoked_by(cx, "cell", |this, _| {
        this.terminal.geometry.cell_width += 0.5
    });
}

#[gpui::test]
fn t7_slide(cx: &mut TestAppContext) {
    revoked_by(cx, "slide", |this, _| {
        let rect = SurfaceRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        this.terminal.geometry.slide = Some((rect, 0.5));
    });
}

#[gpui::test]
fn t7_disconnect(cx: &mut TestAppContext) {
    revoked_by(cx, "disconnect", |this, _| {
        this.terminal.live.connected = false
    });
}

/// T7: an inactive scene: the activation observer revokes the card, and
/// the callback's own gate refuses even without the observer.
#[gpui::test]
fn t7_inactive_scene(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "plain");
    cx.deactivate_window();
    view.update(cx, |this, _| {
        this.terminal.url_actions.card = Some(shown.clone())
    });
    cx.update(|window, cx| {
        assert!(!window.is_window_active());
        view.update(cx, |this, cx| this.url_card_open(shown.token, window, cx))
    });
    assert_eq!(opened(&view, cx), 0, "opened while inactive");
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn t7_find(cx: &mut TestAppContext) {
    revoked_by(cx, "find", |this, _| this.find_handoff.paused = true);
}

#[gpui::test]
fn t7_sheet(cx: &mut TestAppContext) {
    revoked_by(cx, "sheet", |this, _| this.settings_modal = true);
}

#[gpui::test]
fn t7_palette(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "plain");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            assert!(this.toggle_palette(window, cx).is_ok());
            this.url_card_open(shown.token, window, cx);
        });
    });
    assert!(card(&view, cx).is_none(), "palette: card stayed open");
    assert_eq!(opened(&view, cx), 0, "palette: opened");
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn t7_selection(cx: &mut TestAppContext) {
    revoked_by(cx, "selection", |this, _| this.handoff.select_mode = true);
}

#[gpui::test]
fn t7_navigation(cx: &mut TestAppContext) {
    revoked_by(cx, "closed", |this, _| this.terminal.open = false);
}

/// T7: a change away and back, with a draw in between, still revokes.
#[gpui::test]
fn t7_away_and_back(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let shown = show(&view, cx, "plain");
    view.update(cx, |this, cx| {
        this.board.selection += 1;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(card(&view, cx).is_none(), "the draw kept a changed card");
    view.update(cx, |this, _| this.board.selection -= 1);
    cx.update(|window, cx| view.update(cx, |this, cx| this.url_card_open(shown.token, window, cx)));
    assert_eq!(opened(&view, cx), 0, "a card came back after a change");
    assert!(card(&view, cx).is_none(), "the card came back");
}

/// herdr-app #1166: a card would show the address that hidden text hides.
#[gpui::test]
fn issue_1166_hidden_text_takes_its_link_card_along(cx: &mut TestAppContext) {
    revoked_by(cx, "hidden text", |this, _| {
        this.terminal_look.text_hidden = true
    });
}

/// Neither a held finger nor a Command click names a hidden address.
#[gpui::test]
fn issue_1166_a_press_on_hidden_text_names_no_address(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    view.update(cx, |this, cx| {
        this.terminal_look.text_hidden = true;
        cx.notify();
    });
    cx.run_until_parked();
    let at = target(&view, cx, "plain");
    hold(cx, at);
    lift(cx, at);
    assert!(card(&view, cx).is_none(), "a card over hidden text");
    super::tap::press(cx, at, super::tap::command());
    assert_eq!(cx.opened_url(), None);
    view.read_with(cx, |this, _| {
        assert!(this.actions.key_status.is_none(), "the status line");
    });
}
