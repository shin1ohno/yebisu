//! Pictures from the private peer's output to the painted window.
use crate::{
    app::Smoke,
    core::Command,
    core_mock::{Host, paste::Probe},
    live::Live,
};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, point, px, size};
use std::time::{Duration, Instant};

struct Peer {
    host: Host,
    probe: Probe,
}

impl Peer {
    fn print(&self, terminal: &str, output: &str) {
        self.host
            .history()
            .deliver_fixture(terminal, output.as_bytes());
    }

    /// What was typed or answered, with its terminal.
    fn inputs(&self) -> Vec<(String, String)> {
        let inputs = self.probe.lock().inputs.clone();
        inputs
            .into_iter()
            .map(|(terminal, bytes)| (terminal, String::from_utf8_lossy(&bytes).into_owned()))
            .collect()
    }
}

fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    mut ready: impl FnMut(&Live) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let done = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            ready(&this.terminal.live)
        });
        if done {
            return;
        }
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn text(live: &Live) -> String {
    live.surface
        .as_ref()
        .map(|s| s.frame.cells.iter().map(|c| c.symbol.as_str()).collect())
        .unwrap_or_default()
}

/// The terminal a fresh session opens on the private peer is `t3`.
fn open(cx: &mut TestAppContext) -> (Entity<Smoke>, Peer, &mut VisualTestContext) {
    open_with(cx, Probe::default())
}

fn open_with(
    cx: &mut TestAppContext,
    probe: Probe,
) -> (Entity<Smoke>, Peer, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let host = Host::default();
    host.viewers().alone();
    let (backend, _) = host
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host("picture-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    wait(&view, cx, "connected", |live| live.surface.is_some());
    draw(&view, cx);
    (view, Peer { host, probe }, cx)
}

/// Paints the window; where images were drawn. It may paint more than once.
fn draw(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    view.update(cx, |this, cx| {
        this.terminal.painter.drawn_images();
        cx.notify();
    });
    cx.run_until_parked();
    let images = view.update(cx, |this, _| this.terminal.painter.drawn_images());
    let mut drawn: Vec<_> = images.into_iter().map(|(_, bounds)| bounds).collect();
    drawn.dedup();
    drawn
}

/// The bounds of `cols` x `rows` cells at (`x`, `y`) of the drawn grid.
fn cells(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    (x, y): (u16, u16),
    (cols, rows): (u16, u16),
) -> Bounds<Pixels> {
    view.update(cx, |this, _| {
        let geometry = this.terminal.geometry;
        let (width, height) = (geometry.cell_width, geometry.cell_height);
        Bounds::new(
            geometry.grid.origin + point(px(f32::from(x) * width), px(f32::from(y) * height)),
            size(px(f32::from(cols) * width), px(f32::from(rows) * height)),
        )
    })
}

fn near(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    let close = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() < 0.01;
    close(a.left(), b.left())
        && close(a.top(), b.top())
        && close(a.right(), b.right())
        && close(a.bottom(), b.bottom())
}

#[gpui::test]
fn f39_a_printed_picture_is_painted_at_its_cell_scrolls_and_goes_with_a_delete(
    cx: &mut TestAppContext,
) {
    let (view, peer, cx) = open(cx);
    assert!(draw(&view, cx).is_empty());
    // One command cut in the middle of its data.
    peer.print("t3", "\x1b[10;3H\x1b_Ga=T,f=24,s=1,v=1,c=4,r=2,i=1;AA");
    peer.print("t3", "AA\x1b\\");
    wait(&view, cx, "the picture", |live| !live.pictures.is_empty());
    // Where the grid is as it is drawn: a bar above it can still come.
    let drawn = draw(&view, cx);
    let at = cells(&view, cx, (2, 9), (4, 2));
    assert!(drawn.len() == 1 && near(drawn[0], at), "{drawn:?} {at:?}");
    assert!(
        !view
            .update(cx, |this, _| text(&this.terminal.live))
            .contains('\u{e0200}')
    );

    peer.print("t3", "\x1b[999;1H\n\n\nMOVED");
    wait(&view, cx, "the scroll", |live| text(live).contains("MOVED"));
    let at = cells(&view, cx, (2, 6), (4, 2));
    let drawn = draw(&view, cx);
    assert!(drawn.len() == 1 && near(drawn[0], at), "{drawn:?} {at:?}");

    peer.print("t3", "\x1b_Ga=d,d=I,i=1\x1b\\");
    wait(&view, cx, "the delete", |live| live.pictures.is_empty());
    assert!(draw(&view, cx).is_empty());
}

#[gpui::test]
fn f39_an_answer_goes_once_and_only_to_the_terminal_that_asked(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    send(&view, cx, Command::Split);
    wait(&view, cx, "two panes", |live| {
        live.surface.as_ref().is_some_and(|s| s.panes.len() == 2)
    });
    draw(&view, cx);
    // Until the first paints are over, nothing is answered.
    let quiet = Instant::now() + Duration::from_millis(600);
    wait(&view, cx, "quiet terminals", |_| Instant::now() > quiet);
    // The pane beside the focused one asks.
    peer.print("t3", "\x1b_Ga=q,i=31,f=24,s=1,v=1;AAAA\x1b\\");
    wait(&view, cx, "the answer", |_| !peer.inputs().is_empty());
    let later = Instant::now() + Duration::from_millis(300);
    wait(&view, cx, "any more answers", |_| Instant::now() > later);
    assert_eq!(
        peer.inputs(),
        [("t3".to_owned(), "\x1b_Gi=31;OK\x1b\\".to_owned())]
    );
    // Programs that ask the host for the size of a cell get this window's.
    let cell = view.update(cx, |this, _| this.terminal.own_cell());
    let told = peer.host.viewers().cells();
    for terminal in ["t3", "t4"] {
        let last = told.iter().rfind(|(address, _)| address == terminal);
        let last = last.unwrap_or_else(|| panic!("{terminal} was told no cell size"));
        assert!(last.1[0].as_f64().unwrap_or_default() >= f64::from(cell.0.floor()));
    }
}

#[gpui::test]
fn f39_a_hidden_host_keeps_its_pictures_and_draws_them_nowhere_else(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    peer.print(
        "t3",
        "\x1b[10;3H\x1b_Ga=T,f=24,s=1,v=1,c=4,r=2,i=1;AAAA\x1b\\",
    );
    wait(&view, cx, "the picture", |live| !live.pictures.is_empty());
    assert_eq!(draw(&view, cx).len(), 1);
    view.update(cx, |this, _| this.select_host("elsewhere"));
    assert!(draw(&view, cx).is_empty());
    // A program that asks while nobody looks gets no answer, then or later.
    let quiet = Instant::now() + Duration::from_millis(600);
    wait(&view, cx, "a quiet terminal", |_| Instant::now() > quiet);
    peer.print("t3", "\x1b_Ga=q,i=31,f=24,s=1,v=1;AAAA\x1b\\");
    let later = Instant::now() + Duration::from_millis(300);
    wait(&view, cx, "no answer", |_| Instant::now() > later);
    // It moves while nobody looks.
    peer.print("t3", "\x1b[999;1H\n\n\nMOVED");
    view.update(cx, |this, cx| {
        this.select_host_kind("picture-core", crate::shell::HerdrKind::Herdr2);
        this.terminal.open = true;
        this.poll_terminal(cx);
    });
    wait(&view, cx, "the scroll", |live| text(live).contains("MOVED"));
    let at = cells(&view, cx, (2, 6), (4, 2));
    let drawn = draw(&view, cx);
    assert!(drawn.len() == 1 && near(drawn[0], at), "{drawn:?} {at:?}");
    peer.print("t3", "\x1b_Ga=q,i=32,f=24,s=1,v=1;AAAA\x1b\\");
    wait(&view, cx, "the answer", |_| !peer.inputs().is_empty());
    assert_eq!(
        peer.inputs(),
        [("t3".to_owned(), "\x1b_Gi=32;OK\x1b\\".to_owned())]
    );
}

#[gpui::test]
fn f39_a_picture_stays_inside_its_pane(cx: &mut TestAppContext) {
    let (view, peer, cx) = open(cx);
    send(&view, cx, Command::SplitInDirection(true));
    wait(&view, cx, "two panes", |live| {
        live.surface.as_ref().is_some_and(|s| s.panes.len() == 2)
    });
    draw(&view, cx);
    peer.print(
        "t3",
        "\x1b[1;1H\x1b_Ga=T,f=24,s=1,v=1,c=900,r=900,C=1;AAAA\x1b\\",
    );
    wait(&view, cx, "the picture", |live| !live.pictures.is_empty());
    view.update(cx, |this, _| {
        let live = &this.terminal.live;
        let pane = live.surface.as_ref().and_then(|s| s.panes.first().cloned());
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        assert_eq!(pane.pane_id, "t3");
        assert_eq!(live.pictures[0].clip, pane.inner_rect);
        assert_eq!(*live.pictures[0].pane_id, *pane.pane_id);
    });
    let drawn = draw(&view, cx);
    let pane = view.update(cx, |this, _| this.terminal.live.pictures[0].clip);
    let at = cells(&view, cx, (0, 0), (pane.width, pane.height));
    assert_eq!(drawn.len(), 1);
    let moved = Bounds::new(at.origin, drawn[0].size);
    assert!(near(moved, at), "{drawn:?} {at:?}");
}

fn send(view: &Entity<Smoke>, cx: &mut VisualTestContext, command: Command) {
    view.update(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        core.unwrap_or_else(|| panic!("no session"))
            .send(command)
            .unwrap_or_else(|e| panic!("command: {e}"));
    });
}

#[gpui::test]
fn f39_a_tab_that_returns_without_its_pictures_says_so_until_a_key(cx: &mut TestAppContext) {
    const MISSING: &str = "Pictures printed earlier are not shown again";
    // Its own address: what was left is remembered over all connections.
    let probe = Probe {
        spawn_address: Some("left-tab".into()),
        ..Probe::default()
    };
    let (view, peer, cx) = open_with(cx, probe);
    let shows = |address: &'static str| {
        move |live: &Live| {
            let snapshot = live.snapshot.as_ref();
            snapshot.is_some_and(|s| s.focused_pane_id.as_deref() == Some(address))
        }
    };
    // Without a picture nothing is said.
    send(&view, cx, Command::FocusAddress("t2".into()));
    wait(&view, cx, "the other tab", shows("t2"));
    send(&view, cx, Command::FocusAddress("left-tab".into()));
    wait(&view, cx, "the first tab", shows("left-tab"));
    let quiet = Instant::now() + Duration::from_millis(600);
    wait(&view, cx, "a quiet terminal", |live| {
        assert_ne!(live.status, MISSING);
        Instant::now() > quiet
    });
    peer.print(
        "left-tab",
        "\x1b[10;3H\x1b_Ga=T,f=24,s=1,v=1,c=4,r=2;AAAA\x1b\\",
    );
    wait(&view, cx, "the picture", |live| !live.pictures.is_empty());
    send(&view, cx, Command::FocusAddress("t2".into()));
    wait(&view, cx, "the other tab", shows("t2"));
    assert!(draw(&view, cx).is_empty(), "drawn over another tab");
    send(&view, cx, Command::FocusAddress("left-tab".into()));
    wait(&view, cx, "the notice", |live| live.status == MISSING);
    view.update(cx, |this, _| {
        assert!(this.terminal.live.pictures.is_empty())
    });
    // Any command of the person clears it.
    send(&view, cx, Command::Focus(0));
    wait(&view, cx, "no notice", |live| live.status != MISSING);
}
