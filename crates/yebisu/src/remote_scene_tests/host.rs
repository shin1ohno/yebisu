//! The surface against the real windows of yebisu-modhost: a GPUI app behind a
//! socket. Taps, keys and compositions go in through GPUI's test window; what the
//! app then shows comes back as pictures.
//!
//! `YEBISU_SCENE_HOST` names the test program `app` of `yebisu-remote-window`, as
//! for the test of the same name in yebisu-scene-client:
//!
//! ```sh
//! YEBISU_SCENE_HOST=.../app-0123 cargo test -p yebisu real_host -- --ignored --nocapture
//! ```
use super::{
    stage::WINDOW,
    support::{Outcome, PATIENCE, eventually},
};
use crate::remote_scene::RemoteSurface;
use gpui::{
    Entity, EntityInputHandler as _, Pixels, Point, TestAppContext, TouchEvent, TouchId,
    TouchPhase, VisualTestContext, point, px, size,
};
use std::{
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use yebisu_scene_client::{Fault, Halves, Settled, Timing};

struct App {
    path: PathBuf,
    child: Child,
}

impl Drop for App {
    fn drop(&mut self) {
        let _gone = self.child.kill();
        let _status = self.child.wait();
        let _missing = std::fs::remove_file(&self.path);
    }
}

fn start(program: &str) -> Outcome<App> {
    let name = format!("yebisu-remote-surface-{}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let child = Command::new(program)
        .args(["the_app", "--exact", "--ignored", "--nocapture"])
        .env("YEBISU_REMOTE", &path)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()?;
    let app = App { path, child };
    eventually(|| UnixStream::connect(&app.path).is_ok())?;
    Ok(app)
}

struct Ipad<'a> {
    surface: Entity<RemoteSurface>,
    cx: &'a mut VisualTestContext,
    fingers: u64,
}

impl Ipad<'_> {
    fn shows(&self, text: &str) -> bool {
        self.surface.read_with(self.cx, |this, _| {
            let layers = this.screen.layers().iter();
            this.screen.is_live()
                && layers
                    .flat_map(|shown| &shown.notes().lines)
                    .any(|line| line.text.trim_end() == text)
        })
    }

    fn until(&mut self, text: &str) -> Outcome {
        let end = Instant::now() + PATIENCE;
        while !self.shows(text) {
            self.cx.run_until_parked();
            if Instant::now() > end {
                return Err(format!("never: {text}").into());
            }
            std::thread::sleep(Duration::from_micros(200));
        }
        Ok(())
    }

    /// Where the middle of a text is on the glass.
    fn find(&self, text: &str) -> Outcome<Point<Pixels>> {
        let place = self.surface.read_with(self.cx, |this, _| {
            this.screen.layers().iter().rev().find_map(|shown| {
                let mut lines = shown.notes().lines.iter();
                let line = lines.find(|line| line.text.trim_end() == text)?;
                Some(this.place_of(shown.window())?.to_window(line.area))
            })
        });
        let place = place.ok_or_else(|| format!("{text:?} is not on the screen"))?;
        let (x, y) = (place.x + place.width / 2.0, place.y + place.height / 2.0);
        Ok(point(px(x), px(y)))
    }

    fn touch(&mut self, phase: TouchPhase, position: Point<Pixels>) {
        self.cx.simulate_event(TouchEvent {
            id: TouchId(self.fingers),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
    }

    fn tap(&mut self, at: Point<Pixels>) {
        self.fingers += 1;
        self.touch(TouchPhase::Started, at);
        self.touch(TouchPhase::Ended, at);
        // The next one is not the second of a double tap.
        std::thread::sleep(Duration::from_millis(2));
    }

    fn tap_text(&mut self, text: &str) -> Outcome {
        let at = self.find(text)?;
        self.tap(at);
        Ok(())
    }

    fn tap_key(&mut self, name: &'static str) -> Outcome {
        let at = self.cx.debug_bounds(name).ok_or(name)?.center();
        self.tap(at);
        Ok(())
    }

    fn read<T>(&self, read: impl FnOnce(&RemoteSurface) -> T) -> T {
        self.surface.read_with(self.cx, |this, _| read(this))
    }
}

#[test]
#[ignore = "needs the test app of yebisu-remote-window in YEBISU_SCENE_HOST"]
fn the_real_host_answers_the_surface() -> Outcome {
    let app = start(&std::env::var("YEBISU_SCENE_HOST")?)?;
    let path = app.path.clone();
    let dial = move || {
        let stream = UnixStream::connect(&path).map_err(|_| Fault::Unreachable)?;
        Halves::from_stream(stream, || None).map_err(|_| Fault::Lost)
    };
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let mut held = None;
    let (surface, cx) = cx.add_window_view(|_, cx| {
        let dial = Box::new(dial);
        let mut surface = RemoteSurface::new("a host", dial, Timing::default(), cx);
        held = surface.dial.take();
        surface
    });
    cx.simulate_resize(size(px(WINDOW.0), px(WINDOW.1)));
    cx.update(|window, _| window.activate_window());
    cx.update(|window, cx| {
        surface.update(cx, |this, cx| {
            this.dial = held;
            this.size = Settled::new(crate::remote_scene::CALM);
            this.take_keys(window, cx);
        });
    });
    let mut ipad = Ipad {
        surface,
        cx,
        fingers: 0,
    };
    ipad.until("taps 0")?;
    assert_eq!(ipad.read(|this| this.omitted), 0);

    let start = Instant::now();
    for count in 1..=20 {
        ipad.tap_text("tap me")?;
        ipad.until(&format!("taps {count}"))?;
    }
    println!("a finger to a painted picture: {:?}", start.elapsed() / 20);

    // The row, where there is no text field: Shift for one arrow.
    ipad.tap_key("remote-key-shift")?;
    ipad.tap_key("remote-key-left")?;
    ipad.until("keys shift-left")?;

    // A text field: the keyboard follows it, the composition stays here.
    ipad.tap_text("text <>")?;
    let end = Instant::now() + PATIENCE;
    while !ipad.read(|this| this.keyboard_wanted) && Instant::now() < end {
        ipad.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(1));
    }
    let surface = ipad.surface.clone();
    ipad.cx.update(|window, cx| {
        surface.update(cx, |this, cx| {
            this.replace_and_mark_text_in_range(None, "にほん", None, window, cx);
            this.replace_text_in_range(None, "日本語", window, cx);
        });
    });
    ipad.until("text <日本語>")?;

    // A popup above, a window that covers all, and the way back from both.
    ipad.tap_text("popup")?;
    ipad.until("other 320pxx180px")?;
    ipad.tap_text("tap the other")?;
    ipad.until("other taps 1")?;
    ipad.tap_text("close")?;
    ipad.until("taps 20")?;
    println!(
        "{} textures of {} bytes",
        ipad.read(|this| this.store.len()),
        ipad.read(|this| this.store.bytes()),
    );
    Ok(())
}
