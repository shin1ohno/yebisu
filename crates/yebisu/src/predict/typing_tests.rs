//! Predicted echo in a drawn window: typed through the callbacks UIKit uses,
//! sent to a private Herdr 1 peer that never answers, and shown by GPUI.
use super::super::test_frames::{page, row, surface, write};
use super::*;
use gpui::{
    Bounds, Entity, EntityInputHandler, Pixels, ScaledPixels, TestAppContext, VisualTestContext,
    px, rgba, size,
};
use sheprd_client::{
    ClientEvent,
    protocol::{ClientMessage, ClientPaneInputEvent, FrameData, PaneSurfacePane},
};
use std::{ops::Range, sync::mpsc::Receiver};

const MS: Duration = Duration::from_millis(1);

/// The same place, but for snapping to whole pixels.
fn near(a: ScaledPixels, b: ScaledPixels) -> bool {
    (a.as_f32() - b.as_f32()).abs() < 1.
}

struct Desk<'a> {
    view: Entity<Smoke>,
    cx: &'a mut VisualTestContext,
    wire: Receiver<ClientMessage>,
    revision: u64,
    /// The one pane of the next frames, if they list it.
    pane: Option<PaneSurfacePane>,
}

impl<'a> Desk<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1200.), px(1000.)));
        let (client, wire) =
            crate::mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
        view.update(cx, |this, _| {
            this.typing.clock = Some(Instant::now());
            this.select_host("sandbox");
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            if view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                this.terminal.live.surface.is_some() && this.terminal.size.is_some()
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "terminal frame timeout");
            std::thread::sleep(5 * MS);
        }
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
        });
        cx.run_until_parked();
        Self {
            view,
            cx,
            wire,
            revision: 100,
            pane: None,
        }
    }

    /// A desk whose line `$ x` was seen echoing.
    fn echoing(cx: &'a mut TestAppContext) -> Self {
        let mut desk = Self::new(cx);
        desk.show(&["$ "], (2, 0));
        desk.wait(100 * MS);
        desk.text("x");
        assert!(desk.plain(), "nothing is drawn before an echo is proven");
        desk.wait(20 * MS);
        desk.show(&["$ x"], (3, 0));
        assert!(desk.plain());
        desk
    }

    fn with<R>(&mut self, act: impl FnOnce(&mut Smoke, &mut Context<Smoke>) -> R) -> R {
        self.view.update(self.cx, act)
    }

    fn page(&mut self, rows: &[&str], caret: (u16, u16)) -> FrameData {
        let size = self.with(|this, _| this.terminal.size);
        let size = size.unwrap_or_else(|| panic!("a size")).surface_size;
        page(size.cols, size.rows, rows, caret)
    }

    /// The server's next frame, through the reader's mailbox.
    fn show(&mut self, rows: &[&str], caret: (u16, u16)) {
        let frame = self.page(rows, caret);
        self.show_frame(frame);
    }

    fn show_frame(&mut self, frame: FrameData) {
        self.revision += 1;
        let mut next = surface(frame, self.revision);
        next.panes.extend(self.pane.clone());
        self.with(|this, cx| {
            this.terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .apply(ClientEvent::Surface(Arc::new(next)));
            this.poll_terminal(cx);
        });
        self.cx.run_until_parked();
    }

    fn wait(&mut self, time: Duration) {
        self.with(|this, cx| {
            this.typing.clock = this.typing.clock.map(|clock| clock + time);
            this.sync_prediction();
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    /// UIKit's `insertText:`.
    fn insert(&mut self, text: &str) {
        self.insert_then(text, |_, _, _| ());
    }

    /// The same, and `act` before the draw that follows it.
    fn insert_then<R>(
        &mut self,
        text: &str,
        act: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut Context<Smoke>) -> R,
    ) -> R {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.replace_text_in_range(None, text, window, cx);
                act(this, window, cx)
            })
        })
    }

    fn text(&mut self, text: &str) {
        for c in text.chars() {
            self.insert(&c.to_string());
        }
        self.cx.run_until_parked();
    }

    /// UIKit's `setMarkedText:`.
    fn mark(&mut self, text: &str) {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
        });
    }

    fn rect(&mut self, range: Range<usize>) -> Bounds<Pixels> {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.bounds_for_range(range, Bounds::default(), window, cx)
                    .unwrap_or_else(|| panic!("a caret rectangle"))
            })
        })
    }

    /// Cell `(x, y)` where the confirmed frame is drawn.
    fn cell(&mut self, x: u16, y: u16) -> Bounds<Pixels> {
        self.with(|this, _| {
            let live = this.terminal.live.surface.as_ref();
            live.and_then(|live| this.terminal.geometry.cell_bounds(live, (x, y)))
                .unwrap_or_else(|| panic!("a cell"))
        })
    }

    /// Where the last frame painted the cursor block.
    fn painted_carets(&mut self) -> Vec<Bounds<ScaledPixels>> {
        let cursor = self.with(|this, _| {
            let theme = crate::theme::Theme::from_palette(this.local_theme);
            rgba((theme.cursor << 8) | 0x80)
        });
        self.painted(cursor)
    }

    fn painted(&mut self, color: gpui::Rgba) -> Vec<Bounds<ScaledPixels>> {
        let quads = self.cx.update(|window, _| window.painted_quads());
        quads
            .into_iter()
            .filter(|quad| quad.background == color.into())
            .map(|quad| quad.bounds)
            .collect()
    }

    fn scaled(&mut self, bounds: Bounds<Pixels>) -> Bounds<ScaledPixels> {
        self.cx
            .update(|window, _| bounds.scale(window.scale_factor()))
    }

    #[track_caller]
    fn caret_is_painted_at(&mut self, x: u16, y: u16) {
        let cell = self.cell(x, y);
        let cell = self.scaled(cell);
        let painted = self.painted_carets();
        assert_eq!(painted.len(), 1, "one cursor");
        assert!(
            near(painted[0].origin.x, cell.origin.x) && near(painted[0].origin.y, cell.origin.y),
            "painted at {:?}, cell at {:?}",
            painted[0].origin,
            cell.origin
        );
    }

    fn drawn_row(&mut self, y: u16) -> String {
        self.with(|this, _| {
            let drawn = this.terminal.drawn_surface();
            row(&drawn.unwrap_or_else(|| panic!("a frame")).frame, y)
        })
    }

    /// The confirmed frame itself is drawn.
    fn plain(&mut self) -> bool {
        self.with(|this, _| {
            let drawn = this.terminal.drawn_surface();
            let live = this.terminal.live.surface.as_ref();
            live.zip(drawn.as_ref())
                .is_some_and(|(live, drawn)| Arc::ptr_eq(live, drawn))
        })
    }

    /// Every text the peer was sent so far.
    fn sent(&mut self) -> Vec<String> {
        let mut sent = Vec::new();
        while let Ok(message) = self.wire.recv_timeout(200 * MS) {
            if let ClientMessage::ClientShellPaneInput { events, .. } = message {
                sent.extend(events.into_iter().filter_map(|event| match event {
                    ClientPaneInputEvent::TextCommit(text) => Some(text),
                    _ => None,
                }));
            }
        }
        sent
    }
}

#[gpui::test]
fn a_typed_key_is_painted_before_any_frame(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.caret_is_painted_at(3, 0);
    desk.text("ls");
    assert_eq!(desk.drawn_row(0), "$ xls");
    desk.caret_is_painted_at(5, 0);
    desk.wait(30 * MS);
    desk.show(&["$ xls"], (5, 0));
    assert!(desk.plain(), "the confirmed frame replaces the guess");
    desk.caret_is_painted_at(5, 0);
    assert_eq!(desk.sent(), ["x", "l", "s"]);
}

#[gpui::test]
fn a_wrong_guess_goes_with_the_frame_that_disproves_it(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.text("l");
    desk.wait(30 * MS);
    desk.show(&["$ x[completed]"], (14, 0));
    assert!(desk.plain());
    desk.caret_is_painted_at(14, 0);
}

#[gpui::test]
fn a_password_prompt_paints_nothing(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.text("s");
    desk.wait(30 * MS);
    desk.cx.simulate_keystrokes("enter");
    desk.wait(30 * MS);
    desk.show(&["$ xs", "Password: "], (10, 1));
    for c in "hunter2".chars() {
        desk.text(&c.to_string());
        assert!(desk.plain());
        desk.wait(200 * MS);
        assert!(desk.plain());
        desk.caret_is_painted_at(10, 1);
    }
}

/// The marked text leaves and the guessed text appears in one draw, and the
/// painted caret, the caret UIKit asks for and the next composition all
/// stand at the guessed caret.
#[gpui::test]
fn an_ime_commit_is_replaced_by_its_guess_in_the_same_draw(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.mark("にほんご");
    desk.cx.run_until_parked();
    let start = desk.cell(3, 0);
    assert_eq!(desk.rect(0..0).origin, start.origin);
    let caret = desk.cell(9, 0);
    // UIKit may ask before the draw: it gets the guessed caret already.
    let asked = desk.insert_then("日本語", |this, window, cx| {
        this.bounds_for_range(0..0, Bounds::default(), window, cx)
    });
    assert_eq!(asked, Some(caret));
    assert_eq!(desk.rect(0..0), caret);
    assert!(desk.with(|this, _| this.terminal.input.composition.text.is_empty()));
    desk.cx.run_until_parked();
    assert_eq!(desk.drawn_row(0), "$ x日本語");
    desk.caret_is_painted_at(9, 0);
    // The next clause starts behind the unconfirmed one.
    desk.mark("で");
    desk.cx.run_until_parked();
    assert_eq!(desk.rect(0..0).origin, caret.origin);
    let foreground =
        desk.with(|this, _| crate::theme::Theme::from_palette(this.local_theme).foreground);
    let underline = desk.painted(gpui::rgb(foreground));
    let left = desk.scaled(caret).origin.x;
    assert!(
        underline.iter().any(|line| near(line.origin.x, left)),
        "the marked text is not painted at the guessed caret"
    );
    // The confirmation moves nothing.
    desk.wait(30 * MS);
    desk.show(&["$ x日本語"], (9, 0));
    assert!(desk.plain());
    assert_eq!(desk.rect(0..0).origin, caret.origin);
    assert_eq!(desk.sent(), ["x", "日本語"]);
}

/// The platform hears of a caret the guess moved, once.
#[gpui::test]
fn a_guess_reports_the_moved_caret_once(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    let reports =
        |desk: &mut Desk<'_>| desk.with(|this, _| this.terminal.input_indicator.invalidations());
    let before = reports(&mut desk);
    desk.text("l");
    assert_eq!(reports(&mut desk), before + 1);
    desk.wait(30 * MS);
    desk.show(&["$ xl"], (4, 0));
    assert_eq!(
        reports(&mut desk),
        before + 1,
        "a confirmation in place reported a move"
    );
}

#[gpui::test]
fn another_destination_and_a_reconnect_drop_every_guess(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.text("ls");
    assert!(!desk.plain());
    // Another pane takes the focus.
    desk.with(|this, cx| {
        let snapshot = this.terminal.live.snapshot.clone();
        let mut snapshot = (*snapshot.unwrap_or_else(|| panic!("a snapshot"))).clone();
        snapshot.focused_pane_id = Some("w1:p3".into());
        snapshot.revision += 1;
        let mut live = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        live.apply(ClientEvent::Snapshot(Arc::new(snapshot)));
        drop(live);
        this.poll_terminal(cx);
    });
    desk.cx.run_until_parked();
    assert!(desk.with(|this, _| {
        this.terminal
            .predict
            .marks(this.typing.now() + 500 * MS)
            .is_empty()
    }));
    // Read first: a disconnect may overtake keys that are still in the writer.
    assert_eq!(desk.sent(), ["x", "l", "s"]);
    // The connection is replaced while guesses wait.
    let generation = desk.with(|this, _| this.terminal.link.reset());
    desk.with(|this, cx| {
        this.poll_terminal(cx);
        cx.notify();
    });
    desk.cx.run_until_parked();
    desk.with(|this, _| {
        assert_eq!(this.terminal.link.generation, generation);
        assert!(
            this.terminal
                .predict
                .unconfirmed(this.typing.now() + 5_000 * MS)
                .is_none()
        );
    });
    assert!(desk.sent().is_empty(), "a key was sent again");
}

/// Everything but the painter and the IME reads the confirmed frame.
#[gpui::test]
fn selection_and_links_read_the_confirmed_frame(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.text("ls");
    desk.with(|this, _| {
        let (_, frame) = this
            .terminal
            .coherent_frame()
            .unwrap_or_else(|| panic!("a frame"));
        assert_eq!(
            row(&frame.frame, 0),
            "$ x",
            "links, wheel and find read this one"
        );
    });
    let frame = desk.with(|this, _| {
        this.terminal
            .live
            .surface
            .as_ref()
            .map(|s| Arc::new(s.frame.clone()))
    });
    let frame = frame.unwrap_or_else(|| panic!("a frame"));
    desk.with(|this, cx| {
        this.handoff.selection = Some(crate::handoff::Selection {
            frame,
            anchor: (0, 0),
            end: (5, 0),
            dragging: false,
        });
        cx.notify();
    });
    desk.cx.run_until_parked();
    assert!(
        desk.plain(),
        "a selection is drawn over the cells it copies"
    );
    desk.with(|this, cx| this.copy_selection(cx));
    let copied = desk.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref().map(str::trim_end), Some("$ x"));
}

/// With the setting off the same keys leave in the same order and the same
/// quads are painted as if nothing had been typed.
#[gpui::test]
fn the_setting_off_paints_the_confirmed_frame_only(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.text("k");
    assert!(!desk.plain(), "precondition: a guess is drawn");
    desk.with(|this, cx| {
        this.typing.at_once = false;
        cx.notify();
    });
    desk.cx.run_until_parked();
    assert!(desk.plain(), "switching it off takes the guess away");
    desk.caret_is_painted_at(3, 0);
    let look = |desk: &mut Desk<'_>| {
        let quads = desk.cx.update(|window, _| window.painted_quads());
        quads
            .into_iter()
            .map(|quad| (quad.bounds, quad.background))
            .collect::<Vec<_>>()
    };
    let before = look(&mut desk);
    let counted = desk.with(|this, _| this.typing.report.tally);
    desk.text("ls");
    assert!(desk.plain());
    assert_eq!(look(&mut desk), before);
    desk.wait(5_000 * MS);
    assert_eq!(look(&mut desk), before, "a mark or a sign was drawn");
    desk.with(|this, _| {
        assert_eq!(this.typing_status(), None);
        assert_eq!(this.typing.report.tally, counted);
        assert!(this.typing.timer.is_none());
    });
    assert_eq!(desk.sent(), ["x", "k", "l", "s"]);
}

/// Input that takes another way to the server changes the line by an unknown
/// length: no guess until the server's screen shows it.
#[gpui::test]
fn a_paste_holds_the_guesses_behind_it(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.cx
        .write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()));
    desk.with(|this, cx| this.start_paste(false, cx));
    let deadline = Instant::now() + Duration::from_secs(5);
    while desk.with(|this, _| this.handoff.preparing) {
        assert!(Instant::now() < deadline, "paste timeout");
        desk.cx.run_until_parked();
        std::thread::sleep(MS);
    }
    desk.text("l");
    assert!(desk.plain(), "drawn where the pasted text goes");
    desk.wait(30 * MS);
    desk.show(&["$ xpastedl"], (10, 0));
    // Nobody knows what was pasted, so the line has to show typing again.
    desk.wait(300 * MS);
    desk.text("s");
    desk.wait(30 * MS);
    desk.show(&["$ xpastedls"], (11, 0));
    desk.text("t");
    assert_eq!(desk.drawn_row(0), "$ xpastedlst");
}

#[gpui::test]
fn the_wheel_holds_the_guesses_behind_it(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    let (frame, id) = (desk.page(&["$ x"], (3, 0)), "w1:p1");
    let mut panes = crate::mock_peer::split::panes(frame.width, frame.height, [true, true], false);
    panes[0].pane_id = id.into();
    panes[0].rect.width = frame.width;
    panes[0].inner_rect = panes[0].rect;
    panes[0].mouse_reporting = true;
    desk.pane = panes.into_iter().next();
    desk.show_frame(frame);
    desk.show(&["$ x", "$ "], (2, 1));
    let over = desk.cell(3, 3).center();
    desk.cx.simulate_event(gpui::ScrollEvent {
        position: over,
        delta: gpui::ScrollDelta::Lines(gpui::point(0., -3.)),
        ..Default::default()
    });
    desk.text("l");
    assert!(desk.plain(), "the program may have moved its line");
    desk.wait(30 * MS);
    desk.show(&["$ x", "$ l"], (3, 1));
    desk.text("s");
    assert_eq!(desk.drawn_row(1), "$ ls");
}

/// Settings > About shows the report as text; Copy takes it as it stands and
/// Reset starts it again.
#[gpui::test]
fn about_shows_copies_and_resets_the_report(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.text("ls");
    desk.with(|this, cx| {
        this.settings_modal = true;
        this.settings_page = crate::settings_pages::Page::General;
        cx.notify();
    });
    desk.cx.run_until_parked();
    let press = |desk: &mut Desk<'_>, id: &'static str| {
        let button = desk.cx.debug_bounds(id);
        let button = button.unwrap_or_else(|| panic!("missing {id}"));
        desk.cx.simulate_click(button.center(), Default::default());
        desk.cx.run_until_parked();
    };
    assert!(desk.cx.debug_bounds("settings-typing-report").is_some());
    press(&mut desk, "settings-typing-copy");
    let copied = desk.cx.read_from_clipboard().and_then(|item| item.text());
    let copied = copied.unwrap_or_else(|| panic!("nothing was copied"));
    assert!(
        copied.starts_with("Typing since the app started, 0 min\nKeys: 3\n"),
        "{copied}"
    );
    press(&mut desk, "settings-typing-reset");
    let text = desk.with(|this, _| this.typing.report());
    assert!(
        text.starts_with("Typing since Reset, 0 min\nKeys: 0\n"),
        "{text}"
    );
}

/// The marks and the sign appear by time alone: the timer asks for the draw.
#[gpui::test]
fn a_stall_marks_the_characters_and_tells_the_user(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.text("ls");
    let muted = desk.with(|this, _| crate::theme::Theme::from_palette(this.local_theme).muted);
    let line = |desk: &mut Desk<'_>| {
        let cell = desk.cell(3, 0);
        let (cell, painted) = (desk.scaled(cell), desk.painted(gpui::rgb(muted)));
        painted
            .into_iter()
            .filter(|quad| quad.origin.x.as_f32() > cell.origin.x.as_f32() - 1.)
            .filter(|quad| quad.origin.y > cell.origin.y)
            .filter(|quad| quad.origin.y < cell.bottom_right().y)
            .count()
    };
    assert_eq!(line(&mut desk), 0, "a fast answer shows no mark");
    let tick = |desk: &mut Desk<'_>, time: Duration| {
        desk.with(|this, _| {
            this.typing.clock = this.typing.clock.map(|clock| clock + time);
        });
        desk.cx.executor().advance_clock(time);
        desk.cx.run_until_parked();
    };
    tick(&mut desk, 100 * MS);
    assert_eq!(line(&mut desk), 2, "one line under each character");
    assert_eq!(desk.cx.debug_bounds("shell-typing-status"), None);
    tick(&mut desk, 1_500 * MS);
    assert!(desk.cx.debug_bounds("shell-typing-status").is_some());
    let status = desk.with(|this, _| this.typing_status());
    assert_eq!(
        status.as_deref(),
        Some("2 keystrokes not confirmed for 1 s")
    );
    desk.show(&["$ xls"], (5, 0));
    assert_eq!(line(&mut desk), 0);
    assert_eq!(desk.cx.debug_bounds("shell-typing-status"), None);
}

#[gpui::test]
fn the_report_counts_and_times_what_was_drawn(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    desk.with(|this, _| this.typing.reset_report());
    desk.text("ls");
    desk.wait(30 * MS);
    desk.show(&["$ xls"], (5, 0));
    desk.with(|this, _| {
        let report = &this.typing.report;
        assert_eq!(
            (
                report.tally.keys,
                report.tally.shown,
                report.tally.confirmed
            ),
            (2, 2, 2)
        );
        assert_eq!((report.ready.count(), report.painted.count()), (2, 2));
        assert!(report.painted.max() >= report.ready.max());
        let text = this.typing.report();
        assert!(text.contains("Shown at once: 2\n"), "{text}");
        assert!(!text.contains("xls"));
    });
}

/// The time counts from the key press, not from the text UIKit types for it
/// a moment later; text without a press counts from its own arrival.
#[gpui::test]
fn a_key_is_timed_from_its_press(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    fn busy(this: &mut Smoke, time: Duration) {
        this.typing.clock = this.typing.clock.map(|clock| clock + time);
    }
    desk.with(|this, _| this.typing.reset_report());
    desk.with(|this, _| this.typing.pressed());
    desk.with(|this, _| busy(this, 7 * MS));
    desk.insert_then("l", |this, _, _| busy(this, 2 * MS));
    let max = |desk: &mut Desk<'_>| {
        desk.with(|this, _| {
            (
                this.typing.report.ready.max(),
                this.typing.report.painted.max(),
            )
        })
    };
    assert_eq!(max(&mut desk), (7 * MS, 9 * MS));
    desk.with(|this, _| this.typing.reset_report());
    desk.with(|this, _| {
        this.typing.pressed();
        this.typing.released();
    });
    desk.with(|this, _| busy(this, 7 * MS));
    desk.text("s");
    assert_eq!(max(&mut desk), (Duration::ZERO, Duration::ZERO));
}

/// A frame of a size the client has not asked for holds input back. When it
/// leaves, the line on the screen is one that the user had not seen while
/// typing: it is drawn once it shows.
#[gpui::test]
fn held_input_is_not_drawn_on_a_line_that_came_after_it(cx: &mut TestAppContext) {
    let mut desk = Desk::echoing(cx);
    let mut odd = desk.page(&["$ x"], (3, 0));
    odd.width -= 1;
    odd.cells
        .truncate(usize::from(odd.width) * usize::from(odd.height));
    odd.cells.fill(super::super::test_frames::cell(" "));
    write(&mut odd, (0, 0), "$ x");
    desk.show_frame(odd);
    desk.insert("l");
    assert!(desk.plain(), "drawn although it was not sent");
    desk.show(&["$ x", "$ "], (2, 1));
    assert!(desk.plain(), "drawn on a line that came after it");
    assert_eq!(desk.sent(), ["x", "l"]);
    desk.wait(200 * MS);
    desk.show(&["$ x", "$ l"], (3, 1));
    desk.text("s");
    assert_eq!(desk.drawn_row(1), "$ ls");
}
