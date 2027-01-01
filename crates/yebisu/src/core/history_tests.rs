//! Scrollback policy (`core/history.rs`) through the private core peer's
//! history fixture (`core_mock/history.rs`). Every oracle is a retained
//! marker line or a published `ScrollPosition`, read the way a user reads
//! them: scrolled to the top and paged down.
use super::live_core_tests::{command, panes, tabs, wait, wait_tab};
use super::{Command, screen::Screen};
use crate::{
    app::Smoke,
    core_mock::{
        Host,
        history::{Attach, Store},
    },
};
use gpui::{AppContext as _, TestAppContext};
use sheprd_backend::{
    Backend as _, ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, FrameData, Role,
    Size, Terminal as _, TerminalId,
};
use sheprd_core_client::{CoreBackend, CoreTerminal};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

/// Rows of every terminal these tests attach, unless a test says otherwise.
const ROWS: u16 = 40;

/// A host whose terminals keep far more lines than any client asks for.
fn host() -> Host {
    let host = Host::default();
    host.history().enable(1_000_000);
    host
}

fn connect(host: &Host) -> crate::Result<CoreBackend> {
    Ok(host.recorded(false)?.0)
}

fn markers(terminal: &str, numbers: Range<u64>) -> Vec<String> {
    numbers
        .map(|number| Store::marker(terminal, number))
        .collect()
}

/// One attached terminal and what its view shows.
struct View {
    screen: Screen,
    terminal: CoreTerminal,
}

impl View {
    fn attach(backend: &CoreBackend, id: &str, cols: u16) -> crate::Result<Self> {
        let terminal =
            backend.attach(&TerminalId::new(id)?, Size::new(cols, ROWS)?, Role::Active)?;
        Ok(Self {
            screen: Screen::default(),
            terminal,
        })
    }

    fn step(&mut self, timeout: Duration) {
        let updates = self
            .terminal
            .next(timeout)
            .unwrap_or_else(|e| panic!("terminal: {e}"));
        for update in updates {
            self.screen.apply(update);
        }
    }

    /// Takes what arrives until `done`, failing after 30 s.
    #[track_caller]
    fn pump(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.step(Duration::from_millis(5));
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: bottom {:?}, history {}",
                self.bottom(),
                self.history()
            );
        }
    }

    /// Waits until the live screen ends with line `last` of the terminal.
    #[track_caller]
    fn settle(&mut self, terminal: &str, last: u64) {
        let want = Store::marker(terminal, last);
        self.pump(&want, |view| {
            view.offset() == 0 && view.bottom().as_deref() == Some(want.as_str())
        });
    }

    fn offset(&self) -> usize {
        self.screen.scroll.map_or(0, |scroll| scroll.offset)
    }

    /// History rows above the live screen, as the pane publishes them.
    fn history(&self) -> usize {
        self.screen.scroll.map_or(0, |scroll| scroll.history)
    }

    fn visible(&self) -> Vec<String> {
        self.screen.frame.as_ref().map_or_else(Vec::new, rows)
    }

    /// The last non-empty row shown.
    fn bottom(&self) -> Option<String> {
        self.visible().into_iter().rev().find(|row| !row.is_empty())
    }

    fn scroll(&mut self, kind: ClientMouseKind, lines: u16) {
        self.terminal
            .input(&ClientPaneInputEvent::Mouse {
                kind,
                position: ClientMousePosition::Cell { column: 0, row: 0 },
                geometry: None,
                modifiers: 0,
                lines,
            })
            .unwrap_or_else(|e| panic!("scroll: {e}"));
        self.step(Duration::ZERO);
    }

    /// Every row held, oldest first: scrolled to the top, then paged down.
    fn held(&mut self) -> Vec<String> {
        let history = self.history();
        self.scroll(ClientMouseKind::ScrollUp, u16::MAX);
        assert_eq!(self.offset(), history, "the top of the history");
        let mut all = Vec::new();
        loop {
            let top = history - self.offset();
            for (index, row) in self.visible().into_iter().enumerate() {
                if top + index == all.len() {
                    all.push(row);
                }
            }
            let offset = self.offset();
            if offset == 0 {
                return all;
            }
            let page = offset.min(usize::from(ROWS));
            self.scroll(
                ClientMouseKind::ScrollDown,
                u16::try_from(page).unwrap_or(u16::MAX),
            );
            assert_eq!(self.offset(), offset - page, "one page down");
        }
    }
}

fn rows(frame: &FrameData) -> Vec<String> {
    frame
        .cells
        .chunks(usize::from(frame.width))
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

/// A terminal printing `printed` lines while attached at `cols` keeps exactly
/// the newest `history` rows above its screen.
fn keeps(cols: u16, printed: u64, history: usize) -> crate::Result<()> {
    let host = host();
    let backend = connect(&host)?;
    let mut view = View::attach(&backend, "t1", cols)?;
    let mut sent = 0;
    let mut past_the_old_policy = false;
    while sent < printed {
        // 4,000 divides 12,000: every run stops at the checkpoint below.
        let batch = 4_000.min(printed - sent);
        host.history().print("t1", batch);
        sent += batch;
        view.settle("t1", sent - 1);
        if sent == 12_000 {
            // Past the old 10,000-row policy, below the cap: nothing is lost.
            assert_eq!(view.history(), 12_000 - usize::from(ROWS));
            assert_eq!(view.held().first(), Some(&Store::marker("t1", 0)));
            view.scroll(ClientMouseKind::ScrollDown, u16::MAX);
            past_the_old_policy = true;
        }
    }
    assert!(
        past_the_old_policy,
        "the 12,000-row checkpoint was never reached"
    );
    assert_eq!(
        view.history(),
        history,
        "the scrollback cap at {cols} columns"
    );
    let oldest = printed - history as u64 - u64::from(ROWS);
    let held = view.held();
    assert_eq!(held, markers("t1", oldest..printed), "a contiguous tail");
    assert!(
        !held.contains(&Store::marker("t1", oldest - 1)),
        "an evicted marker came back"
    );
    Ok(())
}

#[test]
fn local_history_reaches_fifty_thousand_rows_at_120_columns() -> crate::Result<()> {
    keeps(120, 60_000, 50_000)
}

#[test]
fn local_history_reaches_fifty_thousand_rows_at_200_columns() -> crate::Result<()> {
    keeps(200, 55_000, 50_000)
}

#[test]
fn local_history_is_cut_by_the_cell_cap_at_400_columns() -> crate::Result<()> {
    keeps(400, 30_000, 25_000)
}

#[test]
fn a_fresh_attach_after_twelve_thousand_rows_gets_the_newest_ten_thousand_and_the_screen()
-> crate::Result<()> {
    let host = host();
    host.history().print("t1", 12_000);
    let backend = connect(&host)?;
    let mut view = View::attach(&backend, "t1", 120)?;
    view.settle("t1", 11_999);
    assert_eq!(
        view.history(),
        10_000,
        "the requested rows above the screen"
    );
    let held = view.held();
    // 10,000 history rows and the 40-row live screen: lines 1,960 to 11,999.
    assert_eq!(held, markers("t1", 1_960..12_000));
    assert!(
        !held.contains(&Store::marker("t1", 1_959)),
        "a line older than the newest 10,040 was replayed"
    );
    assert_eq!(
        host.history().attaches("t1").last().map(|a| a.history),
        Some(10_000)
    );
    Ok(())
}

#[test]
fn attach_asks_for_the_history_the_width_allows() -> crate::Result<()> {
    // 2,000,000 replay cells / width, at most 10,000 rows; 200 is the width
    // where both limits meet.
    let widths = [
        (80, 10_000),
        (120, 10_000),
        (199, 10_000),
        (200, 10_000),
        (201, 9_950),
        (400, 5_000),
        (4_096, 488),
    ];
    let host = host();
    let backend = connect(&host)?;
    for (cols, history) in widths {
        let _view = View::attach(&backend, "t1", cols)?;
        let asked = host.history().attaches("t1");
        assert_eq!(
            asked.last(),
            Some(&Attach {
                cols: u64::from(cols),
                history,
                observe: false,
                rows: u64::from(ROWS),
            }),
            "the attach at {cols} columns"
        );
    }
    assert_eq!(host.history().attaches("t1").len(), widths.len());
    Ok(())
}

#[test]
fn an_observer_asks_for_history_by_the_wider_of_its_view_and_the_terminal() -> crate::Result<()> {
    let host = host();
    let backend = connect(&host)?;
    // The peer's terminals are 80 columns wide, so a narrower observer
    // clamps by 80 and a wider one by its own width; it never types.
    for (cols, history) in [(40, 10_000), (201, 9_950)] {
        let _terminal = backend.attach(
            &TerminalId::new("t1")?,
            Size::new(cols, ROWS)?,
            Role::Observer,
        )?;
        let asked = host.history().attaches("t1");
        assert_eq!(
            asked.last().map(|a| (a.history, a.observe)),
            Some((history, true))
        );
    }
    Ok(())
}

/// The newest 10,040 lines of a terminal that printed `printed`, in order.
fn tail(printed: u64) -> Vec<String> {
    markers("t1", printed - 10_000 - u64::from(ROWS)..printed)
}

#[test]
fn tab_return_and_reconnect_replay_the_server_tail_once_in_order() -> crate::Result<()> {
    let host = host();
    host.history().print("t1", 12_000);
    // Live lines follow the first paint at once and must land behind it.
    host.history().print_behind_next_paint(25);
    let backend = connect(&host)?;
    let mut view = View::attach(&backend, "t1", 120)?;
    view.settle("t1", 12_024);
    assert_eq!(view.history(), 10_025);
    assert_eq!(
        view.held(),
        markers("t1", 12_025 - 10_025 - u64::from(ROWS)..12_025),
        "paint, then the live lines, each once"
    );

    // Tab return: the same backend attaches the terminal again.
    drop(view);
    let mut view = View::attach(&backend, "t1", 120)?;
    view.settle("t1", 12_024);
    assert_eq!(view.history(), 10_000);
    assert_eq!(view.held(), tail(12_025), "the tail again, not both");

    // Reconnect: a new connection and backend; output printed while nothing
    // was attached is in the paint, and the old connection delivers nothing.
    drop(view);
    host.history().print("t1", 5);
    let reconnected = connect(&host)?;
    let mut view = View::attach(&reconnected, "t1", 120)?;
    view.settle("t1", 12_029);
    host.history().print("t1", 3);
    view.settle("t1", 12_032);
    // The paint's 10,040 lines (1,990 to 12,029) and the 3 live lines behind it.
    let held = view.held();
    assert_eq!(held, markers("t1", 1_990..12_033));
    assert!(
        held.iter().all(|row| row.starts_with("t1:")),
        "only this terminal's lines"
    );

    let asked = host.history().attaches("t1");
    assert_eq!(asked.len(), 3);
    assert!(asked.iter().all(|attach| attach.history == 10_000));
    Ok(())
}

/// A line only a closed or superseded connection delivers.
const OLD: &str = "OLD-CONNECTION";

fn from_the_old_connection(rows: &[String]) -> bool {
    rows.iter().any(|row| row.contains(OLD))
}

#[test]
fn a_reconnect_shows_nothing_only_the_old_connection_delivered() -> crate::Result<()> {
    let host = host();
    host.history().print("t1", 200);
    let old = connect(&host)?;
    let mut old_view = View::attach(&old, "t1", 120)?;
    old_view.settle("t1", 199);
    let [old_id] = host.history().connections()[..] else {
        panic!("one open connection expected");
    };
    // A line the old connection carries and the server never replays.
    assert!(
        host.history()
            .deliver_to(old_id, "t1", &format!("\r\n{OLD}-1"))
    );
    old_view.pump("the old line on the old view", |view| {
        view.bottom().as_deref() == Some(&format!("{OLD}-1"))
    });

    // Reconnect while the old connection is still open and routable.
    let new = connect(&host)?;
    let mut new_view = View::attach(&new, "t1", 120)?;
    new_view.settle("t1", 199);
    assert!(
        !from_the_old_connection(&new_view.held()),
        "the replay holds a line only the old connection delivered"
    );

    // Late data on the old route reaches the old view, never the new one.
    assert!(
        host.history()
            .deliver_to(old_id, "t1", &format!("\r\n{OLD}-LATE"))
    );
    old_view.pump("the late line on the old view", |view| {
        view.bottom().as_deref() == Some(&format!("{OLD}-LATE"))
    });
    host.history().print("t1", 1);
    new_view.settle("t1", 200);
    let held = new_view.held();
    assert!(
        !from_the_old_connection(&held),
        "late old data reached the new view"
    );
    assert_eq!(
        held,
        markers("t1", 0..201),
        "the new connection stayed in order"
    );

    // Once the old connection is gone its route accepts nothing.
    drop(old_view);
    drop(old);
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.history().deliver_to(old_id, "t1", "\r\nafter close") {
        assert!(Instant::now() < deadline, "the old connection never closed");
        std::thread::sleep(Duration::from_millis(10));
    }
    new_view.pump("quiet after the old close", |_| true);
    assert!(!from_the_old_connection(&new_view.held()));
    Ok(())
}

#[test]
fn a_server_that_kept_less_returns_only_what_it_has() -> crate::Result<()> {
    let host = Host::default();
    // A core with a small history budget: 3,000 lines, screen included.
    host.history().enable(3_000);
    host.history().print("t1", 12_000);
    assert_eq!(host.history().held("t1"), 9_000..12_000);
    let backend = connect(&host)?;
    let mut view = View::attach(&backend, "t1", 120)?;
    view.settle("t1", 11_999);
    assert_eq!(
        view.history(),
        3_000 - usize::from(ROWS),
        "no invented rows"
    );
    assert_eq!(view.held(), markers("t1", 9_000..12_000));
    assert_eq!(
        host.history()
            .attaches("t1")
            .last()
            .map(|attach| attach.history),
        Some(10_000),
        "the request itself is not shortened"
    );
    Ok(())
}

/// The text of the published surface.
fn pane_text(live: &crate::live::Live) -> String {
    live.surface
        .as_ref()
        .map(|surface| {
            surface
                .frame
                .cells
                .iter()
                .map(|cell| cell.symbol.as_str())
                .collect()
        })
        .unwrap_or_default()
}

/// Where the first pane says its view is in its history.
fn scroll_metrics(
    view: &gpui::Entity<Smoke>,
    cx: &mut gpui::VisualTestContext,
) -> sheprd_client::protocol::PaneSurfaceScrollMetrics {
    view.update(cx, |this, _| {
        this.terminal
            .live
            .surface
            .as_ref()
            .and_then(|surface| surface.panes.first())
            .and_then(|pane| pane.scroll)
            .unwrap_or_else(|| panic!("the pane published no scroll position"))
    })
}

#[gpui::test]
fn a_tab_return_asks_the_server_for_history_and_publishes_the_replayed_tail(
    cx: &mut TestAppContext,
) {
    let host = host();
    let backend = connect(&host).unwrap_or_else(|e| panic!("peer: {e}"));
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    view.update(cx, |this, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait(&view, cx, "first tab", |live| {
        live.connected && panes(live) == 1
    });
    let first = tabs(&view, cx)
        .first()
        .unwrap_or_else(|| panic!("first tab not listed"))
        .clone();
    let terminal = first.panes[0].clone();
    // The shell printed 12,000 lines while the tab was in use: all of them
    // are local history, more than one return will ask for.
    host.history().print(&terminal, 12_000);
    let last = Store::marker(&terminal, 11_999);
    wait(&view, cx, "the printed lines", |live| {
        pane_text(live).contains(&last)
    });
    let local = scroll_metrics(&view, cx);
    assert_eq!(
        local.max_offset_from_bottom,
        12_000 - local.viewport_rows,
        "every printed line is local history"
    );

    command(&view, cx, Command::NewTab);
    let deadline = Instant::now() + Duration::from_secs(10);
    while tabs(&view, cx).len() != 2 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        assert!(Instant::now() < deadline, "second tab not listed");
        std::thread::sleep(Duration::from_millis(10));
    }
    command(&view, cx, Command::SelectTab(first.id.clone()));
    wait_tab(&view, cx, &first.id);
    wait(&view, cx, "the returned tab's tail", |live| {
        pane_text(live).contains(&last)
    });
    let asked = host.history().attaches(&terminal);
    assert_eq!(asked.len(), 2, "attached once, then again on return");
    assert!(asked.iter().all(|attach| attach.history == 10_000));
    assert_eq!(
        scroll_metrics(&view, cx).max_offset_from_bottom,
        10_000,
        "the published ScrollPosition: the requested tail, not the whole 12,000"
    );
    view.update(cx, |this, _| {
        this.terminal.core.take();
    });
}

#[gpui::test]
fn a_reconnected_session_publishes_nothing_the_old_connection_delivered(cx: &mut TestAppContext) {
    let host = host();
    let view = cx.new(Smoke::new);
    let cx = cx.add_empty_window();
    let backend = connect(&host).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait(&view, cx, "first connection", |live| {
        live.connected && panes(live) == 1
    });
    let terminal = tabs(&view, cx)[0].panes[0].clone();
    host.history().print(&terminal, 300);
    let newest = Store::marker(&terminal, 299);
    wait(&view, cx, "the printed lines", |live| {
        pane_text(live).contains(&newest)
    });
    let [old_id] = host.history().connections()[..] else {
        panic!("one open connection expected");
    };
    assert!(
        host.history()
            .deliver_to(old_id, &terminal, &format!("\r\n{OLD}-1"))
    );
    wait(&view, cx, "the old line", |live| {
        pane_text(live).contains(OLD)
    });
    let old_boot = view.update(cx, |this, _| {
        this.terminal
            .live
            .surface
            .as_ref()
            .map(|s| s.boot_id.clone())
    });

    // The app's reconnect path: detach, then connect over a new connection.
    view.update(cx, |this, _| this.detach_core());
    let again = connect(&host).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.connect_core_using(cx, move |_| Ok(again))
    });
    wait(&view, cx, "second connection up", |live| {
        live.connected && panes(live) == 1
    });
    // The peer opens its own tab per connection, so this is another terminal.
    let second = tabs(&view, cx)[0].panes[0].clone();
    assert_ne!(
        second, terminal,
        "the reconnect is a new session of the host"
    );
    host.history().print(&second, 300);
    let second_newest = Store::marker(&second, 299);
    wait(&view, cx, "the second connection's lines", |live| {
        pane_text(live).contains(&second_newest)
    });
    // Delivered late on the first connection's route, if it is still open.
    host.history()
        .deliver_to(old_id, &terminal, &format!("\r\n{OLD}-LATE"));
    for _ in 0..30 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        std::thread::sleep(Duration::from_millis(10));
    }
    view.update(cx, |this, _| {
        let live = &this.terminal.live;
        let text = pane_text(live);
        assert!(!text.contains(OLD), "old connection data was published");
        assert!(
            !text.contains(&format!("{terminal}:")),
            "the old connection's terminal was published"
        );
        let surface = live
            .surface
            .as_ref()
            .unwrap_or_else(|| panic!("no surface"));
        let snapshot = live
            .snapshot
            .as_ref()
            .unwrap_or_else(|| panic!("no snapshot"));
        assert!(
            crate::live::coherent(snapshot, surface),
            "boot and revision agree"
        );
        assert_ne!(Some(&surface.boot_id), old_boot.as_ref(), "a new boot");
        this.terminal.core.take();
    });
}

/// herdr-app #417: `clear` left the old lines one scroll away.
#[test]
fn issue_417_clear_leaves_no_line_to_scroll_back_to() -> crate::Result<()> {
    let host = host();
    let backend = connect(&host)?;
    let mut view = View::attach(&backend, "t1", 80)?;
    host.history().print("t1", 100);
    view.settle("t1", 99);
    assert!(view.history() > 0, "there was history to clear");
    // As clear(1) writes it, then the shell's prompt.
    host.history()
        .deliver_fixture("t1", b"\x1b[3J\x1b[H\x1b[2J$ ");
    view.pump("the prompt", |view| view.bottom().as_deref() == Some("$"));
    assert_eq!(view.history(), 0);
    let mut held = view.held();
    held.retain(|row| !row.is_empty());
    assert_eq!(held, ["$"]);
    // The history fills again from there.
    host.history().print("t1", 60);
    view.settle("t1", 159);
    assert!(view.history() > 0);
    Ok(())
}
