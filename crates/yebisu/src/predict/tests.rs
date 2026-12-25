//! The predictor against hand-made `Live` states, without a window.
use super::test_frames::{page, row, surface, write};
use super::*;
use crate::terminal_input::destination;
use sheprd_client::{ClientEvent, protocol::*};
use std::sync::Arc;

const COLS: u16 = 40;
const ROWS: u16 = 6;
const MS: Duration = Duration::from_millis(1);

/// One view: its live state, its predictor and a clock the test moves.
pub(super) struct View {
    pub(super) live: Live,
    pub(super) predictor: Predictor,
    now: Instant,
    revision: u64,
    generation: u64,
    retirement: u64,
    herdr1: bool,
    blocked: bool,
}

impl View {
    fn new() -> Self {
        let mut live = Live::default();
        let snapshot: ClientShellSnapshot = serde_json::from_str(crate::mock_peer::SNAPSHOT)
            .unwrap_or_else(|e| panic!("fixture: {e}"));
        live.connected = true;
        live.apply(ClientEvent::Snapshot(Arc::new(ClientShellSnapshot {
            revision: 7,
            ..snapshot
        })));
        Self {
            live,
            predictor: Predictor::default(),
            now: Instant::now(),
            revision: 1,
            generation: 1,
            retirement: 0,
            herdr1: false,
            blocked: false,
        }
    }
    fn sync(&mut self) -> bool {
        self.predictor.sync(
            &self.live,
            self.generation,
            self.retirement,
            self.herdr1,
            self.blocked,
            self.now,
        )
    }
    fn wait(&mut self, time: Duration) -> &mut Self {
        self.now += time;
        self.sync();
        self
    }
    fn show_surface(&mut self, surface: PaneSurfaceFrame) -> &mut Self {
        self.live.surface = Some(Arc::new(surface));
        self.sync();
        self
    }
    fn show(&mut self, rows: &[&str], caret: (u16, u16)) -> &mut Self {
        self.revision += 1;
        self.show_surface(surface(page(COLS, ROWS, rows, caret), self.revision))
    }
    fn destination(&self) -> Destination {
        destination(&self.live, self.generation).unwrap_or_else(|| panic!("a destination"))
    }
    fn send(&mut self, event: &ClientPaneInputEvent) -> bool {
        let to = self.destination();
        self.predictor.sent(&to, key(event).as_ref(), self.now)
    }
    fn text(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.send(&ClientPaneInputEvent::TextCommit(c.to_string()));
        }
        self
    }
    fn drawn(&mut self) -> Arc<PaneSurfaceFrame> {
        self.predictor
            .drawn(self.live.surface.as_ref())
            .unwrap_or_else(|| panic!("a frame"))
    }
    fn row(&mut self, y: u16) -> String {
        row(&self.drawn().frame, y)
    }
    fn caret(&mut self) -> Option<(u16, u16)> {
        let cursor = self.drawn().frame.cursor.clone();
        cursor.map(|cursor| (cursor.x, cursor.y))
    }
    /// The confirmed frame is drawn as it is, not a copy of it.
    fn plain(&mut self) -> bool {
        let drawn = self.drawn();
        self.live
            .surface
            .as_ref()
            .is_some_and(|live| Arc::ptr_eq(live, &drawn))
    }
}

/// A view whose line `$ x` was seen echoing.
fn echoing() -> View {
    echoed(View::new())
}

fn echoed(mut view: View) -> View {
    view.show(&["$ "], (2, 0)).wait(100 * MS).text("x");
    assert!(view.plain(), "nothing is drawn before an echo is proven");
    view.wait(20 * MS).show(&["$ x"], (3, 0));
    assert!(view.plain());
    view
}

fn enter() -> ClientPaneInputEvent {
    ClientPaneInputEvent::Key {
        code: ClientKeyCode::Enter,
        modifiers: 0,
        kind: ClientKeyKind::Press,
        repeat_count: 1,
        shifted_codepoint: None,
        generated_text: None,
        tracks_release: false,
        physical_key_id: None,
        windows_record: None,
    }
}

#[test]
fn a_typed_key_is_drawn_before_any_frame_and_live_stays_as_it_was() {
    let mut view = echoing();
    let before = view.live.surface.clone();
    view.text("ls");
    assert_eq!(view.row(0), "$ xls");
    assert_eq!(view.caret(), Some((5, 0)));
    assert_eq!(view.live.surface, before, "the confirmed frame was changed");
    let drawn = view.drawn();
    let live = before.unwrap_or_else(|| panic!("a frame"));
    assert_eq!(
        (
            &drawn.boot_id,
            drawn.projection_revision,
            drawn.surface_revision
        ),
        (
            &live.boot_id,
            live.projection_revision,
            live.surface_revision
        ),
        "a composed frame keeps the identity of the frame under it"
    );
}

#[test]
fn a_confirmed_frame_is_drawn_as_it_is() {
    let mut view = echoing();
    view.text("ls").wait(30 * MS).show(&["$ xl"], (4, 0));
    assert_eq!(view.row(0), "$ xls", "the last key is still guessed");
    view.show(&["$ xls"], (5, 0));
    assert!(view.plain(), "the final screen is the server's own frame");
    let tally = view.predictor.unreported();
    assert_eq!((tally.shown, tally.confirmed, tally.corrected), (2, 2, 0));
}

#[test]
fn a_wrong_guess_goes_with_the_frame_that_disproves_it() {
    let mut view = echoing();
    view.text("a").wait(30 * MS).show(&["$ xb"], (4, 0));
    assert!(view.plain());
    assert_eq!(view.row(0), "$ xb");
}

#[test]
fn a_password_prompt_draws_nothing() {
    let mut view = echoing();
    view.text("s");
    view.send(&enter());
    view.wait(30 * MS).show(&["$ xs", "Password: "], (10, 1));
    for c in "hunter2".chars() {
        view.text(&c.to_string());
        assert!(view.plain(), "a character of the password was drawn");
        view.wait(120 * MS);
        assert!(view.plain());
    }
}

/// Every change of where keys go ends every guess, and none comes back.
#[test]
fn a_new_destination_drops_every_guess() {
    type Change = fn(&mut View);
    let changes: [(&str, Change); 5] = [
        ("epoch", |view| view.live.input_epoch += 1),
        ("generation", |view| view.generation += 1),
        ("detach", |view| view.retirement += 1),
        ("blocked", |view| view.blocked = true),
        ("disconnect", |view| view.live.connected = false),
    ];
    for (name, change) in changes {
        let mut view = echoing();
        view.text("ls");
        assert!(!view.plain(), "{name}: precondition");
        change(&mut view);
        view.sync();
        assert!(view.plain(), "{name}: a guess outlived its destination");
        assert_eq!(
            view.predictor.waiting.len(),
            usize::from(name == "epoch" || name == "detach"),
            "{name}: only a barrier may wait, and only for the same terminal"
        );
        view.wait(1000 * MS);
        assert!(view.plain(), "{name}: a guess came back");
    }
}

#[test]
fn a_size_change_drops_every_guess() {
    let mut view = echoing();
    view.text("ls");
    view.revision += 1;
    let next = surface(page(COLS + 1, ROWS, &["$ x"], (3, 0)), view.revision);
    view.show_surface(next);
    assert!(view.plain());
}

/// The boot and the pane are part of the destination, so a frame of another
/// one is never drawn over with this one's keys.
#[test]
fn keys_for_another_terminal_are_never_drawn_on_this_one() {
    let mut view = echoing();
    let here = view.destination();
    let text = Some(Key::Text("q".into()));
    for other in [
        Destination {
            boot: "boot-v2".into(),
            ..here.clone()
        },
        Destination {
            target: InputTarget::Pane("w9:p9".into()),
            ..here.clone()
        },
        Destination {
            target: InputTarget::Popup("w1:p1".into()),
            ..here.clone()
        },
        Destination {
            epoch: here.epoch + 1,
            ..here.clone()
        },
        Destination {
            generation: here.generation + 1,
            ..here
        },
    ] {
        let shown = view.predictor.sent(&other, text.as_ref(), view.now);
        assert!(!shown && view.plain(), "{other:?}");
    }
    let tally = view.predictor.unreported();
    assert_eq!(
        (tally.keys, tally.held_back, tally.unguessed),
        (6, 1, 5),
        "they are counted"
    );
}

/// Keys that left while the view showed its scrollback change the line: the
/// first guess after it waits for their effect. The line keeps its trust only
/// where the server says that a line editor still reads.
#[test]
fn a_key_sent_unseen_holds_guesses_until_it_shows() {
    let mut view = View::new();
    view.live.typing.bracketed_paste = Some(true);
    view.live.typing.alternate_screen = Some(false);
    let mut view = echoed(view);
    view.blocked = true;
    view.sync();
    view.text("a");
    view.blocked = false;
    view.sync();
    view.text("b");
    assert!(view.plain(), "drawn at the place of the key before it");
    view.wait(30 * MS).show(&["$ xab"], (5, 0));
    view.text("c");
    assert!(view.plain(), "what was sent unseen may be a command");
    view.wait(30 * MS).show(&["$ xabc"], (6, 0));
    view.text("d");
    assert_eq!(view.row(0), "$ xabcd");
}

#[test]
fn a_barrier_holds_guesses_and_counts_no_keystroke() {
    let mut view = echoing();
    let to = view.destination();
    view.predictor.barrier(&to, view.now);
    view.text("a");
    assert!(view.plain(), "the paste before it has an unknown length");
    let tally = view.predictor.unreported();
    assert_eq!(
        (tally.keys, tally.held_back, tally.unguessed),
        (2, 1, 1),
        "x and a, no barrier"
    );
}

#[test]
fn a_scrolled_back_pane_gets_no_guess() {
    let mut view = echoing();
    view.text("l");
    assert!(!view.plain());
    let mut scrolled = view
        .live
        .surface
        .as_deref()
        .cloned()
        .unwrap_or_else(|| panic!("a frame"));
    let mut panes = crate::mock_peer::split::panes(COLS, ROWS, [false, false], false);
    panes[0].inner_rect = SurfaceRect {
        x: 0,
        y: 0,
        width: COLS,
        height: ROWS,
    };
    panes[0].scroll = Some(PaneSurfaceScrollMetrics {
        offset_from_bottom: 3,
        max_offset_from_bottom: 9,
        viewport_rows: u64::from(ROWS),
    });
    panes.truncate(1);
    scrolled.panes = panes;
    view.show_surface(scrolled);
    assert!(view.plain());
    view.text("s");
    assert!(view.plain());
}

/// Two panes in one frame: the engine reads and writes the focused pane's
/// cells only, in frame coordinates that start at that pane.
#[test]
fn a_guess_stays_inside_the_focused_pane() {
    let mut view = View::new();
    let mut frames = 1;
    let mut split = |typed: &str| {
        frames += 1;
        let mut frame = page(COLS, ROWS, &[], (0, 0));
        let mut panes = crate::mock_peer::split::panes(COLS, ROWS, [true, true], false);
        // The focused pane of the fixture is the first; put it on the right.
        panes[0].focused = false;
        panes[1].focused = true;
        let ids = (panes[0].pane_id.clone(), panes[1].pane_id.clone());
        (panes[1].pane_id, panes[0].pane_id) = ids;
        let rect = panes[1].inner_rect;
        write(&mut frame, (1, 1), "$ x left pane");
        write(&mut frame, (rect.x, rect.y), &format!("$ {typed}"));
        let typed = u16::try_from(typed.len()).unwrap_or(0);
        frame.cursor = Some(CursorState {
            x: rect.x + 2 + typed,
            y: rect.y,
            visible: true,
            shape: 1,
        });
        let mut surface = surface(frame, frames);
        surface.panes = panes;
        (surface, rect)
    };
    let (first, rect) = split("");
    view.show_surface(first).wait(50 * MS).text("x");
    let (second, _) = split("x");
    view.wait(20 * MS).show_surface(second);
    // As many as the pane has room for, and more.
    view.text(&"y".repeat(usize::from(rect.width) + 5));
    let drawn = view.drawn();
    let live = view
        .live
        .surface
        .clone()
        .unwrap_or_else(|| panic!("a frame"));
    let mut changed = 0;
    for (at, (now, then)) in drawn.frame.cells.iter().zip(&live.frame.cells).enumerate() {
        let (x, y) = (at % usize::from(COLS), at / usize::from(COLS));
        if now != then {
            changed += 1;
            assert!(
                crate::terminal::in_rect(rect, x as u16, y as u16),
                "({x}, {y}) is outside the focused pane"
            );
        }
    }
    assert!(changed > 0, "something was drawn");
    let cursor = drawn
        .frame
        .cursor
        .clone()
        .unwrap_or_else(|| panic!("a cursor"));
    assert!(crate::terminal::in_rect(rect, cursor.x, cursor.y));
}

#[test]
fn a_popup_is_guessed_in_its_own_frame() {
    let mut view = View::new();
    let mut frames = 1;
    let mut popup = |rows: &[&str], caret| {
        frames += 1;
        let mut surface = surface(page(COLS, ROWS, &["$ under it"], (2, 0)), frames);
        surface.popup = Some(Box::new(ClientShellPopupSurface {
            terminal_id: "popup-1".into(),
            title: String::new(),
            width: None,
            height: None,
            frame: page(20, 3, rows, caret),
            mouse_reporting: false,
            sgr_pixel_mouse: false,
            pixel_width: 0,
            pixel_height: 0,
        }));
        surface
    };
    let (empty, one) = (popup(&["$ "], (2, 0)), popup(&["$ x"], (3, 0)));
    view.show_surface(empty).wait(50 * MS).text("x");
    view.wait(20 * MS).show_surface(one);
    view.text("y");
    let drawn = view.drawn();
    let popup = drawn.popup.as_ref().unwrap_or_else(|| panic!("the popup"));
    assert_eq!(row(&popup.frame, 0), "$ xy");
    assert_eq!(
        popup.frame.cursor.as_ref().map(|c| (c.x, c.y)),
        Some((4, 0))
    );
    assert_eq!(row(&drawn.frame, 0), "$ under it");
}

#[test]
fn characters_are_marked_only_after_they_waited() {
    let mut view = echoing();
    view.text("ls");
    assert!(
        view.predictor.marks(view.now).is_empty(),
        "a fast answer shows no mark"
    );
    let due = view.predictor.next_change(view.now);
    assert!(due.is_some_and(|due| due <= MARK_AFTER), "{due:?}");
    view.wait(MARK_AFTER);
    let marks = view.predictor.marks(view.now);
    let cells: Vec<_> = marks
        .iter()
        .map(|mark| (mark.row, mark.columns.clone()))
        .collect();
    assert_eq!(cells, [(0, 3..4), (0, 4..5)]);
    assert!(marks.iter().all(|mark| mark.tint == Tint::Unconfirmed));
    // The next key joins them at once: no change of look while it waits.
    view.text("a");
    assert_eq!(view.predictor.marks(view.now).len(), 3);
    view.show(&["$ xlsa"], (6, 0));
    assert!(view.predictor.marks(view.now).is_empty());
}

#[test]
fn a_stall_is_told_with_its_length_and_the_number_of_keystrokes() {
    let mut view = echoing();
    view.text("ls");
    assert_eq!(view.predictor.unconfirmed(view.now), None);
    view.wait(1499 * MS);
    assert_eq!(view.predictor.unconfirmed(view.now), None);
    view.wait(MS);
    let stall = Unconfirmed {
        keys: Some(2),
        waited: STALE_AFTER,
    };
    assert_eq!(view.predictor.unconfirmed(view.now), Some(stall));
    assert_eq!(
        view.predictor.next_change(view.now),
        Some(500 * MS),
        "the next second"
    );
    view.show(&["$ xls"], (5, 0));
    assert_eq!(view.predictor.unconfirmed(view.now), None);
}

/// A key the program ignores sends no frame: that is not a silent server.
#[test]
fn an_ignored_key_is_no_stall_unless_the_server_did_not_get_it() {
    let mut view = View::new();
    view.show(&["name: "], (6, 0)).text("q").wait(10_000 * MS);
    assert_eq!(view.predictor.unconfirmed(view.now), None);
    // A connection that counts what it received can tell, but not how much
    // was typed where typing does not show.
    view.predictor.receipt(0, Duration::ZERO);
    let told = view.predictor.unconfirmed(view.now);
    assert_eq!(told.map(|told| told.keys), Some(None));
    view.predictor.receipt(1, Duration::ZERO);
    assert_eq!(view.predictor.unconfirmed(view.now), None);
}

#[test]
fn a_receipt_names_the_keys_behind_it() {
    let mut view = echoing();
    // One command of this connection carried `x`; a key release types nothing
    // but is a command too.
    let to = view.destination();
    view.predictor.sent(&to, None, view.now);
    view.text("ab");
    assert_eq!(view.predictor.numbers, [(3, 2), (4, 3)]);
    view.predictor.receipt(3, Duration::ZERO);
    assert_eq!(view.predictor.numbers, [(4, 3)]);
}

/// Herdr 2 tells how many commands it has had though no frame comes, as
/// under a prompt that does not echo.
#[test]
fn a_receipt_without_a_frame_is_heard() {
    let mut view = View::new();
    view.show(&["Password: "], (10, 0)).text("ab");
    assert_eq!(view.predictor.numbers, [(1, 1), (2, 2)]);
    view.wait(10_000 * MS);
    assert_eq!(
        view.predictor.unconfirmed(view.now),
        None,
        "no receipts yet"
    );
    view.live.received = 1;
    view.wait(MS);
    assert_eq!(view.predictor.numbers, [(2, 2)]);
    let told = view.predictor.unconfirmed(view.now);
    assert_eq!(told.map(|told| told.keys), Some(None), "one is on its way");
    view.live.received = 2;
    view.wait(MS);
    assert_eq!(view.predictor.numbers, []);
    assert_eq!(view.predictor.unconfirmed(view.now), None);
}

/// Nobody typed a turn of the wheel, and no receipt answers it alone: it is
/// no stall at the next key, and until then nothing has to be drawn for it.
#[test]
fn a_wheel_turn_long_ago_is_no_stall_at_the_next_key() {
    let mut view = echoing();
    view.live.received = 1;
    view.wait(MS);
    view.predictor.barrier(&view.destination(), view.now);
    view.wait(100 * MS);
    let (now, idle) = (view.now, 30_000 * MS);
    assert_eq!(view.predictor.next_change(now), None, "an idle wakeup");
    view.wait(idle).text("a");
    assert_eq!(view.predictor.unconfirmed(view.now), None);
    // The next key's own wait is still told.
    view.wait(2_000 * MS);
    let told = view.predictor.unconfirmed(view.now);
    assert_eq!(told.map(|told| told.waited), Some(2_000 * MS));
}

/// The server names a program later than the program draws, often without a
/// new screen: what is drawn has to go at that moment, not with the next one.
#[test]
fn a_secret_asker_named_without_a_frame_silences_the_guess() {
    let mut view = View::new();
    view.live.typing.bracketed_paste = Some(true);
    view.live.typing.alternate_screen = Some(false);
    view.live.typing.program = Some("bash".into());
    // The server says that a line editor reads, so the first letter shows.
    view.show(&["$ "], (2, 0)).wait(100 * MS).text("ab");
    assert!(!view.plain(), "a guess stands on the line");
    view.live.typing.program = Some("sudo".into());
    view.live.typing.bracketed_paste = Some(false);
    assert!(view.sync(), "the hint alone changes what is drawn");
    assert!(view.plain(), "nothing is guessed for a program that asks");
    assert!(!view.sync(), "the same hint is told once");
}

#[test]
fn a_herdr_2_hint_is_the_focused_panes() {
    let mut live = View::new().live;
    let target = InputTarget::Pane("p".into());
    assert_eq!(hint(&live, &target, false), (Hint::default(), None));
    live.typing = crate::live::TypingHint {
        program: Some("zsh".into()),
        bracketed_paste: Some(true),
        alternate_screen: Some(false),
    };
    live.received = 4;
    let told = Hint {
        program: Some("zsh"),
        bracketed_paste: Some(true),
        alternate_screen: Some(false),
    };
    assert_eq!(hint(&live, &target, false), (told, Some(4)));
    let popup = InputTarget::Popup("p".into());
    assert_eq!(hint(&live, &popup, false), (Hint::default(), None));
}

/// Herdr 1 sends reverse video as exchanged colours and hides the cursor
/// under it (Claude Code): the drawn caret moves, no cursor appears, and the
/// hidden one, which places the IME, moves along.
#[test]
fn a_drawn_caret_moves_with_the_hidden_cursor() {
    for herdr1 in [true, false] {
        let mut view = View::new();
        view.herdr1 = herdr1;
        let frame = |text: &str, revision| {
            let mut frame = page(COLS, ROWS, &[text], (0, 0));
            let caret = text.chars().count();
            if herdr1 {
                frame.cells[caret].fg = 0x0200_0000;
                frame.cells[caret].bg = 0x02ff_ffff;
            } else {
                frame.cells[caret].modifier = crate::terminal::REVERSED;
            }
            frame.cursor = Some(CursorState {
                x: caret as u16,
                y: 0,
                visible: false,
                shape: 0,
            });
            surface(frame, revision)
        };
        view.show_surface(frame("❯ ", 2)).wait(50 * MS).text("x");
        view.wait(20 * MS).show_surface(frame("❯ x", 3));
        view.text("y");
        let drawn = view.drawn();
        assert_eq!(row(&drawn.frame, 0), "❯ xy", "herdr1={herdr1}");
        let cursor = drawn
            .frame
            .cursor
            .clone()
            .unwrap_or_else(|| panic!("a cursor"));
        assert_eq!((cursor.x, cursor.y, cursor.visible), (4, 0, false));
        let theme = crate::theme::Theme::default();
        let look = |x: usize| crate::terminal::cell_colors(&drawn.frame.cells[x], &theme);
        assert_eq!(
            look(3),
            look(2),
            "the old caret cell looks like its neighbour"
        );
        assert_eq!(look(4).1, if herdr1 { 0xff_ffff } else { theme.foreground });
        assert_eq!(look(5).1, theme.background);
    }
}

/// Claude Code 2.0 parks the hidden cursor below its box: the IME, which
/// follows that cursor, stays in one place while the box is typed into.
#[test]
fn a_cursor_parked_away_from_the_drawn_caret_does_not_jump() {
    let rule = "─".repeat(usize::from(COLS));
    let mut view = View::new();
    let frame = |text: &str, revision| {
        let mut frame = page(COLS, ROWS, &[&rule, text, &rule], (0, 3));
        let caret = usize::from(COLS) + text.chars().count();
        frame.cells[caret].modifier = crate::terminal::REVERSED;
        frame.cursor = Some(CursorState {
            x: 0,
            y: 3,
            visible: false,
            shape: 0,
        });
        surface(frame, revision)
    };
    view.show_surface(frame("> ", 2)).wait(50 * MS).text("x");
    let mut guessed = 0;
    let mut text = String::from("> x");
    for (revision, next) in (3..).zip(["a", "b", "c"]) {
        view.wait(20 * MS).show_surface(frame(&text, revision));
        assert_eq!(view.caret(), Some((0, 3)), "confirmed");
        view.text(next);
        text.push_str(next);
        guessed += usize::from(view.row(1) == text);
        assert_eq!(view.caret(), Some((0, 3)), "guessed");
    }
    assert!(guessed > 0, "the box was never guessed in");
}

#[test]
fn nothing_typed_is_in_the_debug_output_of_what_the_view_keeps() {
    let mut view = echoing();
    view.text("secretword");
    let tally = view.predictor.unreported();
    let told = format!(
        "{:?} {tally:?} {:?}",
        view.predictor.waiting,
        view.predictor.marks(view.now + MARK_AFTER),
    );
    assert!(!told.contains("secret"));
}
