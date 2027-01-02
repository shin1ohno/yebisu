//! Opening a tab of the computer's leaves its size alone; the first key or
//! Fit to iPad takes it, and another screen gets it back.
use super::*;
use crate::{
    app::Smoke,
    core::{
        Command, Discovery, Session, SessionTarget, escape,
        herdr_doc_sync::{DocPlan, DocSource},
        status::{PollPlan, StatusSource},
    },
    core_mock::{Host, paste::Probe},
    live::Live,
    shell::single_pane::Mailbox,
};
use gpui::{
    Entity, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, px, size as points,
};
use sheprd_client::protocol::{ClientMouseKind, ClientMousePosition};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

#[path = "keep_tests/edges.rs"]
mod edges;
#[path = "keep_tests/hidden.rs"]
mod hidden;
#[path = "keep_tests/reclaim.rs"]
mod reclaim;
#[path = "keep_tests/stale.rs"]
mod stale;
#[path = "keep_tests/typed.rs"]
mod typed;

type Outcome = Result<(), Box<dyn std::error::Error>>;
type Wire = Receiver<(u32, Vec<u8>)>;

/// The size `t1` has on the computer, and the one the iPad would give it.
const THERE: (u16, u16) = (197, 53);
const HERE: (u16, u16) = (45, 60);

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// As `wait`, and says what was there instead.
fn wait_for(what: &str, mut state: impl FnMut() -> (bool, String)) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let (done, state) = state();
        if done {
            return;
        }
        assert!(Instant::now() < deadline, "{what}: {state}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A host whose document has two spaces: `t1` is the first tab of the first.
fn host() -> Result<Host, Box<dyn std::error::Error>> {
    let host = Host::default();
    host.set_live(&["t1", "t2", "t30"]);
    host.doc().set_silent(serde_json::from_str(include_str!(
        "../../fixtures/herdr-app/two-spaces.json"
    ))?);
    host.viewers().size_elsewhere("t1", THERE);
    Ok(host)
}

/// A session on `host`, named `name` for its rule, that lists and reads the
/// document as the application does.
fn session(
    host: &Host,
    name: &str,
    inbox: &Arc<Mutex<Live>>,
    generation: u64,
    column: Mailbox,
    probe: Probe,
) -> Result<(Session, Wire), Box<dyn std::error::Error>> {
    let (backend, wire) = host.with_paste(false, probe)?;
    let session = Session::start_worker(
        SessionTarget {
            host: name.into(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: None,
        },
        (generation, inbox.clone()),
        move || Ok(backend),
        None,
        column,
        (
            PollPlan {
                source: StatusSource::Core,
                period: Duration::from_millis(20),
            },
            DocPlan {
                source: DocSource::Core,
                period: Duration::from_millis(200),
            },
        ),
        Discovery::default(),
    )?;
    Ok((session, wire))
}

struct Fixture {
    host: Host,
    session: Session,
    inbox: Arc<Mutex<Live>>,
    wire: Wire,
}

impl Fixture {
    /// `keep` is the host's rule; `name` must be the test's own.
    fn new(name: &str, keep: bool) -> Result<Self, Box<dyn std::error::Error>> {
        Self::on(host()?, name, keep, THERE)
    }

    /// The first tab of `host` is `there` cells on the computer.
    fn on(
        host: Host,
        name: &str,
        keep: bool,
        there: (u16, u16),
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::with(host, name, (keep, there), Probe::default())
    }

    /// `probe` answers the files that are put on the host.
    fn with(
        host: Host,
        name: &str,
        (keep, there): (bool, (u16, u16)),
        probe: Probe,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        rule(name).store(keep, Ordering::Release);
        let inbox = Arc::new(Mutex::new(Live::default()));
        let (session, wire) = session(&host, name, &inbox, 1, Mailbox::detached(), probe)?;
        let fixture = Self {
            host,
            session,
            inbox,
            wire,
        };
        wait("t1 on the screen", || {
            (!keep || fixture.frame() == Some(there)) && fixture.focused().as_deref() == Some("t1")
        });
        fixture
            .session
            .send(Command::Resize(Size::new(HERE.0, HERE.1)?))?;
        Ok(fixture)
    }

    fn live(&self) -> Live {
        self.inbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn frame(&self) -> Option<(u16, u16)> {
        let live = self.live();
        let frame = &live.surface.as_ref()?.frame;
        Some((frame.width, frame.height))
    }

    fn focused(&self) -> Option<String> {
        self.live().snapshot.as_ref()?.focused_pane_id.clone()
    }

    fn input(&self, event: ClientPaneInputEvent) -> crate::Result<()> {
        let destination =
            crate::terminal_input::destination(&self.live(), 1).ok_or(crate::Error::CoreState)?;
        self.session.send(Command::Input(destination, event))
    }

    fn type_text(&self, text: &str) -> crate::Result<()> {
        self.input(ClientPaneInputEvent::TextCommit(text.into()))
    }

    /// The last attach of `t1`: whether it only observes, and its size.
    fn attached(&self) -> Option<(bool, (u16, u16))> {
        self.host
            .viewers()
            .attaches()
            .into_iter()
            .rev()
            .find(|viewer| viewer.terminal == "t1")
            .map(|viewer| (viewer.observe, viewer.size))
    }

    /// Several passes and lists go by.
    fn settle(&self) {
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn issue_1974_opening_a_tab_leaves_the_computers_size_until_a_key() -> Outcome {
    let fixture = Fixture::new("keep-open", true)?;
    fixture.settle();
    let viewers = fixture.host.viewers();
    assert!(
        viewers.attaches().iter().all(|viewer| viewer.observe),
        "{:?}",
        viewers.attaches()
    );
    assert!(viewers.resizes().is_empty(), "{:?}", viewers.resizes());
    assert_eq!(viewers.size("t1"), Some(THERE));
    assert!(fixture.live().watching);
    assert_eq!(fixture.frame(), Some(THERE), "all of it is drawn");

    fixture.type_text("a")?;
    let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
    assert_eq!(typed, b"a", "the first key arrives");
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    assert_eq!(fixture.attached(), Some((false, HERE)));
    assert_eq!(viewers.size("t1"), Some(HERE));
    assert!(!fixture.live().watching);
    let taken = viewers.attaches().iter().filter(|v| !v.observe).count();
    fixture.type_text("b")?;
    let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
    assert_eq!(typed, b"b");
    assert_eq!(
        viewers.attaches().iter().filter(|v| !v.observe).count(),
        taken,
        "the size is taken once"
    );
    Ok(())
}

/// The first input after the size was taken is sent as the program asked: a
/// paste keeps its brackets.
#[test]
fn a_paste_that_takes_the_size_keeps_its_brackets() -> Outcome {
    let fixture = Fixture::new("keep-paste", true)?;
    fixture.host.viewers().set_modes("t1", "\x1b[?2004h");
    fixture.input(ClientPaneInputEvent::Paste("two\nlines".into()))?;
    let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
    let typed = String::from_utf8_lossy(&typed).into_owned();
    assert!(
        typed.starts_with("\x1b[200~") && typed.ends_with("\x1b[201~"),
        "{typed:?}"
    );
    Ok(())
}

#[test]
fn fit_to_ipad_takes_the_size_without_a_key() -> Outcome {
    let fixture = Fixture::new("keep-fit", true)?;
    fixture.session.send(Command::TakeSize)?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    assert_eq!(fixture.attached(), Some((false, HERE)));
    assert!(fixture.wire.try_recv().is_err(), "nothing was typed");
    Ok(())
}

/// A watched tab shows a program's pictures and answers nothing. The first key
/// attaches it anew: the host paints the text again but no picture, so the
/// old one goes, and the status says why.
#[test]
fn f39_a_watched_tab_shows_pictures_until_a_key_attaches_it_anew() -> Outcome {
    let host = host()?;
    host.viewers().alone();
    let fixture = Fixture::on(host, "keep-pictures", true, THERE)?;
    let picture = b"\x1b[9;1HA LINE OF ITS OWN\r\n\x1b_Ga=T,i=1,f=24,s=1,v=1,c=2,r=2;AAAA\x1b\\";
    std::thread::sleep(Duration::from_millis(400));
    fixture.host.history().deliver_fixture("t1", picture);
    wait("the picture", || fixture.live().pictures.len() == 1);
    fixture.settle();
    assert!(fixture.wire.try_recv().is_err(), "an observer answered");

    fixture.type_text("a")?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    wait("no old picture", || fixture.live().pictures.is_empty());
    let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
    assert_eq!(typed, b"a");
    Ok(())
}

/// Whoever used the terminal last had its size: now the computer gets it back
/// and keeps it while this iPad only looks.
#[test]
fn issue_1852_another_screen_gets_the_size_back() -> Outcome {
    let fixture = Fixture::new("keep-back", true)?;
    fixture.type_text("a")?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    let viewers = fixture.host.viewers();
    fixture.settle();
    assert_eq!(
        fixture.attached(),
        Some((false, HERE)),
        "nobody else is there"
    );

    viewers.size_elsewhere("t1", THERE);
    wait("the computer's size again", || {
        fixture.frame() == Some(THERE) && fixture.attached().is_some_and(|(observe, _)| observe)
    });
    let resizes = viewers.resizes().len();
    // A turned iPad asks for another size; the tab is not this iPad's now.
    fixture.session.send(Command::Resize(Size::new(60, 45)?))?;
    fixture.settle();
    assert_eq!(viewers.resizes().len(), resizes);
    assert_eq!(viewers.size("t1"), Some(THERE));

    fixture.type_text("b")?;
    wait("the turned iPad's size", || {
        fixture.frame() == Some((60, 45))
    });
    Ok(())
}

/// A tab of two panes, one above the other, `t1` with `share` of three parts.
fn stacked(share: f64) -> serde_json::Value {
    let block = |id: &str, terminal: &str, size: f64| {
        serde_json::json!({"id": id, "type": "block", "size": {"weight": size},
            "content": {"terminal": terminal}})
    };
    serde_json::json!({"spaces": [{"id": "sp1", "name": "Build", "folder": "", "tabs": [
        {"id": "tb1", "name": "job", "root": {"id": "root", "type": "column", "children": [
            block("p1", "t1", share), block("p2", "t2", 3.0 - share)]}}]}]})
}

/// The computer moves the line between two panes: a watched tab is drawn with
/// their new sizes and changes none; one this iPad took is laid out anew at
/// this iPad's size.
#[test]
fn a_line_moved_on_the_computer_moves_here_too() -> Outcome {
    let host = Host::default();
    host.set_live(&["t1", "t2"]);
    host.doc().set_silent(stacked(2.0));
    let sizes = |host: &Host, t1, t2| {
        host.viewers().size_elsewhere("t1", (80, t1));
        host.viewers().size_elsewhere("t2", (80, t2));
    };
    sizes(&host, 40, 20);
    let fixture = Fixture::on(host, "keep-line", true, (80, 61))?;
    let heights = |fixture: &Fixture| {
        let live = fixture.live();
        let surface = live.surface.as_ref()?;
        let height = |pane: &str| {
            let mut panes = surface.panes.iter();
            Some(panes.find(|p| p.pane_id == pane)?.rect.height)
        };
        Some((height("t1")?, height("t2")?))
    };
    wait("both panes", || heights(&fixture) == Some((40, 20)));
    fixture.host.doc().set_external(stacked(1.0));
    sizes(&fixture.host, 20, 40);
    wait("the moved line", || heights(&fixture) == Some((20, 40)));
    assert_eq!(fixture.frame(), Some((80, 61)));
    assert!(fixture.host.viewers().resizes().is_empty());
    assert!(fixture.live().watching);

    fixture.session.send(Command::TakeSize)?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    let taken = heights(&fixture).ok_or("two panes")?;
    assert!(taken.0 < taken.1, "{taken:?}");
    fixture.host.doc().set_external(stacked(2.0));
    wait("the line moved back", || {
        let viewers = fixture.host.viewers();
        heights(&fixture).is_some_and(|(first, second)| {
            first > second
                && viewers.size("t1") == Some((HERE.0, first))
                && viewers.size("t2") == Some((HERE.0, second))
        })
    });
    assert_eq!(fixture.frame(), Some(HERE));
    assert!(!fixture.live().watching);
    Ok(())
}

/// The computer's window changes while this iPad looks: the tab follows it.
#[test]
fn a_watched_tab_follows_the_computers_size() -> Outcome {
    let fixture = Fixture::new("keep-follow", true)?;
    fixture.host.viewers().size_elsewhere("t1", (120, 40));
    wait("the new size", || fixture.frame() == Some((120, 40)));
    assert!(fixture.host.viewers().resizes().is_empty());
    Ok(())
}

/// A host set to fit sizes its tabs when they open, and changing the setting
/// applies to the tab on the screen.
#[test]
fn a_host_can_be_set_to_fit_every_tab_at_once() -> Outcome {
    let fixture = Fixture::new("keep-off", false)?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    let first = fixture.host.viewers().attaches();
    assert!(first.iter().all(|viewer| !viewer.observe));
    assert_eq!(first[0].size, THERE, "connecting itself changes no size");
    rule("keep-off").store(true, Ordering::Release);
    wait("only watching", || {
        fixture.attached().is_some_and(|(observe, _)| observe)
    });
    rule("keep-off").store(false, Ordering::Release);
    wait("fitted again", || fixture.attached() == Some((false, HERE)));
    Ok(())
}

/// The shell of a watched tab is replaced on the computer: the pane comes back
/// as it was, watched and at the size it has there.
#[test]
fn issue_920_a_watched_pane_that_comes_back_is_still_only_watched() -> Outcome {
    let fixture = Fixture::new("keep-rejoin", true)?;
    let faults = fixture.host.faults();
    faults.runs("t1", 200, "BACK");
    faults.close_streams("t1", "signaled");
    wait("the new shell", || {
        fixture.live().surface.is_some_and(|surface| {
            let cells = surface.frame.cells.iter();
            let text: String = cells.map(|cell| cell.symbol.as_str()).collect();
            text.contains("BACK")
        })
    });
    fixture.settle();
    let viewers = fixture.host.viewers();
    let attaches = viewers.attaches();
    assert!(attaches.len() > 1, "{attaches:?}");
    assert!(attaches.iter().all(|viewer| viewer.observe), "{attaches:?}");
    assert!(viewers.resizes().is_empty(), "{:?}", viewers.resizes());
    assert_eq!(viewers.size("t1"), Some(THERE));
    assert!(fixture.live().watching);
    fixture.type_text("x")?;
    let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
    assert_eq!(typed, b"x", "a key still takes it");
    Ok(())
}

/// Issue 2141: a terminal that is one column wide on the computer, drawn here
/// or only sent an Esc, is attached with the two the emulator needs.
#[test]
fn issue_2141_a_one_column_terminal_can_be_opened_and_reached() -> Outcome {
    let host = host()?;
    for terminal in ["t1", "t2"] {
        host.viewers().size_elsewhere(terminal, (1, 24));
    }
    rule("keep-one").store(false, Ordering::Release);
    let inbox = Arc::new(Mutex::new(Live::default()));
    let probe = Probe::default();
    let (session, wire) = session(&host, "keep-one", &inbox, 1, Mailbox::detached(), probe)?;
    let fixture = Fixture {
        host,
        session,
        inbox,
        wire,
    };
    wait("t1 on the screen", || {
        fixture.focused().as_deref() == Some("t1") && fixture.frame().is_some()
    });
    // Esc to a terminal in another tab attaches at the size it has, too.
    let (outcomes, outcome) = std::sync::mpsc::sync_channel(1);
    let agent = yebisu_parity::inbox::AgentKey {
        host: "keep-one".into(),
        herdr: yebisu_parity::inbox::Herdr::Two,
        pane: "t2".into(),
    };
    fixture.session.send(Command::SendEscape {
        address: "t2".into(),
        reply: escape::Reply::new(agent, outcomes),
    })?;
    let (_, sent) = outcome.recv_timeout(Duration::from_secs(5))?;
    sent?;
    let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
    assert_eq!(typed, b"\x1b");
    let asked = fixture.host.viewers().attaches();
    assert!(asked.iter().any(|viewer| viewer.terminal == "t2"));
    assert!(
        asked
            .iter()
            .all(|viewer| !viewer.observe && viewer.size.0 >= 2),
        "{asked:?}"
    );
    assert!(!fixture.session.finished());
    Ok(())
}

/// A tab made here is no other screen's: it has this iPad's size at once.
#[test]
fn a_tab_made_on_the_ipad_has_its_size_at_once() -> Outcome {
    let fixture = Fixture::new("keep-new", true)?;
    fixture.session.send(Command::NewTab)?;
    wait("the new tab", || {
        fixture
            .focused()
            .is_some_and(|pane| !["t1", "t2", "t30"].contains(&pane.as_str()))
            && fixture.frame() == Some(HERE)
    });
    assert!(!fixture.live().watching);
    // Splitting a watched tab makes it this iPad's too.
    fixture.session.send(Command::FocusAddress("t2".into()))?;
    wait("t2 watched", || {
        fixture.focused().as_deref() == Some("t2") && fixture.live().watching
    });
    fixture.session.send(Command::Split)?;
    wait("the split", || {
        !fixture.live().watching && fixture.frame() == Some(HERE)
    });
    Ok(())
}

/// The inbox's Esc reaches an agent whose tab is only watched, and leaves
/// that tab the computer's.
#[test]
fn an_esc_from_the_inbox_reaches_a_watched_tab() -> Outcome {
    let fixture = Fixture::new("keep-esc", true)?;
    let (outcomes, answers) = std::sync::mpsc::sync_channel(1);
    let agent = yebisu_parity::inbox::AgentKey {
        host: "keep-esc".into(),
        herdr: yebisu_parity::inbox::Herdr::Two,
        pane: "t1".into(),
    };
    fixture.session.send(Command::SendEscape {
        address: "t1".into(),
        reply: escape::Reply::new(agent, outcomes),
    })?;
    let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
    assert_eq!(typed, b"\x1b");
    let (_, answer) = answers.recv_timeout(Duration::from_secs(5))?;
    answer?;
    fixture.settle();
    assert!(fixture.live().watching);
    assert_eq!(fixture.host.viewers().size("t1"), Some(THERE));
    assert!(fixture.host.viewers().resizes().is_empty());
    Ok(())
}

/// A program that reads the mouse gets a wheel turn at the size it has.
#[test]
fn the_mouse_reaches_a_program_without_a_resize() -> Outcome {
    let fixture = Fixture::new("keep-mouse", true)?;
    let mouse = || ClientPaneInputEvent::Mouse {
        kind: ClientMouseKind::ScrollUp,
        position: ClientMousePosition::Cell { column: 3, row: 4 },
        geometry: None,
        modifiers: 0,
        lines: 1,
    };
    // Without mouse reporting the history scrolls here and nothing is sent.
    fixture.input(mouse())?;
    fixture.settle();
    assert_eq!(fixture.attached().map(|(observe, _)| observe), Some(true));
    const MOUSE: &str = "\x1b[?1000h\x1b[?1006h";
    fixture.host.viewers().set_modes("t1", MOUSE);
    fixture
        .host
        .history()
        .deliver_fixture("t1", MOUSE.as_bytes());
    wait("mouse reporting", || {
        fixture
            .live()
            .surface
            .as_ref()
            .is_some_and(|surface| surface.panes.iter().any(|pane| pane.mouse_reporting))
    });
    fixture.input(mouse())?;
    let (_, sent) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
    assert!(sent.starts_with(b"\x1b[<64;"), "{sent:?}");
    assert_eq!(fixture.attached(), Some((false, THERE)));
    fixture.settle();
    assert!(fixture.live().watching, "the tab keeps its size");
    assert_eq!(fixture.host.viewers().size("t1"), Some(THERE));
    assert!(fixture.host.viewers().resizes().is_empty());
    Ok(())
}

fn poll(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        cx.notify();
        ready(this)
    }) {
        assert!(Instant::now() < deadline, "{what}");
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

fn frame(this: &Smoke) -> Option<(u16, u16)> {
    let frame = &this.terminal.live.surface.as_ref()?.frame;
    Some((frame.width, frame.height))
}

/// In the app: all of the computer's tab is inside the terminal's canvas, the
/// caret is where the cell is drawn, and one tap fits the tab.
#[gpui::test]
fn the_computers_tab_is_drawn_whole_and_one_tap_fits_it(cx: &mut TestAppContext) {
    let name = "keep-window";
    rule(name).store(true, Ordering::Release);
    let host = host().unwrap_or_else(|e| panic!("host: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(points(px(1100.), px(800.)));
    cx.update(|window, _| window.activate_window());
    let _wire = view.update(cx, |this, _| {
        this.select_host(name);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.live = Live::default();
        this.terminal.open = true;
        let column = this.shell.single_pane.mailbox();
        let started = session(
            &host,
            name,
            &this.terminal.link.inbox.clone(),
            generation,
            column,
            Probe::default(),
        );
        let (session, wire) = started.unwrap_or_else(|e| panic!("session: {e}"));
        this.terminal.core = Some(session);
        wire
    });
    poll(&view, cx, "the computer's tab", |this| {
        frame(this) == Some(THERE) && this.terminal.live.watching && this.terminal.size.is_some()
    });
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let own = view.read_with(cx, |this, _| {
        let terminal = &this.terminal;
        let geometry = terminal.geometry;
        let canvas = geometry.canvas_bounds();
        let (_, surface) = terminal
            .coherent_frame()
            .unwrap_or_else(|| panic!("a frame"));
        let last = geometry
            .cell_bounds(&surface, (THERE.0 - 1, THERE.1 - 1))
            .unwrap_or_else(|| panic!("the last cell"));
        assert!(
            last.right() <= canvas.right() && last.bottom() <= canvas.bottom(),
            "{last:?} in {canvas:?}"
        );
        assert!(
            geometry.cell_width < terminal.own_cell().0,
            "drawn smaller than this iPad's own cell"
        );
        // The caret the input method gets is the cell that is drawn.
        let cursor = surface
            .frame
            .cursor
            .as_ref()
            .unwrap_or_else(|| panic!("a cursor"));
        assert_eq!(
            geometry.cursor(Some(&surface)).origin,
            geometry
                .cell_bounds(&surface, (cursor.x, cursor.y))
                .unwrap_or_else(|| panic!("its cell"))
                .origin
        );
        terminal.size.map(|size| size.surface_size)
    });
    let own = own.unwrap_or_else(|| panic!("the iPad's own size"));
    assert!(own.cols < THERE.0, "{own:?}");
    assert!(host.viewers().resizes().is_empty());

    let at = cx
        .debug_bounds("shell-fit-tab")
        .unwrap_or_else(|| panic!("the Fit button"))
        .center();
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: TouchId(3),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
    poll(&view, cx, "this iPad's size", |this| {
        frame(this) == Some((own.cols, own.rows)) && !this.terminal.live.watching
    });
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert!(cx.debug_bounds("shell-fit-tab").is_none());
    view.read_with(cx, |this, _| {
        assert_eq!(
            this.terminal.own_cell(),
            (
                this.terminal.geometry.cell_width,
                this.terminal.geometry.cell_height
            )
        );
    });
}
