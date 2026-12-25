//! The gallery screen against the real `yebisu-modhost attach`: its index, its
//! reading and approving, and the link that ends when code is taken out again.
//!
//! `YEBISU_GALLERY_HOST` is a shell command that runs `attach` for a host whose
//! gallery has a mod `me/notes`; that mod wants a program the host has not. The
//! host has to open a dialog for it whose text begins with "dialog notes":
//!
//! ```sh
//! YEBISU_GALLERY_HOST='...' cargo test -p yebisu --features gallery-list real_gallery -- --ignored --nocapture
//! ```
use super::{stage::WINDOW, support::Outcome};
use crate::remote_scene::RemoteSurface;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px, size};
use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use yebisu_scene_client::{Fault, Halves, Timing};

/// The host fetches, starts and ends windows.
const PATIENCE: Duration = Duration::from_secs(60);

struct Ipad<'a> {
    surface: Entity<RemoteSurface>,
    cx: &'a mut VisualTestContext,
}

impl Ipad<'_> {
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) -> Outcome {
        let end = Instant::now() + PATIENCE;
        loop {
            self.cx.run_until_parked();
            if done(self) {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("never: {what}; {}", self.gallery()).into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// What the gallery says about itself.
    fn gallery(&mut self) -> serde_json::Value {
        self.surface
            .read_with(self.cx, |this, cx| this.gallery_report(cx))
    }

    fn until_gallery(&mut self, field: &str, wanted: impl Into<serde_json::Value>) -> Outcome {
        let wanted = wanted.into();
        let what = format!("{field} is {wanted}");
        self.until(&what, |ipad| ipad.gallery().get(field) == Some(&wanted))
    }

    fn until_there(&mut self, name: &'static str) -> Outcome {
        self.until(name, |ipad| ipad.cx.debug_bounds(name).is_some())
    }

    fn click(&mut self, name: &'static str) -> Outcome {
        self.until_there(name)?;
        let at = self.cx.debug_bounds(name).ok_or(name)?.center();
        self.cx.simulate_click(at, Modifiers::default());
        Ok(())
    }

    /// Which connection this is. The host ends it when its window starts again.
    fn connection(&mut self) -> u64 {
        self.surface.read_with(self.cx, |this, _| {
            let uplink = this.link.as_ref().and_then(|link| link.uplink());
            uplink.map_or(0, |uplink| uplink.connection())
        })
    }

    /// A text in the live picture of the host's window.
    fn shows(&mut self, text: &str) -> bool {
        self.surface.read_with(self.cx, |this, _| {
            let mut layers = this.screen.layers().iter();
            let has = |line: &yebisu_scene_wire::TextLine| line.text.contains(text);
            this.screen.is_live() && layers.any(|shown| shown.notes().lines.iter().any(has))
        })
    }
}

/// One stream for both directions, as over SSH.
fn attach(command: &str) -> Result<Halves, Fault> {
    let (ours, theirs) = UnixStream::pair().map_err(|_| Fault::Unreachable)?;
    let output = theirs.try_clone().map_err(|_| Fault::Unreachable)?;
    let mut child = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::from(OwnedFd::from(output)))
        .spawn()
        .map_err(|_| Fault::NotInstalled)?;
    Halves::from_stream(ours, move || {
        let _status = child.wait();
        None
    })
    .map_err(|_| Fault::Lost)
}

#[test]
#[ignore = "needs a command that attaches to a host, in YEBISU_GALLERY_HOST"]
fn the_real_gallery_answers_the_screen() -> Outcome {
    let command = std::env::var("YEBISU_GALLERY_HOST")?;
    let mut cx = TestAppContext::single();
    cx.executor().allow_parking();
    let dial = Box::new(move || attach(&command));
    let (surface, cx) =
        cx.add_window_view(|_, cx| RemoteSurface::new("studio", dial, Timing::default(), cx));
    cx.simulate_resize(size(px(WINDOW.0), px(WINDOW.1)));
    cx.update(|window, _| window.activate_window());
    let mut ipad = Ipad { surface, cx };
    ipad.until("the window", |ipad| ipad.shows("layout main"))?;

    let start = Instant::now();
    ipad.click("remote-gallery")?;
    ipad.until_there("gallery-row-0")?;
    println!("the list: {:?}", start.elapsed());
    ipad.click("gallery-search")?;
    ipad.cx.simulate_input("NOTES about");
    ipad.until_gallery("rows", 1)?;

    // Read: nothing runs, and what is missing is said.
    ipad.click("gallery-row-0")?;
    ipad.until_there("gallery-obstacles")?;
    ipad.click("gallery-install")?;
    ipad.until_gallery("card", true)?;
    ipad.click("gallery-no")?;
    ipad.until_gallery("card", false)?;

    // Approved, installed, opened.
    ipad.click("gallery-install")?;
    ipad.until_gallery("card", true)?;
    ipad.cx.executor().advance_clock(Duration::from_secs(1));
    ipad.click("gallery-yes")?;
    ipad.click("gallery-open")?;
    ipad.until_gallery("shown", false)?;
    ipad.until("the dialog", |ipad| ipad.shows("dialog notes"))?;

    // Stopping everything ends the window; the link comes back by itself.
    ipad.click("remote-gallery")?;
    ipad.click("gallery-switch")?;
    ipad.until_gallery("stopped", true)?;
    ipad.until("the next connection", |ipad| ipad.connection() == 2)?;
    ipad.until("another window", |ipad| {
        ipad.shows("layout main") && !ipad.shows("dialog notes")
    })?;
    ipad.until_there("gallery-off")?;
    ipad.click("gallery-switch")?;
    ipad.until_gallery("stopped", false)?;
    ipad.until_there("gallery-open")?;

    // Removed, and the list says so.
    ipad.click("gallery-remove")?;
    ipad.cx.executor().advance_clock(Duration::from_secs(1));
    ipad.click("gallery-yes")?;
    ipad.until_there("gallery-install")?;
    ipad.until("the next connection", |ipad| ipad.connection() == 3)?;
    ipad.click("gallery-kind-Installed")?;
    ipad.until_gallery("rows", 0)?;
    ipad.click("gallery-close")?;
    ipad.until("the window", |ipad| ipad.shows("layout main"))
}
