//! The motion layer over a small app of its own: what it draws, when it asks
//! for a step, and that the app under it is never stale.
use super::{MotionRoot, Motions, Moving};
use gpui::{
    AnyElement, App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Hsla, Pixels, Render, Size, TestAppContext, UTF16Selection, VisualTestContext, Window, canvas,
    div, point, prelude::*, px, rgb, size,
};
use std::{cell::RefCell, ops::Range, rc::Rc, time::Duration};

const INK: u32 = 0x88c0d0;
/// The display's next frame.
const FRAME: Duration = Duration::ZERO;

#[derive(Clone, Debug, PartialEq)]
struct Painted {
    name: &'static str,
    ink: Hsla,
    font: gpui::AbsoluteLength,
}

type Log = Rc<RefCell<Vec<Painted>>>;

/// Paints nothing but says so, and changes `every` so often.
struct Probe {
    name: &'static str,
    every: Duration,
    log: Log,
}

impl Moving for Probe {
    fn draw(&self, _: Size<Pixels>, _: f64, _: &mut Window, _: &mut App) -> AnyElement {
        let (name, log) = (self.name, self.log.clone());
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let style = window.text_style();
                log.borrow_mut().push(Painted {
                    name,
                    ink: style.color,
                    font: style.font_size,
                });
            },
        )
        .size_full()
        .into_any_element()
    }

    fn next(&self, ms: f64) -> Duration {
        let every = self.every.as_secs_f64() * 1000.;
        if every == 0. {
            return FRAME;
        }
        Duration::from_secs_f64((every - ms.rem_euclid(every)).max(1.) / 1000.)
    }
}

struct Place {
    name: &'static str,
    at: Bounds<Pixels>,
    replaces: bool,
    every: Duration,
}

struct Host {
    motions: Motions,
    log: Log,
    places: Vec<Place>,
    /// Something in front of the places, as a sheet or a menu.
    over: Option<Bounds<Pixels>>,
    focus: FocusHandle,
    typed: String,
    /// What each drawing of the app showed.
    drawn: Vec<String>,
}

fn at(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn placed(bounds: Bounds<Pixels>) -> gpui::Div {
    div()
        .absolute()
        .left(bounds.left())
        .top(bounds.top())
        .w(bounds.size.width)
        .h(bounds.size.height)
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.motions.clear();
        self.drawn.push(self.typed.clone());
        let places = self.places.iter().map(|place| {
            let probe = Probe {
                name: place.name,
                every: place.every,
                log: self.log.clone(),
            };
            let slot = self
                .motions
                .slot(place.name.into(), place.replaces, Rc::new(probe));
            placed(place.at).child(slot)
        });
        let (host, focus) = (cx.entity(), self.focus.clone());
        let input = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, host), cx);
            },
        );
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .text_color(rgb(INK))
            .text_size(px(11.))
            .child(input.absolute().size_full())
            .children(places)
            .children(self.over.map(|over| placed(over).occlude()))
    }
}

impl EntityInputHandler for Host {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        None
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.typed.push_str(text);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }
    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

fn place(name: &'static str, at: Bounds<Pixels>, every: Duration) -> Place {
    Place {
        name,
        at,
        replaces: true,
        every,
    }
}

/// The app with `places` under the window's root, at rest.
fn shown(cx: &mut TestAppContext, places: Vec<Place>) -> (Entity<Host>, &mut VisualTestContext) {
    let (host, cx) = cx.add_window_view(|_, cx| Host {
        motions: Motions::default(),
        log: Log::default(),
        places,
        over: None,
        focus: cx.focus_handle(),
        typed: String::new(),
        drawn: Vec::new(),
    });
    cx.simulate_resize(size(px(800.), px(800.)));
    cx.update(|window, cx| {
        let motions = host.read(cx).motions.clone();
        let app = host.clone();
        host.read(cx).focus.clone().focus(window, cx);
        window.replace_root(cx, |_, cx| MotionRoot::new(app.into(), motions, cx));
        window.activate_window();
    });
    cx.run_until_parked();
    frames(cx, 3, 0);
    host.update(cx, |host, _| host.drawn.clear());
    painted(&host, cx);
    (host, cx)
}

/// `count` frames of the display, `ms` apart. Returns how many asked for one.
fn frames(cx: &mut VisualTestContext, count: usize, ms: u64) -> usize {
    let mut asked = 0;
    for _ in 0..count {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
        asked += cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    asked
}

/// The names painted since the last call.
fn painted(host: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<&'static str> {
    let log = host.read_with(cx, |host, _| host.log.take());
    log.iter().map(|painted| painted.name).collect()
}

fn cover(host: &Entity<Host>, cx: &mut VisualTestContext, over: Option<Bounds<Pixels>>) {
    host.update(cx, |host, cx| {
        host.over = over;
        cx.notify();
    });
    cx.run_until_parked();
}

/// With nothing that moves the root only passes the app through: one drawing
/// for each time it asks, and no frame besides.
#[gpui::test]
fn without_a_slot_no_frame_is_added(cx: &mut TestAppContext) {
    let (host, cx) = shown(cx, vec![]);
    assert_eq!(frames(cx, 100, 8), 0);
    assert_eq!(host.read_with(cx, |host, _| host.drawn.len()), 0);
    cover(&host, cx, None);
    assert_eq!(host.read_with(cx, |host, _| host.drawn.len()), 1);
    assert_eq!(frames(cx, 100, 8), 0);
}

/// What is typed while something moves goes through the app's input handler,
/// which the frames in between keep, and is drawn at once.
#[gpui::test]
fn typing_while_something_moves_is_drawn_at_once(cx: &mut TestAppContext) {
    let ring = place("ring", at(10., 10., 16., 16.), FRAME);
    let (host, cx) = shown(cx, vec![ring]);
    for (key, sofar) in [("a", "a"), ("b", "ab"), ("c", "abc")] {
        frames(cx, 5, 8);
        host.update(cx, |host, _| host.drawn.clear());
        cx.simulate_input(key);
        let drawn = host.read_with(cx, |host, _| host.drawn.clone());
        assert_eq!(drawn.last().map(String::as_str), Some(sofar));
        host.update(cx, |host, _| host.drawn.clear());
        frames(cx, 5, 8);
        assert_eq!(host.read_with(cx, |host, _| host.drawn.len()), 0);
    }
}

/// The app drawn again in the middle of a wait does not add a second train of
/// steps beside the first.
#[gpui::test]
fn drawing_the_app_does_not_multiply_the_steps(cx: &mut TestAppContext) {
    let picture = place(
        "picture",
        at(10., 10., 40., 40.),
        Duration::from_millis(100),
    );
    let (host, cx) = shown(cx, vec![picture]);
    for _ in 0..40 {
        cover(&host, cx, None);
        frames(cx, 1, 7);
    }
    frames(cx, 10, 20);
    painted(&host, cx);
    frames(cx, 100, 10);
    let steps = painted(&host, cx).len();
    assert!((9..=11).contains(&steps), "{steps} steps in a second");
}

/// A menu over a picture whose next frame is far away: the picture is not
/// painted over the menu until then, and is back when the menu goes.
#[gpui::test]
fn a_cover_is_seen_with_the_next_frame(cx: &mut TestAppContext) {
    let picture = place("picture", at(10., 10., 300., 300.), Duration::from_secs(60));
    let (host, cx) = shown(cx, vec![picture]);
    // All of it, its middle, and no more than a corner.
    for over in [
        at(0., 0., 800., 800.),
        at(130., 130., 60., 60.),
        at(280., 280., 200., 200.),
    ] {
        cover(&host, cx, Some(over));
        frames(cx, 2, 8);
        painted(&host, cx);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(painted(&host, cx), [""; 0], "over {over:?}");
        assert_eq!(frames(cx, 20, 8), 1, "the one look after a drawing");
        cover(&host, cx, None);
        frames(cx, 2, 8);
        painted(&host, cx);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(painted(&host, cx), ["picture"], "after {over:?}");
        frames(cx, 2, 8);
    }
}

/// A ring under a sheet asks for no frame of the display while something slow
/// beside the sheet still moves.
#[gpui::test]
fn what_is_covered_asks_for_no_frame(cx: &mut TestAppContext) {
    let ring = place("ring", at(10., 10., 16., 16.), FRAME);
    let slow = place("slow", at(400., 10., 40., 40.), Duration::from_secs(1));
    let (host, cx) = shown(cx, vec![ring, slow]);
    assert_eq!(frames(cx, 10, 8), 10, "the ring turns");
    cover(&host, cx, Some(at(0., 0., 200., 200.)));
    frames(cx, 3, 8);
    painted(&host, cx);
    assert_eq!(frames(cx, 100, 25), 0);
    let seen = painted(&host, cx);
    assert!((2..=3).contains(&seen.len()), "{seen:?}");
    assert!(seen.iter().all(|name| *name == "slow"), "{seen:?}");
}

/// What moves keeps the colour and the size of the text around it.
#[gpui::test]
fn what_moves_inherits_its_text_style(cx: &mut TestAppContext) {
    let text = place("text", at(10., 10., 40., 40.), FRAME);
    let (host, cx) = shown(cx, vec![text]);
    frames(cx, 1, 8);
    let log = host.read_with(cx, |host, _| host.log.take());
    let Some(last) = log.last() else {
        panic!("nothing painted");
    };
    assert_eq!(last.ink, rgb(INK).into());
    assert_eq!(last.font, px(11.).into());
}

/// An inactive window rests, and goes on when it is active again.
#[gpui::test]
fn an_inactive_window_rests(cx: &mut TestAppContext) {
    let ring = place("ring", at(10., 10., 16., 16.), FRAME);
    let (host, cx) = shown(cx, vec![ring]);
    cx.deactivate_window();
    frames(cx, 2, 8);
    painted(&host, cx);
    assert_eq!(frames(cx, 20, 8), 0);
    assert_eq!(painted(&host, cx), [""; 0]);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    frames(cx, 2, 8);
    painted(&host, cx);
    assert_eq!(frames(cx, 20, 8), 20);
    assert_eq!(painted(&host, cx).len(), 20);
}
