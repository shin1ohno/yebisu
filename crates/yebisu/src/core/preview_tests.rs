//! Previews attach as observers only, never resize, and go when nobody looks.
use super::*;
use crate::{
    core::{Command, Session, status::PollPlan},
    shell::single_pane::{ColumnMetrics, Mailbox},
};
use sheprd_backend::ClientPaneInputEvent;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn text(frame: &FrameData) -> String {
    frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect()
}

/// A session with `t1` on the screen and `t2` elsewhere, and the attaches
/// and resizes its core receives.
struct Fixture {
    session: Session,
    host: crate::core_mock::Host,
    inbox: Arc<Mutex<Live>>,
    wire: mpsc::Receiver<(u32, Vec<u8>)>,
}

fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let host = crate::core_mock::Host::default();
    let (backend, wire) = host.recorded(false)?;
    let inbox = Arc::new(Mutex::new(Live::default()));
    let column = Mailbox::detached();
    column.publish(Some(ColumnMetrics {
        width: 800.,
        height: 600.,
        cell_width: 8.,
        cell_height: 16.,
        scale: 1.,
        focus_only: false,
        margin: Default::default(),
    }));
    let session = Session::start_with(
        "preview-host".into(),
        1,
        inbox.clone(),
        move || Ok(backend),
        None,
        column,
        PollPlan::default(),
    )?;
    let shown = inbox.clone();
    wait("the first frame", || {
        shown.lock().is_ok_and(|live| live.connected)
    });
    Ok(Fixture {
        session,
        host,
        inbox,
        wire,
    })
}

/// (a) of the design: opening a map sends `observe: true` attaches only, and
/// nothing on the attached channels: no RESIZE, no focus, no input.
#[test]
fn a_watched_terminal_is_attached_as_an_observer_and_never_resized() -> Outcome {
    let fixture = fixture()?;
    let before = fixture.host.viewers().attaches().len();
    fixture
        .session
        .previews()
        .want(vec!["t2".into()], Vec::new());
    wait("the preview", || {
        fixture
            .session
            .previews()
            .latest()
            .screens
            .get("t2")
            .is_some_and(|preview| text(&preview.frame).contains("pane"))
    });
    let attaches = fixture.host.viewers().attaches().split_off(before);
    assert_eq!(attaches.len(), 1, "{attaches:?}");
    assert_eq!(attaches[0].terminal, "t2");
    assert!(attaches[0].observe, "{attaches:?}");
    assert_eq!(attaches[0].history, 0);
    let channel = attaches[0].channel;
    // The screen on the iPad keeps working and resizing its own tab.
    fixture.session.send(Command::Resize(Size::new(70, 20)?))?;
    wait("the resize of the open tab", || {
        fixture
            .host
            .viewers()
            .resizes()
            .iter()
            .any(|(_, size)| *size == (70, 20))
    });
    assert!(
        fixture
            .host
            .viewers()
            .resizes()
            .iter()
            .all(|(on, _)| *on != channel),
        "{:?}",
        fixture.host.viewers().resizes()
    );
    assert!(
        fixture.wire.try_iter().all(|(on, _)| on != channel),
        "nothing is written to a watched terminal"
    );
    // Nobody looks: the attachment ends.
    fixture.session.previews().want(Vec::new(), Vec::new());
    wait("the detach", || fixture.host.viewers().detached(channel));
    assert!(fixture.session.previews().latest().screens.is_empty());
    Ok(())
}

/// The panes of the tab on the screen are copied from the worker: a map of
/// it opens no attachment at all.
#[test]
fn the_tab_on_the_screen_needs_no_attachment() -> Outcome {
    let fixture = fixture()?;
    let before = fixture.host.viewers().attaches().len();
    let drawn = fixture
        .inbox
        .lock()
        .ok()
        .and_then(|live| live.snapshot.as_ref()?.focused_pane_id.clone())
        .ok_or("focused")?;
    fixture
        .session
        .previews()
        .want(Vec::new(), vec![drawn.clone()]);
    wait("the copy", || {
        fixture
            .session
            .previews()
            .latest()
            .screens
            .contains_key(&drawn)
    });
    // It is live: what is typed there shows in the copy.
    let destination = fixture
        .inbox
        .lock()
        .ok()
        .and_then(|live| crate::terminal_input::destination(&live, 1))
        .ok_or("destination")?;
    fixture.session.send(Command::Input(
        destination,
        ClientPaneInputEvent::Paste("seen-in-the-map".into()),
    ))?;
    wait("the typed text", || {
        fixture
            .session
            .previews()
            .latest()
            .screens
            .get(&drawn)
            .is_some_and(|preview| text(&preview.frame).contains("seen-in-the-map"))
    });
    assert_eq!(fixture.host.viewers().attaches().len(), before);
    Ok(())
}

/// A terminal that cannot be watched is a plain tile; the session goes on.
#[test]
fn a_preview_that_fails_ends_nothing_else() -> Outcome {
    let fixture = fixture()?;
    fixture.host.viewers().refuse_observers(true);
    fixture
        .session
        .previews()
        .want(vec!["t2".into()], Vec::new());
    wait("the refusal", || {
        fixture.session.previews().latest().failed.contains("t2")
    });
    assert!(!fixture.session.finished());
    fixture.host.viewers().refuse_observers(false);
    fixture.session.previews().want(Vec::new(), Vec::new());
    fixture
        .session
        .previews()
        .want(vec!["t2".into()], Vec::new());
    wait("another try", || {
        fixture
            .session
            .previews()
            .latest()
            .screens
            .contains_key("t2")
    });
    Ok(())
}

#[test]
fn at_most_eight_terminals_are_watched() {
    let mailbox = PreviewMailbox::default();
    mailbox.want((0..20).map(|n| format!("t{n}")).collect(), Vec::new());
    assert_eq!(mailbox.wanted(true).1.len(), WATCHED);
}

/// A preview has the size the terminal has on the computer, follows it when
/// it changes there, and never sets it.
#[test]
fn a_preview_follows_the_size_the_computer_gives() -> Outcome {
    let fixture = fixture()?;
    let viewers = fixture.host.viewers();
    viewers.size_elsewhere("t2", (197, 53));
    fixture
        .session
        .previews()
        .want(vec!["t2".into()], Vec::new());
    let size = || {
        let shown = fixture.session.previews().latest();
        let frame = &shown.screens.get("t2")?.frame;
        Some((frame.width, frame.height))
    };
    wait("the computer's size", || size() == Some((197, 53)));
    viewers.size_elsewhere("t2", (120, 40));
    wait("its new size", || size() == Some((120, 40)));
    assert_eq!(viewers.size("t2"), Some((120, 40)));
    Ok(())
}

/// A terminal of one column with Japanese text in it is a preview like any
/// other, and the ones beside it keep moving.
#[test]
fn a_terminal_of_one_column_ends_no_preview() -> Outcome {
    let fixture = fixture()?;
    let viewers = fixture.host.viewers();
    viewers.size_elsewhere("t2", (80, 24));
    fixture
        .session
        .previews()
        .want(vec!["t2".into()], Vec::new());
    let width = || {
        let shown = fixture.session.previews().latest();
        Some(shown.screens.get("t2")?.frame.width)
    };
    for cols in [80, 1, 60] {
        viewers.size_elsewhere("t2", (cols, 24));
        wait("the size", || width() == Some(cols.max(2)));
    }
    Ok(())
}
