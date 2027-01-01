//! Issue 2155: light cells that stay behind text the program drew long since.
//! The computer's tab is on the screen while the person is somewhere else, at
//! the computer or in another app, and its panes are attached anew: what is
//! drawn then is what the terminal shows, without a cell of the old screen.
use super::*;

/// The background of what Claude Code marks, as a cell carries it.
const LIGHT: u32 = 2 << 24 | 0x00f0_f0f0;
const MARKED: &str = "\x1b[48;2;240;240;240m";

impl Fixture {
    /// How many cells of `row`, or of every row, are light.
    fn light(&self, row: Option<u16>) -> usize {
        let live = self.live();
        let Some(surface) = live.surface.as_ref() else {
            return 0;
        };
        let width = usize::from(surface.frame.width).max(1);
        let rows = surface.frame.cells.chunks(width).enumerate();
        rows.filter(|(y, _)| row.is_none_or(|row| usize::from(row) == *y))
            .flat_map(|(_, cells)| cells)
            .filter(|cell| cell.bg == LIGHT)
            .count()
    }

    fn deliver(&self, text: &str) {
        self.host.history().deliver_fixture("t1", text.as_bytes());
    }

    fn attaches(&self) -> usize {
        let attaches = self.host.viewers().attaches();
        attaches.iter().filter(|v| v.terminal == "t1").count()
    }
}

/// The host answers an attach some time before it sends the screen, and what it
/// sends names only the rows that hold something.
#[test]
fn issue_2155_a_tab_attached_anew_keeps_no_cell_of_the_old_screen() -> Outcome {
    let host = host()?;
    host.history().enable(100);
    host.history().print("t1", 3);
    let fixture = Fixture::on(host, "keep-anew", true, THERE)?;
    fixture.deliver(&format!("\x1b[20;5H{MARKED}marked\x1b[0m"));
    wait("the marked text", || fixture.light(None) == 6);

    fixture
        .host
        .viewers()
        .paint_after(Duration::from_millis(150));
    fixture.type_text("a")?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    wait("the host's screen", || {
        let live = fixture.live();
        live.surface
            .as_ref()
            .is_some_and(|surface| surface.frame.cells[0].symbol == "t")
    });
    assert_eq!(fixture.light(None), 0);
    Ok(())
}

/// The computer's window grows while this iPad watches. What the program drew
/// for the new width came here at the old one, so its rows are broken; it does
/// not draw them again by itself.
#[test]
fn issue_2155_a_watched_tab_is_drawn_anew_at_its_new_size() -> Outcome {
    let host = host()?;
    host.viewers().size_elsewhere("t1", (80, 24));
    let fixture = Fixture::on(host, "keep-settled", true, (80, 24))?;
    let before = fixture.attaches();
    fixture.deliver(&format!(
        "\x1b[?1049h\x1b[3;1H{MARKED}{}\x1b[0m\x1b[4;1Hplain",
        " ".repeat(120)
    ));
    wait("the broken row", || fixture.light(Some(3)) == 35);
    for cols in [100, 110, 120] {
        fixture.host.viewers().size_elsewhere("t1", (cols, 40));
        fixture.settle();
    }
    wait("the new size", || fixture.frame() == Some((120, 40)));
    wait("the row as the program drew it", || {
        fixture.light(Some(3)) == 0
    });
    assert!(fixture.attaches() > before);
    assert_eq!(
        fixture.attached().map(|(observe, _)| observe),
        Some(true),
        "it is still only watched"
    );
    assert!(fixture.host.viewers().resizes().is_empty());
    assert_eq!(fixture.frame(), Some((120, 40)));
    Ok(())
}

/// Issue 2152: the first key attaches the watched tab anew. What is typed
/// while the host has not answered yet comes after it, in order.
#[test]
fn issue_2152_keys_typed_while_the_tab_attaches_anew_keep_their_order() -> Outcome {
    let fixture = Fixture::new("keep-typed", true)?;
    fixture
        .host
        .viewers()
        .paint_after(Duration::from_millis(200));
    for key in ["a", "b", "c"] {
        fixture.type_text(key)?;
    }
    for key in ["a", "b", "c"] {
        let (_, typed) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
        assert_eq!(typed, key.as_bytes());
    }
    fixture.settle();
    assert!(fixture.wire.try_recv().is_err(), "nothing is typed twice");
    Ok(())
}

/// A tab of this iPad's size is sized by the computer while the person is
/// there: what the program draws for that size is broken here. Nobody takes
/// the size back meanwhile; the return does, or the first key.
#[test]
fn issue_2155_a_tab_sized_elsewhere_is_drawn_anew_for_who_is_back() -> Outcome {
    let fixture = Fixture::new("keep-elsewhere", false)?;
    let viewers = fixture.host.viewers();
    let own = || fixture.frame() == Some(HERE) && viewers.size("t1") == Some(HERE);
    wait("the iPad's size", own);
    // The return and a key, before and after the lists told of the size.
    for (settled, typed) in [(false, false), (true, false), (true, true), (false, true)] {
        viewers.size_elsewhere("t1", THERE);
        fixture.deliver(&format!(
            "\x1b[3;1H{MARKED}{}\x1b[0m",
            " ".repeat(usize::from(THERE.0))
        ));
        wait("broken rows", || fixture.light(None) > 0);
        if settled {
            fixture.settle();
            assert_eq!(viewers.size("t1"), Some(THERE), "the computer's meanwhile");
        }
        if typed {
            fixture.type_text("a")?;
            let (_, sent) = fixture.wire.recv_timeout(Duration::from_secs(5))?;
            assert_eq!(sent, b"a");
        } else {
            fixture.session.send(Command::Returned)?;
        }
        let turn = format!("drawn anew (settled {settled}, typed {typed})");
        wait_for(&turn, || {
            let (frame, size) = (fixture.frame(), viewers.size("t1"));
            let (light, last) = (fixture.light(None), fixture.attached());
            (
                own() && light == 0,
                format!(
                    "frame {frame:?}, host {size:?}, last attach {last:?}, {light} light cells"
                ),
            )
        });
        assert_eq!(fixture.attached(), Some((false, HERE)));
        // The size sent with that attach has arrived too.
        fixture.settle();
    }
    assert!(fixture.wire.try_recv().is_err(), "the key is typed once");
    let attaches = fixture.attaches();
    fixture.session.send(Command::Returned)?;
    fixture.settle();
    assert_eq!(fixture.attaches(), attaches, "nothing changed meanwhile");
    Ok(())
}

/// The app on `host`, whose rule is set under `name`. Keep the wire.
pub(super) fn window<'a>(
    host: &Host,
    name: &'static str,
    cx: &'a mut TestAppContext,
) -> (Entity<Smoke>, Wire, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(points(px(1100.), px(800.)));
    let wire = view.update(cx, |this, _| {
        this.select_host(name);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.live = Live::default();
        this.terminal.open = true;
        let (inbox, column) = (
            this.terminal.link.inbox.clone(),
            this.shell.single_pane.mailbox(),
        );
        let (session, wire) = session(host, name, &inbox, generation, column, Default::default())
            .unwrap_or_else(|e| panic!("session: {e}"));
        this.terminal.core = Some(session);
        wire
    });
    (view, wire, cx)
}

/// Until the worker heard that nobody looks any more, a pass of it that runs
/// already may still give the terminal this iPad's size.
fn told() {
    std::thread::sleep(Duration::from_millis(200));
}

/// The app itself tells its session of the return.
#[gpui::test]
fn issue_2155_the_app_in_front_again_draws_its_tab_anew(cx: &mut TestAppContext) {
    use gpui::AppLifecyclePhase::{Active as Front, Inactive};
    let name = "keep-app-back";
    rule(name).store(false, Ordering::Release);
    let host = host().unwrap_or_else(|e| panic!("host: {e}"));
    let (view, _wire, cx) = window(&host, name, cx);
    let own = |this: &Smoke| {
        let size = this.terminal.size.map(|size| size.surface_size);
        size.is_some_and(|size| {
            let size = (size.cols, size.rows);
            frame(this) == Some(size) && host.viewers().size("t1") == Some(size)
        })
    };
    poll(&view, cx, "this iPad's size", own);
    view.update(cx, |this, cx| this.lifecycle(Inactive, cx));
    told();
    host.viewers().size_elsewhere("t1", THERE);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(host.viewers().size("t1"), Some(THERE));
    view.update(cx, |this, cx| this.lifecycle(Front, cx));
    poll(&view, cx, "this iPad's size again", own);
}

/// A photo pasted into a tab that another screen sized is the person's too:
/// its path is typed there, so the tab is drawn anew as with a key.
#[test]
fn issue_2155_a_photo_draws_a_tab_sized_elsewhere_anew() -> Outcome {
    let probe = Probe::default();
    let fixture = Fixture::with(host()?, "keep-photo", (false, THERE), probe)?;
    let viewers = fixture.host.viewers();
    let own = || fixture.frame() == Some(HERE) && viewers.size("t1") == Some(HERE);
    wait("the iPad's size", own);
    viewers.size_elsewhere("t1", THERE);
    fixture.deliver(&format!(
        "\x1b[3;1H{MARKED}{}\x1b[0m",
        " ".repeat(usize::from(THERE.0))
    ));
    wait("broken rows", || fixture.light(None) > 0);
    fixture.settle();
    let (reply, answers) = std::sync::mpsc::sync_channel(1);
    fixture.session.send(Command::PutImage {
        destination: crate::terminal_input::destination(&fixture.live(), 1).ok_or("a pane")?,
        ticket: crate::handoff_ticket::PasteTicket::new(1),
        upload: crate::core::Upload::image(vec![1, 2, 3]),
        reply,
    })?;
    answers.recv_timeout(Duration::from_secs(5))?.result?;
    wait("drawn anew", || own() && fixture.light(None) == 0);
    Ok(())
}

/// The person looks at another host while the computer sizes the tab of this
/// one. Back on this host is back as well, though the app never left.
#[gpui::test]
fn issue_2155_the_host_in_front_again_draws_its_tab_anew(cx: &mut TestAppContext) {
    use crate::shell::HerdrKind::{Herdr1, Herdr2};
    let name = "keep-host-back";
    rule(name).store(false, Ordering::Release);
    let host = host().unwrap_or_else(|e| panic!("host: {e}"));
    let (view, _wire, cx) = window(&host, name, cx);
    let own = |this: &Smoke| {
        let size = this.terminal.size.map(|size| size.surface_size);
        size.is_some_and(|size| {
            let size = (size.cols, size.rows);
            frame(this) == Some(size) && host.viewers().size("t1") == Some(size)
        })
    };
    let light = |this: &Smoke| {
        let surface = this.terminal.live.surface.as_ref();
        surface.is_some_and(|surface| surface.frame.cells.iter().any(|cell| cell.bg == LIGHT))
    };
    poll(&view, cx, "this iPad's size", own);
    view.update(cx, |this, _| this.select_host_kind("another", Herdr1));
    told();
    host.viewers().size_elsewhere("t1", THERE);
    host.history().deliver_fixture(
        "t1",
        format!(
            "\x1b[3;1H{MARKED}{}\x1b[0m",
            " ".repeat(usize::from(THERE.0))
        )
        .as_bytes(),
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(host.viewers().size("t1"), Some(THERE));
    let attaches = host.viewers().attaches().len();
    view.update(cx, |this, _| this.select_host_kind(name, Herdr2));
    poll(&view, cx, "this iPad's size again", |this| {
        own(this) && !light(this) && host.viewers().attaches().len() > attaches
    });
}
