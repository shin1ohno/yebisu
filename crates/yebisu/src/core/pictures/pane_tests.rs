//! Pictures in a tab whose panes come and go, through the real worker.
use crate::{
    core::{Command, Session, status},
    core_mock::Host,
    live::Live,
    settings::pictures::Switch,
    shell::single_pane::{ColumnMetrics, Mailbox},
};
use sheprd_backend::Size;
use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

const PICTURE: &str = "\x1b_Ga=T,f=24,s=1,v=1,c=3,r=2;AAAA\x1b\\";
const QUERY: &str = "\x1b_Ga=q,i=31,f=24,s=1,v=1;AAAA\x1b\\";
const ANSWER: &[u8] = b"\x1b_Gi=31;OK\x1b\\";
const MISSING: &str = "Pictures printed earlier are not shown again";
/// Longer than the silence that ends a first paint.
const QUIET: Duration = Duration::from_millis(500);

struct Rig {
    host: Host,
    session: Session,
    inbox: Arc<Mutex<Live>>,
    wire: mpsc::Receiver<(u32, Vec<u8>)>,
    pictures: Switch,
}

impl Rig {
    fn start(name: &str) -> Self {
        Self::set(name, true)
    }

    /// With Pictures in Herdr 2 terminals on or off in Settings.
    fn set(name: &str, on: bool) -> Self {
        let column = Mailbox::detached();
        column.publish(Some(ColumnMetrics {
            width: 800.,
            height: 480.,
            cell_width: 10.,
            cell_height: 20.,
            scale: 2.,
            focus_only: false,
            margin: Default::default(),
        }));
        let pictures = column.pictures.clone();
        pictures.set(on);
        let host = Host::default();
        host.viewers().alone();
        host.set_live(&[]);
        let (backend, wire) = host.recorded(false).unwrap_or_else(|e| panic!("mock: {e}"));
        let inbox = Arc::new(Mutex::new(Live::default()));
        let session = Session::start_with(
            name.into(),
            3,
            inbox.clone(),
            move || Ok(backend),
            None,
            column,
            status::PollPlan {
                source: status::StatusSource::Core,
                period: Duration::from_millis(50),
            },
        )
        .unwrap_or_else(|e| panic!("start: {e}"));
        session.show(true);
        let rig = Self {
            host,
            session,
            inbox,
            wire,
            pictures,
        };
        rig.send(Command::Resize(
            Size::new(80, 24).unwrap_or_else(|e| panic!("size: {e}")),
        ));
        rig.until("the first tab", |live| panes(live) == ["t1"]);
        rig
    }

    /// As `start`, with `box/t7`, of another machine, and `t2` in the tab.
    fn with_box(name: &str) -> Self {
        let rig = Self::start(name);
        rig.host.set_live(&["t1", "box/t7"]);
        rig.send(Command::FocusAddress("box/t7".into()));
        rig.until("the tab of box", |live| panes(live) == ["box/t7"]);
        rig.send(Command::Split);
        rig.until("the split", |live| panes(live) == ["box/t7", "t2"]);
        rig
    }

    fn live<T>(&self, read: impl FnOnce(&Live) -> T) -> T {
        read(&self.inbox.lock().unwrap_or_else(PoisonError::into_inner))
    }

    #[track_caller]
    fn until(&self, what: &str, done: impl Fn(&Live) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.live(&done) {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?} {:?} {:?}",
                self.live(|live| live.status.clone()),
                self.live(pictures),
                self.live(text),
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn send(&self, command: Command) {
        self.session
            .send(command)
            .unwrap_or_else(|e| panic!("send: {e}"));
    }

    fn print(&self, terminal: &str, output: &str) {
        let history = self.host.history();
        history.deliver_fixture(terminal, output.as_bytes());
    }

    /// What reached any terminal since the last call, after a while.
    fn answers(&self) -> Vec<(String, Vec<u8>)> {
        std::thread::sleep(QUIET);
        let attaches = self.host.viewers().attaches();
        let name = |channel: u32| {
            let attached = attaches.iter().find(|viewer| viewer.channel == channel);
            attached.map_or_else(String::new, |viewer| viewer.terminal.clone())
        };
        // Channel 0 is the app's own requests.
        let wire = self.wire.try_iter().filter(|(channel, _)| *channel != 0);
        wire.map(|(channel, bytes)| (name(channel), bytes))
            .collect()
    }
}

fn text(live: &Live) -> String {
    let cells = live.surface.iter().flat_map(|surface| &surface.frame.cells);
    cells.map(|cell| cell.symbol.as_str()).collect()
}

fn panes(live: &Live) -> Vec<String> {
    let panes = live.surface.iter().flat_map(|surface| &surface.panes);
    panes.map(|pane| pane.pane_id.clone()).collect()
}

/// The pane of each picture. Each is inside the pane it names, at the cell
/// its text has there.
fn pictures(live: &Live) -> Vec<String> {
    let all = live.surface.iter().flat_map(|surface| &surface.panes);
    let all: Vec<_> = all.collect();
    live.pictures
        .iter()
        .map(|placed| {
            let pane = all.iter().find(|pane| pane.pane_id == *placed.pane_id);
            let pane = pane.unwrap_or_else(|| panic!("a picture of no pane"));
            assert_eq!(placed.clip, pane.inner_rect);
            let at = (f32::from(pane.inner_rect.x), f32::from(pane.inner_rect.y));
            assert_eq!((placed.at[0], placed.at[1]), (at.0, at.1 + 9.));
            placed.pane_id.to_string()
        })
        .collect()
}

fn at_row_ten(output: &str) -> String {
    format!("\x1b[10;1H{output}")
}

#[test]
fn f39_a_picture_stays_with_its_pane_when_panes_are_added_and_closed() {
    let rig = Rig::start("pictures-panes");
    rig.print("t1", &at_row_ten(PICTURE));
    rig.until("a picture", |live| pictures(live) == ["t1"]);
    rig.send(Command::Split);
    rig.until("the split", |live| panes(live) == ["t1", "t2"]);
    assert_eq!(rig.live(pictures), ["t1"]);
    rig.print("t2", &at_row_ten(PICTURE));
    rig.until("both", |live| pictures(live) == ["t1", "t2"]);
    // The first pane goes: the second takes its place, with its own picture.
    rig.send(Command::ClosePane("t1".into()));
    rig.until("one pane", |live| panes(live) == ["t2"]);
    assert_eq!(rig.live(pictures), ["t2"]);
    // Its program is still the one that is asked, and answers go to it.
    assert_eq!(rig.answers(), []);
    rig.print("t2", QUERY);
    assert_eq!(rig.answers(), [("t2".to_owned(), ANSWER.to_vec())]);
}

#[test]
fn f39_a_terminal_of_another_machine_shows_pictures_and_gets_its_answer() {
    let rig = Rig::with_box("pictures-box");
    rig.print("box/t7", &at_row_ten(PICTURE));
    rig.until("the picture of box", |live| pictures(live) == ["box/t7"]);
    assert_eq!(rig.answers(), []);
    rig.print("box/t7", QUERY);
    assert_eq!(rig.answers(), [("box/t7".to_owned(), ANSWER.to_vec())]);
}

/// The pane before it could not be attached: the other one's picture and
/// answer are its own, and the first shows its pictures once it is back.
#[test]
fn f39_a_pane_without_its_terminal_leaves_the_others_their_pictures() {
    let rig = Rig::with_box("pictures-absent");
    rig.send(Command::FocusAddress("t1".into()));
    rig.until("the tab of t1", |live| panes(live) == ["t1"]);
    let why = "cannot reach box: no answer within 20 s";
    rig.host.faults().refuse("terminal.attach", "box/t7", why);
    rig.send(Command::FocusAddress("t2".into()));
    rig.until("the pane says why", |live| {
        panes(live) == ["box/t7", "t2"] && text(live).contains("box is not")
    });
    rig.print("t2", &at_row_ten(PICTURE));
    rig.until("the picture of t2", |live| pictures(live) == ["t2"]);
    assert_eq!(rig.answers(), []);
    rig.print("t2", QUERY);
    assert_eq!(rig.answers(), [("t2".to_owned(), ANSWER.to_vec())]);

    rig.host.faults().allow("terminal.attach", "box/t7");
    rig.until("box is back", |live| !text(live).contains("box is not"));
    rig.print("box/t7", &at_row_ten(PICTURE));
    rig.until("both", |live| pictures(live) == ["box/t7", "t2"]);
}

/// The stream of a terminal ends while the terminal lives on: the pane keeps
/// what it shows until the new attachment paints, then says what is missing.
#[test]
fn f39_a_stream_that_comes_back_drops_the_old_pictures_and_says_so() {
    let rig = Rig::start("pictures-back");
    let line = "A LINE BESIDE THE PICTURE";
    rig.print("t1", &format!("\x1b[9;1H{line}\x1b[10;1H{PICTURE}"));
    rig.until("the picture", |live| pictures(live) == ["t1"]);
    // Nothing brings it back until the host lists it again.
    rig.host.set_live(&["t2"]);
    rig.host
        .faults()
        .runs("t1", 200, &format!("\x1b[9;1H{line}\r\nBACK"));
    rig.host.faults().close_streams("t1", "signaled");
    rig.until("the ended stream", |live| live.status.contains("ended"));
    assert_eq!(
        rig.live(pictures),
        ["t1"],
        "it went before a new screen came"
    );
    rig.host.viewers().paint_after(Duration::from_millis(500));
    rig.host.set_live(&["t1"]);
    rig.until("the new stream", |live| !live.status.contains("ended"));
    assert_eq!(rig.live(pictures), ["t1"], "it went before the new paint");
    rig.until("the new shell", |live| text(live).contains("BACK"));
    rig.until("no old picture", |live| pictures(live).is_empty());
    rig.until("the notice", |live| live.status == MISSING);
    assert_eq!(rig.answers(), []);
    rig.print("t1", QUERY);
    assert_eq!(rig.answers(), [("t1".to_owned(), ANSWER.to_vec())]);
}

/// Off in Settings, as before there were pictures: the picture is dropped,
/// nothing is asked of the host for it, and nothing is said.
#[test]
fn f39_with_pictures_off_a_terminal_is_the_pinned_one() {
    for on in [true, false] {
        let rig = Rig::set("pictures-off", on);
        let line = "A LINE BESIDE THE PICTURE";
        rig.print("t1", &format!("\x1b[9;1H{line}\x1b[10;1H{PICTURE}END"));
        rig.until("the text", |live| text(live).contains("END"));
        assert_eq!(rig.answers(), []);
        rig.print("t1", QUERY);
        assert_eq!(rig.answers().len(), usize::from(on), "{on}: an answer");
        // The pinned terminal leaves the cursor where it was.
        let at = rig.live(|live| {
            let surface = live.surface.clone().unwrap_or_else(|| panic!("no surface"));
            let cells: Vec<_> = surface
                .frame
                .cells
                .iter()
                .map(|c| c.symbol.clone())
                .collect();
            assert!(cells.iter().all(|cell| cell.len() < 8), "a mark");
            let at = cells.windows(3).position(|cells| cells.concat() == "END");
            at.map(|at| (at % usize::from(surface.frame.width), live.pictures.len()))
        });
        assert_eq!(at, Some(if on { (3, 1) } else { (0, 0) }));
        assert_eq!(rig.host.viewers().cells().is_empty(), !on, "FACTS");
        // Away and back: only the other kind has something to say.
        rig.send(Command::NewTab);
        rig.until("another tab", |live| panes(live) == ["t2"]);
        let again = format!("\x1b[9;1H{line}\r\nBACK");
        rig.host.faults().runs("t1", 100, &again);
        rig.send(Command::FocusAddress("t1".into()));
        rig.until("the first tab", |live| text(live).contains("BACK"));
        std::thread::sleep(QUIET);
        assert_eq!(rig.live(|live| live.status == MISSING), on);
    }
}

/// The choice is for tabs opened after it: the one on the screen keeps what
/// it has until it is opened again.
#[test]
fn f39_a_tab_opened_again_follows_the_choice() {
    let rig = Rig::start("pictures-switch");
    let shows = |picture: bool, what: &str| {
        rig.print("t1", &format!("\x1b[2J{}", at_row_ten(PICTURE)));
        rig.print("t1", &format!("\x1b[HDONE {what}"));
        rig.until(what, |live| text(live).contains(what));
        std::thread::sleep(QUIET);
        assert_eq!(
            rig.live(|live| pictures(live).len()),
            usize::from(picture),
            "{what}"
        );
        rig.wire.try_iter().count();
        rig.print("t1", QUERY);
        assert_eq!(rig.answers().len(), usize::from(picture), "{what}: answers");
    };
    let open_again = || {
        rig.send(Command::FocusAddress("t2".into()));
        rig.until("the other tab", |live| panes(live) == ["t2"]);
        rig.send(Command::FocusAddress("t1".into()));
        rig.until("the tab again", |live| panes(live) == ["t1"]);
    };
    rig.send(Command::NewTab);
    rig.until("the other tab", |live| panes(live) == ["t2"]);
    open_again();
    std::thread::sleep(QUIET);
    shows(true, "at first");
    rig.pictures.set(false);
    shows(true, "still open");
    open_again();
    shows(false, "opened again");
    rig.pictures.set(true);
    shows(false, "still without");
    open_again();
    std::thread::sleep(QUIET);
    shows(true, "with them again");
}

/// A preview shows no pictures and answers nothing. The cells a program
/// prints for one are blank, and with pictures off as they were before.
#[test]
fn f39_a_preview_answers_nothing_and_shows_blank_for_a_picture() {
    for on in [true, false] {
        let rig = Rig::set("pictures-preview", on);
        rig.host.set_live(&["t1", "t2"]);
        rig.session.previews().want(vec!["t2".into()], Vec::new());
        let shows = |what: &str| {
            let screens = rig.session.previews().latest().screens;
            screens.get("t2").is_some_and(|preview| {
                let cells = preview.frame.cells.iter();
                cells
                    .map(|c| c.symbol.as_str())
                    .collect::<String>()
                    .contains(what)
            })
        };
        rig.until("the preview", |_| shows("pane"));
        rig.print("t2", QUERY);
        rig.print("t2", "\x1b[HA\u{10eeee}\u{305}B");
        let expected = if on { "A B" } else { "A\u{10eeee}\u{305}B" };
        rig.until("the cell of a picture", |_| shows(expected));
        assert_eq!(rig.answers(), [], "{on}");
    }
}
