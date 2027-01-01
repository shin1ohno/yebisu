//! What moves the hidden terminals of a tab with this iPad's size leaves the
//! computer's own alone: the window, a return to it, another host on the
//! screen, a tab left behind. "Watching never resizes" (docs/parity.md).
use super::*;

const SECOND: &str = "t2";
/// Longer than a width rests before hidden tabs follow it, and some lists.
const LONGER: Duration = Duration::from_millis(900);

impl Fixture {
    /// The sizes asked for `terminal`: with an attach, and after it.
    fn sizes_asked(&self, terminal: &str) -> Vec<(u16, u16)> {
        let sent = self.host.sizes().sent(terminal);
        sent.iter().map(|sent| sent.size).collect()
    }

    fn show(&self, address: &str) -> crate::Result<()> {
        self.session.send(Command::FocusAddress(address.into()))?;
        wait("the other tab", || {
            self.focused().as_deref() == Some(address)
        });
        Ok(())
    }

    /// Everything a window does to its size, on this tab.
    fn move_window(&self) -> crate::Result<()> {
        for size in [(60, 40), (120, 30)] {
            self.session
                .send(Command::Resize(Size::new(size.0, size.1)?))?;
            std::thread::sleep(LONGER);
        }
        // Another app is in front, then this one again.
        self.session.send(Command::Returned)?;
        self.settle();
        // Another host is on the screen, the window moves, and back.
        self.session.send(Command::Refit(Size::new(90, 50)?))?;
        std::thread::sleep(LONGER);
        self.session.send(Command::Show)?;
        self.settle();
        Ok(())
    }
}

#[test]
fn nothing_the_window_does_sizes_a_watched_tab() -> Outcome {
    let fixture = Fixture::new("keep-hidden-window", true)?;
    fixture.host.viewers().size_elsewhere(SECOND, (133, 41));
    fixture.move_window()?;
    // Both tabs were seen, so both are known here.
    fixture.show(SECOND)?;
    fixture.move_window()?;
    let viewers = fixture.host.viewers();
    assert!(viewers.attaches().iter().all(|viewer| viewer.observe));
    assert_eq!(viewers.resizes(), []);
    for terminal in ["t1", SECOND] {
        assert_eq!(fixture.sizes_asked(terminal), [], "{terminal}");
    }
    assert_eq!(viewers.size("t1"), Some(THERE));
    assert!(fixture.live().watching);
    Ok(())
}

/// The tab that was typed in had this iPad's size. Left, it is the computer's
/// again (it is watched when it comes back), so it follows no new width.
#[test]
fn a_tab_left_behind_follows_no_width() -> Outcome {
    let fixture = Fixture::new("keep-hidden-left", true)?;
    fixture.type_text("a")?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    fixture.settle();
    fixture.show(SECOND)?;
    fixture.host.sizes().clear();
    fixture.move_window()?;
    assert_eq!(fixture.sizes_asked("t1"), []);
    assert_eq!(fixture.host.viewers().size("t1"), Some(HERE));
    Ok(())
}

/// Taken here, then sized by another screen while another host was shown: it
/// is that screen's when this iPad looks again, until a key.
#[test]
fn a_taken_tab_sized_elsewhere_behind_another_host_is_given_back() -> Outcome {
    let fixture = Fixture::new("keep-hidden-behind", true)?;
    fixture.type_text("a")?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    fixture.settle();
    fixture
        .session
        .send(Command::Refit(Size::new(HERE.0, HERE.1)?))?;
    fixture.settle();
    fixture.host.sizes().clear();
    fixture.host.viewers().size_elsewhere("t1", THERE);
    std::thread::sleep(LONGER);
    fixture.session.send(Command::Show)?;
    wait("watched again", || fixture.live().watching);
    std::thread::sleep(LONGER);
    assert_eq!(fixture.sizes_asked("t1"), []);
    assert_eq!(fixture.host.viewers().size("t1"), Some(THERE));
    Ok(())
}

/// The same when it was another app that was in front meanwhile: a return
/// takes back the sizes of this iPad's own tabs, not of the computer's.
#[test]
fn a_return_does_not_take_the_computers_tab_again() -> Outcome {
    let fixture = Fixture::new("keep-hidden-return", true)?;
    fixture.type_text("a")?;
    wait("the iPad's size", || fixture.frame() == Some(HERE));
    fixture.settle();
    fixture.host.sizes().clear();
    fixture.host.viewers().size_elsewhere("t1", THERE);
    fixture.session.send(Command::Returned)?;
    wait("watched again", || fixture.live().watching);
    std::thread::sleep(LONGER);
    assert_eq!(fixture.sizes_asked("t1"), []);
    assert_eq!(fixture.host.viewers().size("t1"), Some(THERE));
    Ok(())
}

/// A host connected in the background attaches nothing, and only watches once
/// it is shown.
#[test]
fn a_host_nobody_saw_yet_is_watched_when_it_is_shown() -> Outcome {
    let name = "keep-hidden-unseen";
    rule(name).store(true, Ordering::Release);
    let host = host()?;
    let inbox = Arc::new(Mutex::new(Live::default()));
    let column = Mailbox::detached().unseen();
    let (session, wire) = session(&host, name, &inbox, 1, column, Probe::default())?;
    let fixture = Fixture {
        host,
        session,
        inbox,
        wire,
    };
    wait("connected", || fixture.live().connected);
    fixture.session.send(Command::Refit(Size::new(90, 50)?))?;
    std::thread::sleep(LONGER);
    let viewers = fixture.host.viewers();
    assert!(viewers.attaches().is_empty(), "{:?}", viewers.attaches());
    fixture.session.note_size(Size::new(HERE.0, HERE.1)?);
    fixture.session.send(Command::Show)?;
    wait("the computer's screen", || fixture.frame() == Some(THERE));
    fixture.move_window()?;
    assert!(viewers.attaches().iter().all(|viewer| viewer.observe));
    assert_eq!(fixture.sizes_asked("t1"), []);
    assert_eq!(viewers.size("t1"), Some(THERE));
    // The first key takes it, at the size the window has now.
    fixture.type_text("a")?;
    wait("the iPad's size", || !fixture.live().watching);
    assert!(!fixture.sizes_asked("t1").is_empty());
    Ok(())
}

/// A watched tab is drawn small to show all of it. A host behind it still
/// gets the size it would have there, with this iPad's own cell.
#[gpui::test]
fn a_host_behind_a_watched_tab_is_sized_by_the_ipads_own_cell(cx: &mut TestAppContext) {
    use crate::shell::HerdrKind;
    use sheprd_client::protocol::ClientMessage;
    let name = "keep-hidden-cell";
    rule(name).store(true, Ordering::Release);
    let host = host().unwrap_or_else(|e| panic!("host: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(points(px(1100.), px(800.)));
    let (client, behind) =
        crate::mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host_kind("behind", HerdrKind::Herdr1);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    poll(&view, cx, "the first host", |this| frame(this).is_some());
    let _wire = view.update(cx, |this, _| {
        this.select_host_kind(name, HerdrKind::Herdr2);
        let generation = this.terminal.link.reset_for_core();
        this.terminal.core_mode = true;
        this.terminal.open = true;
        let column = this.shell.single_pane.mailbox();
        let inbox = this.terminal.link.inbox.clone();
        let started = session(&host, name, &inbox, generation, column, Probe::default());
        let (session, wire) = started.unwrap_or_else(|e| panic!("session: {e}"));
        this.terminal.core = Some(session);
        wire
    });
    poll(&view, cx, "the computer's tab", |this| {
        frame(this) == Some(THERE) && this.terminal.live.watching && this.terminal.size.is_some()
    });
    cx.simulate_resize(points(px(1000.), px(700.)));
    crate::terminal_view::settle::settled(cx);
    let own = view.read_with(cx, |this, _| {
        let terminal = &this.terminal;
        assert!(terminal.geometry.cell_width < terminal.own_cell().0);
        terminal.size.map(|size| size.surface_size)
    });
    let mut last = None;
    while let Ok(message) = behind.recv_timeout(Duration::from_millis(300)) {
        if let ClientMessage::ClientShellResize { surface_size, .. } = message {
            last = Some(surface_size);
        }
    }
    assert!(own.is_some());
    assert_eq!(last, own);
    assert!(host.viewers().resizes().is_empty());
}
