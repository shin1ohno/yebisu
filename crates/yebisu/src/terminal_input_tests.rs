use super::*;
use crate::{
    discard_recovery_tests::expected_key, input_geometry::InputGeometry, mock_peer,
    terminal_painter::TerminalPainter,
};
use gpui::EntityInputHandler;
use gpui::{
    Bounds, Empty, KeyDownEvent, Keystroke, Point, TestAppContext, canvas, font, point, prelude::*,
    px, size,
};
use sheprd_client::{ClientEvent, protocol::*};
use std::sync::Arc;

#[path = "terminal_input_tests/hardware.rs"]
mod hardware;
#[path = "terminal_input_tests/key_drop.rs"]
mod key_drop;
#[path = "terminal_input_tests/taken_focus.rs"]
mod taken_focus;
#[path = "terminal_input_tests/w0i1_burst.rs"]
mod w0i1_burst;
#[path = "terminal_input_tests/w0i1_typing.rs"]
mod w0i1_typing;

fn live() -> Live {
    let mut live = Live::default();
    live.connected = true;
    let snapshot: ClientShellSnapshot =
        serde_json::from_str(mock_peer::SNAPSHOT).unwrap_or_else(|e| panic!("fixture: {e}"));
    live.apply(ClientEvent::Snapshot(Arc::new(snapshot)));
    live.apply(ClientEvent::Surface(Arc::new(mock_peer::surface(7))));
    live
}
fn ready() -> TerminalInput {
    let mut state = TerminalInput::default();
    state.sync(&live(), 1, None);
    state
}
fn key(name: &'static str, held: bool) -> KeyDownEvent {
    KeyDownEvent {
        keystroke: Keystroke::parse(name).unwrap_or_else(|e| panic!("key: {e}")),
        is_held: held,
        prefer_character_input: false,
    }
}
fn marked() -> TerminalInput {
    let mut input = ready();
    input.mark("a😀かな", Some(1..3));
    input
}
#[test]
fn emoji_utf16_selection_and_reads_do_not_split_a_scalar() {
    let mut state = marked();
    assert_eq!(state.composition.marked, Some(0..5));
    assert_eq!(state.composition.selected, 1..3);
    let start = state.composition.byte(1);
    let end = state.composition.byte(3);
    assert_eq!(&state.composition.text[start..end], "😀");
    state.mark("a😀b", Some(2..2));
    assert_eq!(
        state.composition.selected,
        3..3,
        "surrogate midpoint must snap to a scalar boundary"
    );
}
#[test]
fn remote_pane_change_discards_composition_and_late_commit() {
    let mut input = marked();
    let mut live = live();
    let mut snapshot = live
        .snapshot
        .as_deref()
        .cloned()
        .unwrap_or_else(|| panic!("snapshot"));
    snapshot.focused_pane_id = Some("w1:p2".into());
    live.snapshot = Some(Arc::new(snapshot));
    input.sync(&live, 1, None);
    assert!(
        input.composition.text.is_empty(),
        "old pane's marked text survived"
    );
    assert!(
        input.commit("旧変換").is_none(),
        "old pane's late commit leaked"
    );
    input.fresh_gesture();
    assert!(input.commit("新").is_some());
}
#[test]
fn popup_open_replace_and_close_each_discard_composition() {
    let mut live = live();
    let mut input = marked();
    for popup_id in [Some("popup-1"), Some("popup-2"), None] {
        let mut surface = live
            .surface
            .as_deref()
            .cloned()
            .unwrap_or_else(|| panic!("surface"));
        surface.popup = popup_id.map(|id| {
            Box::new(ClientShellPopupSurface {
                terminal_id: id.into(),
                title: "test".into(),
                width: None,
                height: None,
                frame: surface.frame.clone(),
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                pixel_width: 0,
                pixel_height: 0,
            })
        });
        live.surface = Some(Arc::new(surface));
        input.sync(&live, 1, None);
        assert!(
            input.composition.text.is_empty(),
            "popup boundary retained marked text"
        );
        assert!(input.commit("late").is_none());
        input.fresh_gesture();
        input.mark("next", Some(1..2));
    }
}
#[test]
fn disconnect_then_reconnect_does_not_replay_commit_or_held_keys() {
    let mut input = marked();
    let mut live = live();
    queue_text(&mut input, "queued");
    live.apply(ClientEvent::Disconnected {
        reason: "test".into(),
        ssh: None,
    });
    input.sync(&live, 1, None);
    assert!(input.commit("old").is_none());
    input.sync(&self::live(), 2, None);
    assert!(input.next().is_none());
    assert!(input.commit("late").is_none());
}
#[test]
fn setup_focus_never_accepts_terminal_text() {
    let input = ready();
    assert!(input.accepts(true, false));
    assert!(!input.accepts(true, true), "setup owns text input");
    assert!(
        !input.accepts(false, false),
        "unfocused terminal took input"
    );
}
#[test]
fn printable_key_and_commit_arrive_once_with_repeat_and_release() {
    let mut input = ready();
    assert!(input.key_down(&key("a", false), true).is_none());
    assert_eq!(
        input.commit("a").map(|input| input.event),
        Some(ClientPaneInputEvent::TextCommit("a".into()))
    );
    for (held, kind) in [(false, ClientKeyKind::Press), (true, ClientKeyKind::Repeat)] {
        let event = input
            .key_down(&key("ctrl-c", held), true)
            .map(|input| input.event);
        assert!(
            matches!(event, Some(ClientPaneInputEvent::Key {kind: k, tracks_release: true, ..}) if k == kind)
        );
    }
    assert!(matches!(
        input.held.release("c"),
        Some(ClientPaneInputEvent::Key {
            kind: ClientKeyKind::Release,
            modifiers: 2,
            ..
        })
    ));
    assert!(input.held.release("c").is_none());
    input.key_down(&key("left", false), false);
    assert!(input.held.release("left").is_none());
}
// The modifier bits `key_input` sends: shift 1, control 2, alt 4.
const SHIFT: u8 = 1;
const CONTROL: u8 = 2;
const ALT: u8 = 4;
const ENTER_KEYS: [(&str, u8); 6] = [
    ("enter", 0),
    ("ctrl-enter", CONTROL),
    ("ctrl-shift-enter", CONTROL | SHIFT),
    ("shift-enter", SHIFT),
    ("alt-enter", ALT),
    ("alt-shift-enter", ALT | SHIFT),
];
/// On a Mac, herdr-uikit lists a key command for each of these chords, so
/// UIKit hands GPUI the same press as on an iPad. This is yebisu's half of
/// that route: the key that press becomes, with exactly its modifiers. The
/// herdr-uikit pin does not change the answer; the test guards it.
#[test]
fn enter_with_each_modifier_set_is_sent_with_exactly_those_modifiers() {
    for report_all in [false, true] {
        for (name, modifiers) in ENTER_KEYS {
            let mut input = ready();
            let sent = input
                .key_down(&key(name, false), report_all)
                .map(|input| input.event);
            assert_eq!(
                sent,
                Some(expected_key(
                    ClientKeyCode::Enter,
                    modifiers,
                    ClientKeyKind::Press,
                    report_all
                )),
                "{name} with report_all={report_all}"
            );
        }
    }
}
/// A key command that confirms a composition sends no key of its own, so a
/// press that reaches yebisu while text is marked must not become one.
#[test]
fn enter_with_each_modifier_set_sends_no_key_while_a_composition_is_open() {
    for (name, _) in ENTER_KEYS {
        let mut input = marked();
        assert!(
            input.key_down(&key(name, false), true).is_none(),
            "{name} was sent during a composition"
        );
        assert_eq!(input.composition.text, "a😀かな", "{name} changed the text");
    }
}
#[test]
fn control_letters_are_sent_as_their_letter_with_control() {
    for (name, letter) in [
        ("ctrl-c", 'c'),
        ("ctrl-j", 'j'),
        ("ctrl-x", 'x'),
        ("ctrl-s", 's'),
        ("ctrl-a", 'a'),
    ] {
        let mut input = ready();
        let sent = input
            .key_down(&key(name, false), false)
            .map(|input| input.event);
        assert_eq!(
            sent,
            Some(expected_key(
                ClientKeyCode::Char(letter),
                CONTROL,
                ClientKeyKind::Press,
                false
            )),
            "{name}"
        );
    }
}
#[test]
fn option_and_command_variants_change_semantics() {
    let mut input = ready();
    assert!(input.key_down(&key("alt-p", false), false).is_none());
    input.options.option_alt = true;
    assert!(input.key_down(&key("alt-p", false), false).is_some());
    assert!(input.key_down(&key("cmd-c", false), false).is_none());
    input.options.command_control = true;
    assert!(matches!(
        input
            .key_down(&key("cmd-c", false), false)
            .map(|input| input.event),
        Some(ClientPaneInputEvent::Key { modifiers: 2, .. })
    ));
    input.mark("かな", Some(0..1));
    assert!(input.key_down(&key("escape", false), false).is_none());
    assert_eq!(input.composition.text, "かな");
}
#[test]
fn keyboard_resize_keeps_composition_and_fifo_only_for_same_target() {
    let mut input = marked();
    let live = live();
    let options = ConnectOptions {
        surface_size: ClientSurfaceSize { cols: 60, rows: 15 },
        ..Default::default()
    };
    input.sync(&live, 1, Some(options));
    assert!(!input.ready);
    assert!(
        input.accepts(true, false),
        "resize must not resign keyboard"
    );
    assert_eq!(input.composition.text, "a😀かな");
    assert_eq!(input.composition.selected, 1..3);
    queue_text(&mut input, "first");
    queue_text(&mut input, "second");
    assert!(input.next().is_none());
    input.sync(&live, 1, None);
    assert_eq!(
        input.next(),
        Some(ClientPaneInputEvent::TextCommit("firstsecond".into())),
        "held text leaves in order as one event"
    );
    assert!(input.next().is_none());
    for _ in 0..crate::link::HELD_TEXT {
        assert!(queue_text(&mut input, "x"));
    }
    assert!(!queue_text(&mut input, "overflow"));
}
#[gpui::test]
fn mid_clause_rotation_keyboard_resize_share_paint_hit_and_candidate_geometry(
    cx: &mut TestAppContext,
) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    cx.draw(Point::default(), size(px(900.), px(900.)), |_, _| {
        canvas(
            |_, _, _| (),
            |_, _, window, cx| {
                let mut painter = TerminalPainter::default();
                let font = font("Menlo");
                let cell_width = painter.cell_width(&font, window, cx);
                let mut input = ready();
                input.mark("kanakana", Some(2..4));
                for (width, height) in [(120., 300.), (260., 140.), (120., 100.)] {
                    let geometry = InputGeometry {
                        margin: Default::default(),
                        grid: Bounds::new(point(px(20.), px(80.)), size(px(width), px(height))),
                        cell_width,
                        cell_height: 20.,
                        slide: None,
                    };
                    let mut surface = mock_peer::surface(7);
                    let col = (width / cell_width).floor() as u16 - 1;
                    let row = (height / 20.).floor() as u16 - 1;
                    surface.frame.cursor = Some(CursorState {
                        x: col,
                        y: row,
                        visible: true,
                        shape: 1,
                    });
                    let cursor = geometry.cursor(Some(&surface));
                    let area = geometry.area(Some(&surface));
                    painter.paint_composition(
                        &input.composition.text,
                        cursor.origin,
                        area,
                        &font,
                        window,
                    );
                    let clause = painter.composition_bounds(
                        &input.composition.text,
                        input.composition.selected.clone(),
                        cursor,
                        area,
                        &font,
                        window,
                    );
                    let end = painter.composition_bounds(
                        &input.composition.text,
                        8..8,
                        cursor,
                        area,
                        &font,
                        window,
                    );
                    assert!(
                        clause.left() < cursor.left(),
                        "candidate must follow mid-clause, not cursor cell"
                    );
                    assert!(
                        clause.left() < end.left(),
                        "candidate must not jump to composition end"
                    );
                    assert_eq!(
                        painter.composition_index(
                            &input.composition.text,
                            clause.origin,
                            cursor,
                            area,
                            &font,
                            window
                        ),
                        Some(2),
                        "paint and hit-test differ"
                    );
                    assert!(geometry.contains(clause.origin));
                    assert_eq!(
                        clause.top(),
                        px(80. + f32::from(row) * 20.),
                        "rotation/keyboard resize must move candidate with painted row"
                    );
                    assert_eq!(
                        end.right(),
                        geometry.grid.right(),
                        "rotation/keyboard resize must use the new right edge"
                    );
                    assert_eq!(input.composition.selected, 2..4);
                }
            },
        )
        .size_full()
    });
}

#[test]
fn receiving_peer_gets_one_semantic_commit_and_rejects_after_disconnect() {
    use std::time::{Duration, Instant};
    let (client, received) = mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    let mut link = crate::link::Link::default();
    let generation = link.reset();
    link.install(generation, Ok(client));
    let deadline = Instant::now() + Duration::from_secs(5);
    let target = loop {
        if let Ok(live) = link.inbox.try_lock()
            && let Some(target) = destination(&live, generation)
        {
            break target;
        }
        assert!(
            Instant::now() < deadline,
            "peer never supplied coherent target"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    link.send_verified(&target, ClientPaneInputEvent::TextCommit("一😀".into()))
        .unwrap_or_else(|e| panic!("send: {e}"));
    let message = received
        .recv_timeout(Duration::from_secs(5))
        .unwrap_or_else(|e| panic!("receipt: {e}"));
    assert!(
        matches!(message,ClientMessage::ClientShellPaneInput{pane_id,events} if pane_id == "w1:p1" && events == vec![ClientPaneInputEvent::TextCommit("一😀".into())])
    );
    link.inbox
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .apply(ClientEvent::Disconnected {
            reason: "test".into(),
            ssh: None,
        });
    assert!(
        link.send_verified(&target, ClientPaneInputEvent::TextCommit("late".into()))
            .is_err(),
        "stale UI committed after reader disconnected"
    );
    assert!(
        received.recv_timeout(Duration::from_millis(100)).is_err(),
        "late or duplicate wire input"
    );
}

#[gpui::test]
fn uikit_handler_callbacks_preserve_mark_selection_and_setup_isolation(cx: &mut TestAppContext) {
    use crate::app::Smoke;
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        this.terminal.open = true;
        this.terminal.live = live();
        *this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = live();
        this.setup.busy = false;
        cx.notify();
    });
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.replace_and_mark_text_in_range(None, "a😀かな", Some(1..3), window, cx);
            assert_eq!(
                this.selected_text_range(false, window, cx).map(|s| s.range),
                Some(1..3)
            );
            assert_eq!(this.marked_text_range(window, cx), Some(0..5));
            let mut adjusted = None;
            assert_eq!(
                this.text_for_range(1..3, &mut adjusted, window, cx)
                    .as_deref(),
                Some("😀")
            );
            assert_eq!(adjusted, Some(1..3));
            this.set_selected_text_range(3..4, window, cx);
            assert_eq!(
                this.selected_text_range(false, window, cx).map(|s| s.range),
                Some(3..4)
            );
            this.terminal.open = false;
            this.replace_text_in_range(None, "stale terminal callback", window, cx);
            assert_eq!(this.input.text, "", "terminal focus leaked into setup");
            this.focus.focus(window, cx);
            this.replace_text_in_range(None, "user@host", window, cx);
            assert_eq!(this.setup_input.text, "user@host");
            assert_eq!(
                this.terminal.input.composition.text, "a😀かな",
                "setup edited terminal composition"
            );
            this.setup.busy = true;
            assert!(!this.accepts_text_input(window, cx));
            this.replace_text_in_range(None, "blocked", window, cx);
            assert_eq!(this.setup_input.text, "user@host");
        });
    });
}

#[test]
fn mailbox_cannot_hide_a_target_switch_away_and_back() {
    let mut live = live();
    let mut input = TerminalInput::default();
    input.sync(&live, 1, None);
    input.mark("old composition", Some(1..2));
    let original = live
        .snapshot
        .as_deref()
        .cloned()
        .unwrap_or_else(|| panic!("snapshot"));
    let mut other = original.clone();
    other.revision += 1;
    other.focused_pane_id = Some("w1:p2".into());
    live.apply(ClientEvent::Snapshot(Arc::new(other.clone())));
    let mut frame = mock_peer::surface(other.revision);
    live.apply(ClientEvent::Surface(Arc::new(frame.clone())));
    other.focused_pane_id = original.focused_pane_id;
    other.revision += 1;
    frame.projection_revision = other.revision;
    live.apply(ClientEvent::Snapshot(Arc::new(other)));
    live.apply(ClientEvent::Surface(Arc::new(frame)));
    input.sync(&live, 1, None);
    assert!(
        input.composition.text.is_empty(),
        "mailbox conflated away a target change"
    );
    assert!(input.commit("late").is_none());
}

#[test]
fn popup_paint_and_candidate_use_the_same_center_and_cursor() {
    let mut surface = mock_peer::surface(7);
    let mut popup = surface.frame.clone();
    popup.width = 20;
    popup.height = 6;
    popup.cursor = Some(CursorState {
        x: 2,
        y: 3,
        visible: true,
        shape: 1,
    });
    surface.popup = Some(Box::new(ClientShellPopupSurface {
        terminal_id: "popup".into(),
        title: "test".into(),
        width: None,
        height: None,
        frame: popup,
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        pixel_width: 0,
        pixel_height: 0,
    }));
    let geometry = InputGeometry {
        margin: Default::default(),
        grid: Bounds::new(point(px(20.), px(80.)), size(px(800.), px(480.))),
        cell_width: 10.,
        cell_height: 20.,
        slide: None,
    };
    let area = geometry.area(Some(&surface));
    assert_eq!(
        area,
        Bounds::new(point(px(320.), px(260.)), size(px(200.), px(120.)))
    );
    assert_eq!(
        geometry.cursor(Some(&surface)),
        Bounds::new(point(px(340.), px(320.)), size(px(10.), px(20.)))
    );
}

fn queue_text(input: &mut TerminalInput, text: &str) -> bool {
    let event = input
        .generated(ClientPaneInputEvent::TextCommit(text.into()))
        .unwrap_or_else(|| panic!("missing destination"));
    input.queue(event)
}

#[test]
fn generated_event_rejects_each_changed_identity_at_queue() {
    let mut input = ready();
    let generated = input.commit("A").unwrap_or_else(|| panic!("event"));
    for field in ["generation", "epoch", "boot", "target"] {
        let mut changed = generated.clone();
        match field {
            "generation" => changed.destination.generation += 1,
            "epoch" => changed.destination.epoch += 1,
            "boot" => changed.destination.boot = "other-boot".into(),
            _ => changed.destination.target = InputTarget::Popup("other-popup".into()),
        }
        assert!(!input.queue(changed), "accepted stale {field}");
        assert!(input.next().is_none(), "queued stale {field}");
    }
    assert!(input.queue(generated));
    assert_eq!(
        input.next(),
        Some(ClientPaneInputEvent::TextCommit("A".into()))
    );
}

#[gpui::test]
fn target_change_between_generation_and_send_discards_commit_ctrl_and_release(
    cx: &mut TestAppContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| crate::app::Smoke::new(cx));
    view.update(cx, |this, _| {
        for kind in ["commit", "ctrl", "release"] {
            let mut first = live();
            first.keyboard_report_all = true;
            *this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = first;
            this.terminal.input = TerminalInput::default();
            this.refresh_terminal_input();
            let generated = match kind {
                "commit" => this.terminal.input.commit("A"),
                "ctrl" => this.terminal.input.key_down(&key("ctrl-c", false), true),
                _ => {
                    this.terminal.input.key_down(&key("ctrl-c", false), true);
                    this.terminal.input.key_up("c")
                }
            }
            .unwrap_or_else(|| panic!("missing {kind}"));
            // The reader publishes B between the callback's sync and send's sync.
            let mut second = live();
            let mut snapshot = second
                .snapshot
                .as_deref()
                .cloned()
                .unwrap_or_else(|| panic!("snapshot"));
            snapshot.focused_pane_id = Some("w1:p2".into());
            second.snapshot = Some(Arc::new(snapshot));
            *this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = second;
            this.send_terminal(generated);
            assert_eq!(
                this.terminal.input.destination.as_ref().map(|d| &d.target),
                Some(&InputTarget::Pane("w1:p2".into()))
            );
            assert_eq!(
                this.terminal.live.status, "Input refused: disconnected or queue full",
                "{kind} rebound to B"
            );
            assert!(this.terminal.input.next().is_none());
        }
    });
}

#[gpui::test]
fn uikit_selected_backspace_and_escape_callbacks_edit_then_cancel(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| crate::app::Smoke::new(cx));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal.open = true;
            *this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = live();
            this.terminal_focus.focus(window, cx);
            this.replace_and_mark_text_in_range(None, "かな😀変換", Some(2..4), window, cx);
            // Pinned UIKit editing.rs delete_in_handler uses the selected range.
            let selected = this
                .selected_text_range(false, window, cx)
                .unwrap_or_else(|| panic!("selection"));
            this.replace_text_in_range(Some(selected.range), "", window, cx);
            assert_eq!(this.terminal.input.composition.text, "かな変換");
            assert_eq!(this.marked_text_range(window, cx), Some(0..4));
            assert_eq!(
                this.selected_text_range(false, window, cx).map(|s| s.range),
                Some(2..2)
            );
            assert!(
                this.terminal.input.next().is_none(),
                "Backspace committed composition"
            );
            this.replace_text_in_range(Some(1..2), "名", window, cx);
            assert_eq!(this.terminal.input.composition.text, "か名変換");
            assert_eq!(this.marked_text_range(window, cx), Some(0..4));
            // Plain Esc goes UIKit-first. control_input cancels via this callback,
            // returns false and never dispatches a GPUI KeyDown for that Esc.
            let marked = this
                .marked_text_range(window, cx)
                .unwrap_or_else(|| panic!("marked"));
            this.replace_text_in_range(Some(marked), "", window, cx);
            assert!(this.terminal.input.composition.text.is_empty());
            assert_eq!(this.marked_text_range(window, cx), None);
            assert!(
                this.terminal.input.next().is_none(),
                "composition Esc leaked to terminal"
            );
        });
    });
}

#[test]
fn uikit_unmark_commits_remaining_composition_once_after_partial_edit() {
    let mut input = ready();
    input.mark("かな😀変換", Some(2..4));
    assert!(input.replace(Some(2..4), "").is_none());
    assert_eq!(input.composition.text, "かな変換");
    // editing.rs::unmark_text reads the whole marked range and replaces it.
    let marked = input.composition.marked.clone();
    let text = input.composition.text.clone();
    let commit = input
        .replace(marked, &text)
        .unwrap_or_else(|| panic!("commit"));
    assert_eq!(
        commit.event,
        ClientPaneInputEvent::TextCommit("かな変換".into())
    );
    assert!(input.composition.marked.is_none());
    assert!(input.composition.text.is_empty());
}

fn drops(input: &TerminalInput) -> Vec<String> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(8);
    let observation = crate::observation::Observation::injected(sender);
    input.report_drop(&observation);
    input.report_drop(&observation);
    receiver
        .try_iter()
        .map(|value| {
            format!(
                "{}:{}",
                value["kind"].as_str().unwrap_or("?"),
                value["reason"].as_str().unwrap_or("?")
            )
        })
        .collect()
}

#[test]
fn text_without_a_destination_records_each_reason_once() {
    let mut disconnected = live();
    disconnected.connected = false;
    let mut state = TerminalInput::default();
    state.sync(&disconnected, 1, None);
    assert_eq!(drops(&state), ["input-dropped:not-connected"]);

    let mut empty = Live::default();
    empty.connected = true;
    let mut state = TerminalInput::default();
    state.sync(&empty, 1, None);
    assert_eq!(drops(&state), ["input-dropped:no-destination"]);

    let mut incoherent = live();
    let mut frame = mock_peer::surface(7);
    frame.projection_revision = 9;
    incoherent.surface = Some(Arc::new(frame));
    let mut state = TerminalInput::default();
    state.sync(&incoherent, 1, None);
    assert_eq!(drops(&state), ["input-dropped:incoherent"]);
}

/// SH1-420: a frame is pending only while a live connection names a
/// focused pane whose matching surface has not arrived.
#[test]
fn a_frame_is_pending_only_on_a_live_connection_with_a_focused_pane() {
    let mut incoherent = live();
    let mut frame = mock_peer::surface(7);
    frame.projection_revision = 9;
    incoherent.surface = Some(Arc::new(frame));
    assert!(frame_pending(&incoherent), "incoherent pair");
    let mut other_boot = live();
    if let Some(snapshot) = other_boot.snapshot.as_mut() {
        Arc::make_mut(snapshot).boot_id = "sh1-420-other-boot".into();
    }
    assert!(frame_pending(&other_boot), "boot mismatch");
    // Each case is its own Live: clones share the version mismatch cell.
    let missing = || {
        let mut missing = live();
        missing.surface = None;
        missing
    };
    assert!(frame_pending(&missing()), "no surface yet");

    assert!(
        !frame_pending(&live()),
        "a coherent pair has its destination"
    );
    let mut disconnected = missing();
    disconnected.connected = false;
    assert!(!frame_pending(&disconnected), "disconnected");
    let mismatch = missing();
    let _ = mismatch
        .version_mismatch
        .set(sheprd_client::VersionMismatch::DaemonOutdated {
            server_version: None,
        });
    assert!(!frame_pending(&mismatch), "version mismatch");
    let mut empty = Live::default();
    empty.connected = true;
    assert!(!frame_pending(&empty), "no snapshot (Herdr 2 with no tabs)");
    let mut unfocused = missing();
    if let Some(snapshot) = unfocused.snapshot.as_mut() {
        Arc::make_mut(snapshot).focused_pane_id = None;
    }
    assert!(!frame_pending(&unfocused), "no focused pane");
}

#[test]
fn a_fenced_input_records_fenced_and_a_ready_input_records_nothing() {
    let mut state = marked();
    state.discard();
    assert!(state.requires_gesture());
    assert_eq!(drops(&state), ["input-dropped:fenced"]);
    assert!(drops(&ready()).is_empty());
}

#[test]
fn a_reason_is_reported_again_after_the_destination_returned() {
    let mut disconnected = live();
    disconnected.connected = false;
    let mut state = TerminalInput::default();
    state.sync(&disconnected, 1, None);
    assert_eq!(drops(&state), ["input-dropped:not-connected"]);
    state.sync(&live(), 1, None);
    assert!(drops(&state).is_empty());
    state.sync(&disconnected, 1, None);
    assert_eq!(drops(&state), ["input-dropped:not-connected"]);
}
#[test]
fn p13_barrier_gate_waits_for_held_input_and_the_matching_surface() {
    let mut input = ready();
    assert!(input.flushed(), "nothing held at the current size");
    let resized = || ConnectOptions {
        surface_size: ClientSurfaceSize { cols: 60, rows: 15 },
        ..Default::default()
    };
    input.sync(&live(), 1, Some(resized()));
    assert!(!input.flushed(), "surface not yet at the requested size");
    assert!(queue_text(&mut input, "held"));
    assert!(
        input.next().is_none(),
        "the size-mismatch hold is unchanged"
    );
    assert!(!input.flushed());
    input.sync(&live(), 1, None);
    assert!(!input.flushed(), "size matches but input is still held");
    assert_eq!(
        input.next(),
        Some(ClientPaneInputEvent::TextCommit("held".into()))
    );
    assert!(input.flushed(), "held input left through next");
    input.sync(&live(), 1, Some(resized()));
    assert!(!input.flushed(), "empty but resized again");
}
#[test]
fn retirement_revision_survives_detach_and_rejects_stale_or_exhausted_receipt() {
    let mut input = marked();
    input.discard();
    let first = input.retirement_revision();
    input.detach();
    input.detach();
    assert!(input.requires_gesture(), "a real discard survives detach");
    // Each detach invalidates an earlier owner ticket (P13 compares it too).
    assert!(!input.acknowledge_retirement(first));
    let detached = input.retirement_revision();
    input.reject_mark("new native mark");
    assert!(!input.acknowledge_retirement(detached));
    assert!(input.requires_gesture());
    assert!(input.acknowledge_retirement(input.retirement_revision()));
    assert!(!input.requires_gesture());
    input.retirement_revision = u64::MAX;
    input.reject_mark("exhausted");
    assert!(!input.acknowledge_retirement(u64::MAX));
    assert!(input.requires_gesture());
}
/// Issue #138: the native search panel's restore releases a discard fence
/// only with the revision read right after the open's detach.
#[test]
fn release_after_native_search_needs_the_revision_at_open() {
    let mut input = marked();
    input.detach();
    let at_open = input.retirement_revision();
    assert!(
        input.requires_gesture(),
        "fixture: the open discarded a composition"
    );
    assert!(input.release_after_native_search(at_open));
    assert!(
        !input.requires_gesture(),
        "a matching revision kept the fence"
    );

    let mut input = marked();
    input.detach();
    let at_open = input.retirement_revision();
    input.detach();
    assert!(!input.release_after_native_search(at_open));
    assert!(
        input.requires_gesture(),
        "a detach since the open released the fence"
    );

    let mut input = marked();
    input.detach();
    input.retirement_revision = u64::MAX;
    assert!(!input.release_after_native_search(u64::MAX));
    assert!(input.requires_gesture());
}
/// #270: a field that closed under the user holds keys and text until a
/// terminal tap. A native retirement receipt, a detach and a resync to a new
/// connection keep it; only `fresh_gesture` ends it.
#[test]
fn tap_hold_ends_only_with_a_gesture() {
    let mut input = ready();
    input.hold_until_tap("This space was closed.");
    assert_eq!(input.held_until_tap(), Some("This space was closed."));
    assert!(input.commit("c").is_none(), "text passed the hold");
    assert!(input.key_down(&key("d", false), false).is_none());
    input.mark("に", None);
    assert!(
        input.composition.marked.is_none(),
        "composed under the hold"
    );
    let revision = input.retirement_revision();
    input.acknowledge_retirement(revision);
    input.detach();
    input.sync(&live(), 2, None);
    assert!(
        input.commit("c").is_none(),
        "retirement, a detach or a resync ended the hold"
    );
    input.fresh_gesture();
    assert_eq!(input.held_until_tap(), None);
    assert!(input.commit("z").is_some(), "the tap did not end the hold");
}

/// D1: Ctrl-C and Ctrl-D mean interrupt and end of input, never an edit of
/// marked text, so they end the composition and reach the terminal. The
/// discarded text stays fenced until the native client is retired; the next
/// character after that arrives.
#[test]
fn ctrl_c_and_ctrl_d_during_composition_discard_and_send() {
    for (name, letter) in [("ctrl-c", 'c'), ("ctrl-d", 'd')] {
        let mut input = marked();
        let sent = input
            .key_down(&key(name, false), false)
            .map(|input| input.event);
        assert_eq!(
            sent,
            Some(expected_key(
                ClientKeyCode::Char(letter),
                CONTROL,
                ClientKeyKind::Press,
                false
            )),
            "{name}"
        );
        assert!(input.composition.text.is_empty(), "{name} kept the text");
        assert!(input.composition.marked.is_none(), "{name} kept the mark");
        assert!(input.commit("a😀かな").is_none(), "{name}: a late commit");
        assert!(input.acknowledge_retirement(input.retirement_revision()));
        assert!(input.commit("z").is_some(), "{name}: the next character");
    }
}
