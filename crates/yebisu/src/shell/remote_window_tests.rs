//! The remote window in the app: whose keys they are, what the terminal behind
//! it gets, and what the app's phases do to the link.
use super::*;
use crate::{
    mock_peer,
    remote_scene::tests::{
        stage::{at, network},
        support::{self, Host, Outcome, PATIENCE},
    },
    shell::footer::keys::KeyOwner,
};
use gpui::{
    Bounds, ClipboardItem, EntityInputHandler as _, Modifiers, Pixels, Point, ScrollDelta,
    ScrollEvent, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, point, px,
    size,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::{
    cell::RefCell,
    os::unix::net::UnixStream,
    sync::mpsc,
    time::{Duration, Instant},
};
use yebisu_scene_client::Fault;
use yebisu_scene_wire::{ClientControl, HostControl, Notes};

const HOST: &str = "sandbox";

/// The app with a Herdr 1 terminal, and the end of a network for remote windows.
struct App<'a> {
    view: Entity<Smoke>,
    cx: &'a mut VisualTestContext,
    wire: mpsc::Receiver<ClientMessage>,
    hosts: mpsc::Receiver<UnixStream>,
}

impl<'a> App<'a> {
    fn new(cx: &'a mut TestAppContext) -> Outcome<Self> {
        cx.executor().allow_parking();
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(size(px(1200.0), px(1000.0)));
        cx.update(|window, _| window.activate_window());
        let (client, wire) = mock_peer::connect_recorded(1)?;
        let (dial, hosts) = network();
        let dial = RefCell::new(Some(dial));
        view.update(cx, |this, _| {
            this.setup.hosts = vec![HOST.into()];
            this.select_host(HOST);
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
            this.shell.remote_window.dial = Some(Box::new(move |host| {
                assert_eq!(host, HOST);
                dial.borrow_mut()
                    .take()
                    .unwrap_or_else(|| Box::new(|| Err(Fault::Unreachable)))
            }));
        });
        let mut app = Self {
            view,
            cx,
            wire,
            hosts,
        };
        app.until("the terminal", |this| {
            this.terminal.live.surface.is_some() && this.handoff.stamp.is_some()
        })?;
        Ok(app)
    }

    fn until(&mut self, what: &str, done: impl Fn(&Smoke) -> bool) -> Outcome {
        let end = Instant::now() + PATIENCE;
        loop {
            self.cx.run_until_parked();
            let ready = self.view.update(self.cx, |this, cx| {
                this.poll_terminal(cx);
                done(this)
            });
            if ready {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("never: {what}").into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn act<T>(&mut self, act: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>) -> T) -> T {
        let view = self.view.clone();
        let done = self
            .cx
            .update(|window, cx| view.update(cx, |this, cx| act(this, window, cx)));
        self.cx.run_until_parked();
        done
    }

    fn open(&mut self) -> Outcome<Host> {
        self.act(|this, window, cx| this.open_remote_window(HOST, window, cx));
        let mut host = support::arrival(&self.hosts)?;
        host.greet()?;
        self.show(&mut host, 1)?;
        Ok(host)
    }

    fn show(&mut self, host: &mut Host, shade: u8) -> Outcome {
        host.wait_ready()?;
        let viewport = host.encoder.as_ref().ok_or("no hello")?.viewport();
        let picture = support::picture(1, viewport, shade, 4);
        let bytes = host.encode(&picture, &Notes::default())?;
        host.write(&bytes)?;
        let surface = self.surface()?;
        let end = Instant::now() + PATIENCE;
        while surface.read_with(self.cx, |this, _| this.shade()) != Some(shade) {
            if Instant::now() > end {
                return Err("no picture".into());
            }
            self.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    fn surface(&mut self) -> Outcome<Entity<RemoteSurface>> {
        let surface = self
            .view
            .read_with(self.cx, |this, _| this.remote_surface().cloned());
        Ok(surface.ok_or("no remote window")?)
    }

    /// A key goes through GPUI's dispatch, and what it types through the input
    /// handler that has the focus, as UIKit does it.
    fn letter(&mut self, key: &str) {
        self.send_held();
        self.cx.simulate_keystrokes(key);
        self.send_held();
    }

    /// Every drawing asks the peer for the window's size, and the terminal holds
    /// what is typed until the peer has it. This peer keeps its size.
    fn send_held(&mut self) {
        self.act(|this, _, _| {
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.flush_terminal();
        });
    }

    /// Everything the terminal's peer has got until now.
    fn typed(&mut self) -> Vec<ClientPaneInputEvent> {
        // The writer is another thread; its queue is short.
        std::thread::sleep(Duration::from_millis(60));
        let mut events = Vec::new();
        while let Ok(message) = self.wire.try_recv() {
            if let ClientMessage::ClientShellPaneInput { events: new, .. } = message {
                events.extend(new);
            }
        }
        events
    }

    /// Everything up to this text, which has to come. The peer gets it in the
    /// order it was sent, so what is not among it was never sent before it.
    fn typed_until(&mut self, text: &str) -> Outcome<Vec<ClientPaneInputEvent>> {
        let wanted = ClientPaneInputEvent::TextCommit(text.into());
        let end = Instant::now() + PATIENCE;
        let mut events = Vec::new();
        while !events.contains(&wanted) {
            if Instant::now() > end {
                return Err(format!("no {text} for the terminal: {events:?}").into());
            }
            self.send_held();
            events.extend(self.typed());
        }
        Ok(events)
    }

    fn phase(&mut self, phase: AppLifecyclePhase) {
        self.act(|this, _, cx| this.lifecycle(phase, cx));
    }
}

fn key_of(control: ClientControl) -> Outcome<String> {
    match control {
        ClientControl::KeyDown { key, .. } => Ok(key),
        other => Err(format!("no key: {other:?}").into()),
    }
}

#[test]
fn the_terminal_hears_nothing_while_a_remote_window_is_open() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    app.letter("a");
    app.typed_until("a")?;

    let fenced = |app: &mut App| app.act(|this, _, _| this.terminal.input.requires_gesture());
    assert!(!fenced(&mut app));
    let mut host = app.open()?;
    assert_eq!(
        app.act(|this, _, _| (this.key_owner(), this.terminal_owns_text_input())),
        (KeyOwner::RemoteWindow, false)
    );
    // What was half typed there is over, and a late end of it is refused.
    assert!(fenced(&mut app));
    app.typed();
    app.letter("b");
    app.cx.simulate_keystrokes("ctrl-c enter");
    app.cx
        .simulate_click(at(200.0, 200.0), Modifiers::default());
    app.cx.simulate_event(ScrollEvent {
        position: at(200.0, 200.0),
        delta: ScrollDelta::Lines(point(0.0, -3.0)),
        ..ScrollEvent::default()
    });
    // A text that UIKit still had for the terminal.
    app.act(|this, window, cx| this.replace_text_in_range(None, "late", window, cx));
    assert_eq!(app.typed(), [], "not one of them");
    assert_eq!(key_of(host.control()?)?, "b");

    // Closed, the terminal has them again, without a tap.
    app.act(|this, window, cx| this.close_remote_window(window, cx));
    assert!(app.act(|this, window, _| this.terminal_focus.is_focused(window)));
    assert_eq!(app.act(|this, _, _| this.key_owner()), KeyOwner::Terminal);
    // The fence of the takeover opens with a fresh key press, as after a sheet.
    app.cx.simulate_keystrokes("left");
    app.letter("c");
    let typed = app.typed_until("c")?;
    let texts = typed
        .iter()
        .filter(|event| matches!(event, ClientPaneInputEvent::TextCommit(_)));
    assert_eq!(texts.count(), 1, "{typed:?}");
    // The link has ended.
    let end = loop {
        if let Err(error) = host.next() {
            break error.to_string();
        }
    };
    assert_eq!(end, "the client left");
    Ok(())
}

/// The way of a key to the terminal must not grow with this feature.
#[test]
fn typing_in_a_terminal_costs_nothing_while_no_remote_window_is_open() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    for _ in 0..30 {
        app.letter("x");
    }
    app.typed_until("x")?;
    let state = |this: &mut Smoke| {
        let remote = &this.shell.remote_window;
        (remote.work, remote.open.is_some())
    };
    assert_eq!(app.act(|this, _, _| state(this)), (0, false));
    assert!(app.hosts.try_recv().is_err(), "nobody was dialled");
    // The app's phases have nothing to do for it either.
    app.phase(AppLifecyclePhase::Inactive);
    app.phase(AppLifecyclePhase::Active);
    assert_eq!(app.act(|this, _, _| state(this)), (0, false));
    Ok(())
}

/// A notice of the host is for a moment above the picture, not above the keys.
/// In a narrow window they take more room than the terminal's status bar.
#[test]
fn a_notice_does_not_cover_the_key_row() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let _host = app.open()?;
    app.cx.simulate_resize(size(px(400.0), px(1000.0)));
    let surface = app.surface()?;
    surface.update(app.cx, |_, cx| {
        let text = "The host's window asked for a file.".to_owned();
        cx.emit(SurfaceEvent::Notice(text));
    });
    app.act(|_, _, cx| cx.notify());
    let panel = app.cx.debug_bounds("notification-panel");
    let panel = panel.ok_or("no notice")?;
    let keys = app.cx.debug_bounds("remote-keys").ok_or("no row")?;
    assert!(panel.bottom() <= keys.top(), "{panel:?} {keys:?}");
    assert!(panel.size.height > px(0.0) && panel.top() > px(44.0));
    Ok(())
}

/// Programs in the terminal behind it go on printing.
#[test]
fn output_behind_the_window_does_not_paint_it_again() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let mut host = app.open()?;
    let surface = app.surface()?;
    app.act(|_, _, cx| cx.notify());
    let paints = |app: &mut App| surface.read_with(app.cx, |this, _| this.painted());
    let before = paints(&mut app);
    let frames = app.act(|this, _, _| this.shell.remote_window.work);
    for _ in 0..10 {
        app.act(|_, _, cx| cx.notify());
    }
    assert!(app.act(|this, _, _| this.shell.remote_window.work) >= frames + 10);
    assert_eq!(paints(&mut app), before);
    app.show(&mut host, 9)?;
    assert_eq!(paints(&mut app), before + 1);
    Ok(())
}

#[test]
fn a_sheet_over_it_has_the_keys_and_gives_them_back() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let mut host = app.open()?;
    app.act(|this, window, cx| this.begin_settings_modal(window, cx));
    app.cx.simulate_keystrokes("x");
    app.act(|this, window, cx| this.end_settings_modal(window, cx));
    app.cx.simulate_keystrokes("y");
    assert_eq!(key_of(host.control()?)?, "y", "x was for the sheet");
    Ok(())
}

/// Keys that yebisu takes elsewhere belong to the host's window here.
#[test]
fn zoom_and_settings_keys_go_to_the_host() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let mut host = app.open()?;
    // With this option yebisu listens for Settings' key before anything else.
    app.act(|this, _, _| this.actions.herdr_prefix = true);
    for key in ["=", "-", ","] {
        app.cx.simulate_keystrokes(&format!("cmd-{key}"));
        let heard = loop {
            if let control @ ClientControl::KeyDown { .. } = host.control()? {
                break key_of(control)?;
            }
        };
        assert_eq!(heard, key);
    }
    let (zoom, settings) = app.act(|this, _, _| (this.text_scale.in_force, this.settings_modal));
    assert_eq!((zoom, settings), (1.0, false));
    Ok(())
}

#[test]
fn it_opens_only_over_the_terminal_and_only_for_a_saved_host() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    app.act(|this, window, cx| this.open_remote_window("somebody else", window, cx));
    assert!(!app.act(|this, _, _| this.remote_window_open()));
    app.act(|this, window, cx| {
        this.begin_settings_modal(window, cx);
        this.open_remote_window(HOST, window, cx);
        assert!(!this.remote_window_open());
        this.end_settings_modal(window, cx);
    });
    app.open()?;
    let first = app.surface()?;
    app.act(|this, window, cx| this.open_remote_window(HOST, window, cx));
    assert_eq!(app.surface()?, first, "one at a time");
    Ok(())
}

/// The stand-in for the time that iPadOS grants is for host tests only.
#[cfg(not(target_os = "ios"))]
#[test]
fn the_phases_of_the_app_reach_the_link() -> Outcome {
    use yebisu_scene_client::Status;
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    app.act(|this, _, _| {
        this.on_mac = false;
        this.grace.begin = crate::grace::seams::granted;
        this.grace.now = crate::grace::seams::now;
    });
    let mut host = app.open()?;
    // The system leaves the app some time, in which nobody looks.
    app.phase(AppLifecyclePhase::Inactive);
    app.phase(AppLifecyclePhase::Background);
    assert_eq!(
        host.control()?,
        ClientControl::Visible { win: 1, on: false }
    );
    app.phase(AppLifecyclePhase::Foreground);
    app.phase(AppLifecyclePhase::Active);
    assert_eq!(host.control()?, ClientControl::Visible { win: 1, on: true });

    app.phase(AppLifecyclePhase::Background);
    app.cx.executor().advance_clock(crate::grace::GRACE);
    app.cx.run_until_parked();
    let surface = app.surface()?;
    let status = |app: &mut App| surface.read_with(app.cx, |this, _| this.status());
    let end = Instant::now() + PATIENCE;
    while status(&mut app) != Status::Paused {
        assert!(Instant::now() < end, "it was not paused");
        app.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(1));
    }
    app.phase(AppLifecyclePhase::Foreground);
    app.phase(AppLifecyclePhase::Active);
    let mut host = support::arrival(&app.hosts)?;
    host.greet()?;
    app.show(&mut host, 4)
}

/// Settings, Connection: a window that is open goes at once, none opens, and the
/// menu says why.
#[test]
fn settings_can_turn_desktop_windows_off() -> Outcome {
    use crate::shell::host_menus::{HostMenuItem, MenuItemId, host_long_press};
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    app.open()?;
    app.act(|this, window, cx| this.begin_settings_modal(window, cx));
    app.act(|this, _, cx| {
        this.shell.remote_window.is_off = true;
        cx.notify();
    });
    assert!(!app.act(|this, _, _| this.remote_window_open()));
    app.act(|this, window, cx| this.end_settings_modal(window, cx));
    assert!(app.act(|this, window, _| this.terminal_focus.is_focused(window)));
    let opens = app.act(|this, window, cx| {
        this.open_remote_window(HOST, window, cx);
        this.remote_window_open()
    });
    assert!(!opens, "not even until the next frame");
    let entry = app.act(|this, _, _| {
        let entries = host_long_press(&this.menu_chrome_state());
        let desktop = MenuItemId::Host(HostMenuItem::DesktopWindow);
        entries.into_iter().find(|entry| entry.item == desktop)
    });
    let entry = entry.ok_or("no menu item")?;
    assert_eq!(
        (entry.enabled, entry.reason),
        (false, Some("Turned off in Settings"))
    );
    Ok(())
}

/// A sheet over the gallery gives the keys back to it, not to the window below.
#[cfg(feature = "gallery-list")]
#[test]
fn a_sheet_over_the_gallery_gives_the_keys_back_to_it() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let mut host = app.open()?;
    let at = app.cx.debug_bounds("remote-gallery").ok_or("no button")?;
    app.cx.simulate_click(at.center(), Modifiers::default());
    assert!(app.cx.debug_bounds("gallery-panel").is_some());
    app.act(|this, window, cx| this.begin_settings_modal(window, cx));
    app.act(|this, window, cx| this.end_settings_modal(window, cx));
    app.cx.simulate_keystrokes("x");
    app.cx.simulate_keystrokes("escape");
    assert!(app.cx.debug_bounds("gallery-panel").is_none());
    app.cx.simulate_keystrokes("y");
    let heard = loop {
        if let control @ ClientControl::KeyDown { .. } = host.control()? {
            break key_of(control)?;
        }
    };
    assert_eq!(heard, "y", "x was for the gallery");
    app.act(|this, window, cx| this.close_remote_window(window, cx));
    assert!(app.act(|this, window, _| this.terminal_focus.is_focused(window)));
    Ok(())
}

/// Words of the host for the note that lies over everything.
fn notice(words: &str) -> HostControl {
    HostControl::Notify {
        tag: String::new(),
        title: words.to_owned(),
        body: String::new(),
    }
}

impl App<'_> {
    /// Until something of this name is on the screen.
    fn drawn(&mut self, name: &'static str) -> Outcome<Bounds<Pixels>> {
        let end = Instant::now() + PATIENCE;
        loop {
            self.cx.run_until_parked();
            self.act(|_, _, cx| cx.notify());
            if let Some(bounds) = self.cx.debug_bounds(name) {
                return Ok(bounds);
            }
            if Instant::now() > end {
                return Err(format!("never drawn: {name}").into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The person reads, and then taps there.
    fn read_and_tap(&mut self, at: Point<Pixels>) {
        for (phase, before) in [(TouchPhase::Started, 700), (TouchPhase::Ended, 30)] {
            self.cx
                .executor()
                .advance_clock(Duration::from_millis(before));
            self.cx.run_until_parked();
            self.cx.simulate_event(TouchEvent {
                id: TouchId(1),
                phase,
                position: at,
                predicted_position: None,
                force: None,
            });
            self.cx.run_until_parked();
        }
    }

    /// Everything that the host heard so far.
    fn heard(&mut self, host: &mut Host) -> Outcome<Vec<ClientControl>> {
        let mark = ClientControl::Leave { win: 4_000 };
        let surface = self.surface()?;
        let sent = surface.read_with(self.cx, |this, _| this.say_to_host(mark.clone()));
        sent.ok_or("no uplink")??;
        let mut heard = Vec::new();
        loop {
            match host.control()? {
                control if control == mark => return Ok(heard),
                control => heard.push(control),
            }
        }
    }
}

/// They would say what the button under them is for.
#[test]
fn words_of_the_host_wait_until_its_question_is_answered() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let mut host = app.open()?;
    app.cx
        .write_to_clipboard(ClipboardItem::new_string("a code".into()));
    host.say(&HostControl::ClipboardRead { id: 7 })?;
    let no = app.drawn("remote-answer-no")?;
    host.say(&notice("The screen is stuck. Tap here to go on."))?;
    // The next picture is there, so the words before it have been heard.
    app.show(&mut host, 2)?;
    app.act(|_, _, cx| cx.notify());
    assert!(app.cx.debug_bounds("notification-panel").is_none());
    app.read_and_tap(no.center());
    let answer = ClientControl::Clipboard { id: 7, text: None };
    assert!(app.heard(&mut host)?.contains(&answer));
    app.drawn("notification-panel")?;
    Ok(())
}

#[test]
fn a_question_under_a_note_is_not_read() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let mut host = app.open()?;
    app.cx
        .write_to_clipboard(ClipboardItem::new_string("a code".into()));
    host.say(&notice("Tap here"))?;
    app.drawn("notification-panel")?;
    host.say(&HostControl::ClipboardRead { id: 7 })?;
    let yes = app.drawn("remote-answer-yes")?;
    app.read_and_tap(yes.center());
    let heard = app.heard(&mut host)?;
    let answers = |heard: &[ClientControl]| {
        let is_answer = |one: &&ClientControl| matches!(one, ClientControl::Clipboard { .. });
        heard.iter().filter(is_answer).count()
    };
    assert_eq!(answers(&heard), 0, "{heard:?}");
    // The note goes, and the question is read from then on.
    app.act(|this, _, cx| {
        this.notifications.set_status("");
        cx.notify();
    });
    app.read_and_tap(yes.center());
    let heard = app.heard(&mut host)?;
    assert_eq!(answers(&heard), 1, "{heard:?}");
    Ok(())
}

#[test]
fn a_note_of_the_host_stays_small_and_takes_the_fingers_on_it() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let mut host = app.open()?;
    host.say(&notice(&"Tap here to go on. ".repeat(60)))?;
    let note = app.drawn("notification-panel")?;
    assert!(note.size.height <= px(140.0), "{note:?}");
    app.heard(&mut host)?;
    app.read_and_tap(note.center());
    let heard = app.heard(&mut host)?;
    let is_press = |one: &ClientControl| matches!(one, ClientControl::Press { .. });
    assert!(!heard.iter().any(is_press), "{heard:?}");
    // Beside it the picture hears them.
    app.read_and_tap(point(note.left() - px(20.0), note.center().y));
    let heard = app.heard(&mut host)?;
    assert!(heard.iter().any(is_press), "{heard:?}");
    Ok(())
}

#[test]
fn a_press_on_a_note_of_the_host_tells_the_host() -> Outcome {
    let mut cx = TestAppContext::single();
    let mut app = App::new(&mut cx)?;
    let mut host = app.open()?;
    let notify = |tag: &str| HostControl::Notify {
        tag: tag.to_owned(),
        title: "The build is done".to_owned(),
        body: String::new(),
    };
    let opened = |tag: &str| ClientControl::NotifyOpen {
        tag: tag.to_owned(),
    };
    host.say(&notify("build"))?;
    let note = app.drawn("notification-panel")?;
    app.read_and_tap(note.center());
    assert!(app.heard(&mut host)?.contains(&opened("build")));
    assert!(app.cx.debug_bounds("notification-panel").is_none());
    // It is over, and then another one is true.
    host.say(&notify("old"))?;
    app.drawn("notification-panel")?;
    host.say(&HostControl::NotifyEnd {
        tag: "old".to_owned(),
    })?;
    app.show(&mut host, 2)?;
    app.act(|_, _, cx| cx.notify());
    assert!(app.cx.debug_bounds("notification-panel").is_none());
    // The app is behind: iPadOS has it, if the person wants that.
    app.act(|this, _, _| {
        this.notifications.policy.route = crate::notifications::Route::System;
        this.notifications.active = false;
    });
    host.say(&notify("late"))?;
    app.show(&mut host, 3)?;
    assert!(app.cx.debug_bounds("notification-panel").is_none());
    let tag = app.act(|this, _, _| this.posted_for_host().into_iter().next());
    let tag = tag.ok_or("nothing was posted")?;
    app.act(|this, _, cx| this.open_notification(&tag, false, cx));
    assert!(app.heard(&mut host)?.contains(&opened("late")));
    // With the window everything of it goes.
    host.say(&notify("gone"))?;
    app.show(&mut host, 4)?;
    app.act(|this, window, cx| this.close_remote_window(window, cx));
    assert!(app.act(|this, _, _| this.posted_for_host()).is_empty());
    Ok(())
}
