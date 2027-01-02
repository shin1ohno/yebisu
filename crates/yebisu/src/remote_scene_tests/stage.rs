//! The surface in GPUI's test window with a host that the test plays by hand.
//! Points of the test are points of the window; the host's are counted from the
//! picture's corner.
use super::support::{self, Host, Outcome, PATIENCE};
use crate::remote_scene::{Around, CALM, Dial, RemoteSurface};
use gpui::{
    Entity, Modifiers, Pixels, Point, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, Window, point, px, size,
};
use std::{
    os::unix::net::UnixStream,
    sync::mpsc,
    time::{Duration, Instant},
};
use yebisu_scene_client::{Fault, Halves, Settled, Timing};
use yebisu_scene_wire::{Area, ClientControl, HostControl, Kinds, Mods, Notes, Region, Viewport};

/// The bar takes the top of the window.
pub(crate) const TOP: f32 = 44.0;
/// The window's size in points.
pub(crate) const WINDOW: (f32, f32) = (900.0, 700.0);

/// For a plain `#[test]`: GPUI's own attribute drops what a test returns, and so
/// its errors.
pub(crate) fn app() -> TestAppContext {
    TestAppContext::single()
}

/// Dials a socket pair; the other end arrives at the test.
pub(crate) fn network() -> (Dial, mpsc::Receiver<UnixStream>) {
    let (arrive, hosts) = mpsc::channel();
    let dial = move || {
        let (ours, theirs) = UnixStream::pair().map_err(|_| Fault::Unreachable)?;
        arrive.send(theirs).map_err(|_| Fault::Unreachable)?;
        Halves::from_stream(ours, || None).map_err(|_| Fault::Lost)
    };
    (Box::new(dial), hosts)
}

pub(crate) struct Stage<'a> {
    pub(crate) surface: Entity<RemoteSurface>,
    pub(crate) cx: &'a mut VisualTestContext,
    pub(crate) host: Host,
    pub(crate) hosts: mpsc::Receiver<UnixStream>,
    fingers: u64,
}

impl<'a> Stage<'a> {
    /// An iPad with a hardware keyboard, so no key row is in the way, that shows
    /// a first picture.
    pub(crate) fn new(cx: &'a mut TestAppContext) -> Outcome<Self> {
        let around = Around {
            hardware_keyboard: true,
            ..Around::default()
        };
        Self::with(cx, around, support::one_ping())
    }

    pub(crate) fn with(
        cx: &'a mut TestAppContext,
        around: Around,
        timing: Timing,
    ) -> Outcome<Self> {
        let (dial, hosts) = network();
        Self::on(cx, around, timing, dial, hosts)
    }

    pub(crate) fn on(
        cx: &'a mut TestAppContext,
        around: Around,
        timing: Timing,
        dial: Dial,
        hosts: mpsc::Receiver<UnixStream>,
    ) -> Outcome<Self> {
        // The link has threads of its own, which ring the surface's bell.
        cx.executor().allow_parking();
        let mut held = None;
        let (surface, cx) = cx.add_window_view(|_, cx| {
            let mut surface = RemoteSurface::new("a host", dial, timing, cx);
            // The test window is opened with a size of its own.
            held = surface.dial.take();
            surface
        });
        cx.simulate_resize(size(px(WINDOW.0), px(WINDOW.1)));
        cx.update(|window, _| window.activate_window());
        cx.update(|window, cx| {
            surface.update(cx, |this, cx| {
                this.dial = held;
                this.size = Settled::new(CALM);
                this.set_around(around, window, cx);
                this.take_keys(window, cx);
            });
        });
        let host = support::arrival(&hosts)?;
        let mut stage = Self {
            surface,
            cx,
            host,
            hosts,
            fingers: 0,
        };
        stage.host.greet()?;
        stage.show(1, 1, Notes::default())?;
        Ok(stage)
    }

    pub(crate) fn read<T>(&mut self, read: impl FnOnce(&RemoteSurface) -> T) -> T {
        self.surface.read_with(self.cx, |this, _| read(this))
    }

    pub(crate) fn act<T>(
        &mut self,
        act: impl FnOnce(&mut RemoteSurface, &mut Window, &mut gpui::Context<RemoteSurface>) -> T,
    ) -> T {
        let surface = self.surface.clone();
        let done = self
            .cx
            .update(|window, cx| surface.update(cx, |this, cx| act(this, window, cx)));
        self.cx.run_until_parked();
        done
    }

    /// Lets the app run until something is so.
    pub(crate) fn until(&mut self, what: &str, done: impl Fn(&RemoteSurface) -> bool) -> Outcome {
        let end = Instant::now() + PATIENCE;
        loop {
            self.cx.run_until_parked();
            if self.read(&done) {
                return Ok(());
            }
            if Instant::now() > end {
                let status = self.read(|this| this.status);
                return Err(format!("never: {what}; {status:?}").into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(crate) fn viewport(&self) -> Outcome<Viewport> {
        let encoder = self.host.encoder.as_ref().ok_or("no hello")?;
        Ok(encoder.viewport())
    }

    /// Sends a picture with these notes and waits until it is on the screen.
    pub(crate) fn show(&mut self, win: u32, shade: u8, notes: Notes) -> Outcome {
        let viewport = self.viewport()?;
        self.show_sized(win, shade, notes, viewport)
    }

    pub(crate) fn show_sized(
        &mut self,
        win: u32,
        shade: u8,
        notes: Notes,
        viewport: Viewport,
    ) -> Outcome {
        self.host.wait_ready()?;
        let scene = support::picture(win, viewport, shade, 4);
        let bytes = self.host.encode(&scene, &notes)?;
        self.host.write(&bytes)?;
        self.until("the picture", |this| {
            let front = this.screen.front().filter(|_| this.screen.is_live());
            front.is_some_and(|shown| {
                shown.window() == win
                    && support::shade(shown) == Some(shade)
                    && *shown.notes() == notes
            })
        })
    }

    /// The next thing the client says that is no `move`.
    pub(crate) fn said(&mut self) -> Outcome<ClientControl> {
        self.host.control()
    }

    /// Nothing more was said than what the test has heard.
    pub(crate) fn silence(&mut self) -> Outcome {
        self.cx.run_until_parked();
        let mark = ClientControl::Leave { win: 4_000 };
        let uplink = self.read(|this| this.link.as_ref().and_then(|link| link.uplink()));
        uplink.ok_or("no uplink")?.send(mark.clone())?;
        let heard = self.said()?;
        if heard == mark {
            return Ok(());
        }
        Err(format!("it said {heard:?}").into())
    }

    pub(crate) fn touch(&mut self, phase: TouchPhase, at: Point<Pixels>) {
        if phase == TouchPhase::Started {
            self.fingers += 1;
        }
        self.cx.simulate_event(TouchEvent {
            id: TouchId(self.fingers),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }

    pub(crate) fn tap(&mut self, x: f32, y: f32) {
        self.touch(TouchPhase::Started, at(x, y));
        self.touch(TouchPhase::Ended, at(x, y));
    }

    /// Time passes for GPUI's timers and for the surface.
    pub(crate) fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }
}

/// A point of the picture, for a finger.
pub(crate) fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y + TOP))
}

pub(crate) fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// In points of the picture; the test's screen has two pixels for each.
pub(crate) fn area(x: u16, y: u16, w: u16, h: u16) -> Area {
    Area {
        x: x * 2,
        y: y * 2,
        w: w * 2,
        h: h * 2,
    }
}

pub(crate) fn region(x: u16, y: u16, w: u16, h: u16, kinds: Kinds) -> Region {
    Region {
        area: area(x, y, w, h),
        kinds,
    }
}

pub(crate) fn regions(regions: Vec<Region>) -> Notes {
    Notes {
        regions,
        ..Notes::default()
    }
}

/// A text field has the keyboard, its caret there.
pub(crate) fn field(x: u16, y: u16) -> Notes {
    Notes {
        caret: Some(area(x, y, 1, 20)),
        accepts_text: true,
        ..Notes::default()
    }
}

pub(crate) const NO_MODS: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
    cmd: false,
    function: false,
};

pub(crate) fn no_keys() -> Modifiers {
    Modifiers::default()
}

/// The host opens another window.
pub(crate) fn window(win: u32, main: bool) -> HostControl {
    HostControl::Window {
        win,
        title: format!("window {win}"),
        main,
    }
}
