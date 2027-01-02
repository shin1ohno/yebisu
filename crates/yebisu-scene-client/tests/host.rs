//! This client against the real windows of yebisu-modhost: a GPUI app behind a
//! socket, not the stand-in of the other tests.
//!
//! `YEBISU_SCENE_HOST` names the test program `app` of `yebisu-remote-window`
//! (`host/build.py test` there makes `host/target/cargo/release/deps/app-*`):
//!
//! ```sh
//! YEBISU_SCENE_HOST=.../app-0123 cargo test -p yebisu-scene-client \
//!     --test host -- --ignored --nocapture
//! ```

mod support;

use std::{
    fs::remove_file,
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use support::{Outcome, Ui, client, eventually};
use yebisu_scene_client::{
    Client, Fault, Fit, Halves, Keys, Link, Modifier, Placement, Point, RowKey, Shown, Status,
    Surroundings, Timing, tap,
};
use yebisu_scene_wire::{Button, ClientControl, Mods};

/// The app in a process of its own.
struct App {
    path: PathBuf,
    child: Child,
}

impl Drop for App {
    fn drop(&mut self) {
        let _gone = self.child.kill();
        let _status = self.child.wait();
        let _missing = remove_file(&self.path);
    }
}

impl App {
    fn start(program: &str) -> Outcome<Self> {
        let name = format!("yebisu-scene-client-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let child = Command::new(program)
            .args(["the_app", "--exact", "--ignored", "--nocapture"])
            .env("YEBISU_REMOTE", &path)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?;
        let app = Self { path, child };
        eventually(|| UnixStream::connect(&app.path).is_ok())?;
        Ok(app)
    }

    /// An iPad with a screen of 800 by 600 points, and how often it dialled.
    fn ipad(&self) -> Outcome<(Ipad, Arc<AtomicUsize>)> {
        let path = self.path.clone();
        let dials = Arc::new(AtomicUsize::new(0));
        let count = dials.clone();
        let dial = move || {
            count.fetch_add(1, Ordering::SeqCst);
            let stream = UnixStream::connect(&path).map_err(|_| Fault::Unreachable)?;
            Halves::from_stream(stream, || None).map_err(|_| Fault::Lost)
        };
        let fit = surface(800.0)?;
        let client = Client {
            viewport: fit.viewport,
            ..client()
        };
        let ui = Ui::new(Link::start(client, dial, Timing::default())?);
        let keys = Keys::default();
        Ok((Ipad { ui, fit, keys }, dials))
    }
}

fn surface(width: f32) -> Outcome<Fit> {
    let around = Surroundings {
        width,
        height: 600.0,
        scale: 2.0,
        ..Surroundings::default()
    };
    Ok(around.fit().ok_or("no room")?)
}

/// What the app will do with this crate.
struct Ipad {
    ui: Ui,
    fit: Fit,
    keys: Keys,
}

/// Whether a line of text is on the screen.
fn shows(ui: &Ui, text: &str) -> bool {
    let layers = ui.screen.layers().iter();
    ui.screen.is_live()
        && layers
            .flat_map(|shown| &shown.notes().lines)
            .any(|line| line.text.trim_end() == text)
}

impl Ipad {
    fn wait_for(&mut self, text: &str) -> Outcome {
        let seen = self.ui.until(|ui| shows(ui, text));
        seen.map_err(|error| format!("{text:?}: {error}").into())
    }

    /// Where the middle of a text is on the glass.
    fn find(&self, text: &str) -> Outcome<Point> {
        for shown in self.ui.screen.layers() {
            let mut lines = shown.notes().lines.iter();
            if let Some(line) = lines.find(|line| line.text == text) {
                let place = Placement::new(&self.fit, shown.scene()).to_window(line.area);
                return Ok(Point {
                    x: place.x + place.width / 2.0,
                    y: place.y + place.height / 2.0,
                });
            }
        }
        Err(format!("{text:?} is not on the screen").into())
    }

    fn tap(&mut self, text: &str) -> Outcome {
        let at = self.find(text)?;
        let (shown, at) = self.ui.screen.hit(&self.fit, at).ok_or("nothing there")?;
        let Point { x, y } = tap(shown.notes(), shown.scene().scale, at).at;
        let (win, mods) = (shown.window(), self.keys.mods());
        let button = Button::Left;
        shown.uplink().send(ClientControl::Press {
            win,
            x,
            y,
            button,
            clicks: 1,
            mods,
        })?;
        shown.uplink().send(ClientControl::Release {
            win,
            x,
            y,
            button,
            clicks: 1,
            mods,
        })?;
        let used = self.keys.used();
        self.say(used)
    }

    fn say(&self, controls: impl IntoIterator<Item = ClientControl>) -> Outcome {
        for control in controls {
            self.ui.link.uplink().ok_or("no uplink")?.send(control)?;
        }
        Ok(())
    }

    /// As after every update of the screen.
    fn follow(&mut self) -> Outcome {
        let window = self.ui.screen.front().map(|shown| shown.key_window());
        let said = self.keys.set_window(window);
        self.say(said)
    }

    fn windows(&self) -> Vec<u32> {
        let layers = self.ui.screen.layers().iter();
        layers.map(|shown| Shown::window(shown)).collect()
    }
}

#[test]
#[ignore = "needs the test app of yebisu-remote-window in YEBISU_SCENE_HOST"]
fn the_real_host_agrees() -> Outcome {
    let app = App::start(&std::env::var("YEBISU_SCENE_HOST")?)?;
    let (mut first, dials) = app.ipad()?;
    first.wait_for("taps 0")?;
    first.wait_for("size 800pxx600px@2")?;

    let start = Instant::now();
    for count in 1..=20 {
        first.tap("tap me")?;
        first.wait_for(&format!("taps {count}"))?;
    }
    println!("tap to picture: {:?}", start.elapsed() / 20);

    // The key row where there is no text field.
    first.follow()?;
    assert!(!first.keys.wants_keyboard());
    first.keys.tap_keyboard();
    assert!(first.keys.wants_keyboard());
    let now = Instant::now();
    let shift = first.keys.tap_modifier(Modifier::Shift);
    first.say(shift)?;
    let down = first.keys.press(RowKey::Left, now);
    let again = first.keys.repeat(now + Duration::from_secs(1));
    first.say(down.into_iter().chain(again))?;
    let up = first.keys.lift(RowKey::Left);
    first.say(up)?;
    let typed = first.keys.typed("q? ").ok_or("no text field")?;
    first.say(typed)?;
    first.wait_for("keys shift-left shift-left q ? space")?;
    assert_eq!(first.keys.mods(), Mods::default());

    // A text field: the keyboard follows it, and text is text.
    first.keys.tap_keyboard();
    first.tap("text <>")?;
    first.ui.until(|ui| {
        let front = ui.screen.front();
        front.is_some_and(|shown| shown.key_window().accepts_text)
    })?;
    first.follow()?;
    assert!(first.keys.wants_keyboard());
    assert_eq!(first.keys.typed("日本語"), None);
    let win = first.ui.screen.front().ok_or("nothing live")?.window();
    let uplink = first.ui.link.uplink().ok_or("no uplink")?;
    uplink.commit(win, "日本語")?;
    first.wait_for("text <日本語>")?;

    // A popup has the keys, and the window below it still takes a tap.
    first.tap("popup")?;
    first.wait_for("other 320pxx180px")?;
    assert_eq!(first.windows(), [1, 2]);
    first.follow()?;
    first.tap("tap the other")?;
    first.wait_for("other taps 1")?;
    first.tap("tap me")?;
    first.wait_for("taps 21")?;
    first.tap("close")?;
    first.ui.until(|ui| ui.news.windows.len() == 1)?;

    // An ordinary window covers it, and a second iPad takes over.
    first.tap("window")?;
    first.wait_for("other 800pxx600px")?;
    assert_eq!(first.windows(), [3]);
    let (mut second, _) = app.ipad()?;
    second.wait_for("other 800pxx600px")?;
    let known: Vec<_> = second.ui.news.windows.iter().map(|open| open.win).collect();
    assert_eq!(known, [3], "nobody told it of the covered one");
    let dismissed = |ui: &Ui| ui.status == Status::Failed(Fault::Dismissed);
    first.ui.until(dismissed)?;
    second.tap("close")?;
    second.wait_for("taps 21")?;
    assert_eq!(second.windows(), [1]);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(dials.load(Ordering::SeqCst), 1, "it does not come back");

    // The person takes it back, on a screen that has another size by now.
    first.fit = surface(640.0)?;
    first.ui.link.resize(first.fit.viewport)?;
    first.ui.link.retry();
    first.wait_for("size 640pxx600px@2")?;
    first.wait_for("text <日本語>")?;
    second.ui.until(dismissed)?;
    first.tap("tap me")?;
    first.wait_for("taps 22")?;
    first.fit = surface(700.0)?;
    first.ui.link.resize(first.fit.viewport)?;
    first.wait_for("size 700pxx600px@2")?;
    assert_eq!(dials.load(Ordering::SeqCst), 2);
    println!(
        "faults: {:?}, {:?}",
        first.ui.seen.len(),
        second.ui.seen.len()
    );
    Ok(())
}
