//! Settings › Sidebar › Working agents: Turning ring. The ring follows the
//! display's frames (issue 30) while the app itself is not drawn again.
use super::{
    working_still::{all_agents, working},
    *,
};
use crate::{motion::MotionRoot, shell::working_ring::PAINTED};
use sheprd_client::protocol::AgentStatus;

/// Goes `ms` on, then delivers one frame of the display. Returns how many had
/// asked for it, and the angle of the rings painted (every agent's is the
/// same).
pub(super) fn frame(cx: &mut VisualTestContext, ms: u64) -> (usize, Vec<f64>) {
    PAINTED.with(|painted| painted.borrow_mut().clear());
    cx.executor().advance_clock(Duration::from_millis(ms));
    let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let mut angles = PAINTED.with(|painted| painted.borrow().clone());
    angles.dedup();
    (asked, angles)
}

/// The window as the app opens it, with one agent at work.
pub(super) fn turning(
    cx: &mut TestAppContext,
) -> (Entity<Smoke>, working_still::Costs, &mut VisualTestContext) {
    let (view, costs, cx) = working(cx);
    view.update(cx, |this, _| this.sidebar_look.working_turns = true);
    let motions = view.read_with(cx, |this, _| this.motions.clone());
    let app = view.clone();
    cx.update(|window, cx| {
        window.replace_root(cx, |_, cx| MotionRoot::new(app.into(), motions, cx));
        window.activate_window();
    });
    cx.run_until_parked();
    // The first frame shows where the ring goes, the next one that nothing
    // lies over it.
    frame(cx, 0);
    frame(cx, 0);
    (view, costs, cx)
}

#[gpui::test]
fn issue_30_the_working_ring_turns_with_every_frame_of_the_display(cx: &mut TestAppContext) {
    let (view, costs, cx) = turning(cx);
    let (_, start) = frame(cx, 0);
    let [start] = start[..] else {
        panic!("one ring: {start:?}");
    };
    let drawn = costs.now(&view, cx);
    for step in 1..=100_u32 {
        let (asked, angles) = frame(cx, 8);
        assert_eq!(asked, 1, "frame {step}: one request for the next");
        let expected = (start + f64::from(step) * 3.2).rem_euclid(360.);
        let [angle] = angles[..] else {
            panic!("frame {step}: {angles:?}");
        };
        assert!((angle - expected).abs() < 0.01, "{angle} at frame {step}");
    }
    assert_eq!(costs.now(&view, cx), drawn, "the app was drawn again");

    // A sheet over the sidebar hides the ring, and closing it shows it again.
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
    });
    cx.run_until_parked();
    frame(cx, 8);
    assert_eq!(frame(cx, 8).1, [0.; 0], "painted over the sheet");
    assert_eq!(frame(cx, 8).0, 0, "frames for a ring nobody sees");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.end_settings_modal(window, cx));
    });
    cx.run_until_parked();
    frame(cx, 8);
    assert_eq!(frame(cx, 8).1.len(), 1, "back after the sheet");

    // Reduce Motion, and an agent at rest, ask for no frame.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.run_until_parked();
    frame(cx, 8);
    assert_eq!(frame(cx, 8), (0, vec![]), "Reduce Motion");
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.run_until_parked();
    frame(cx, 8);
    assert_eq!(frame(cx, 8).1.len(), 1, "and without it");
    all_agents(&view, cx, AgentStatus::Idle);
    costs.settle(&view, cx);
    assert_eq!(frame(cx, 8), (0, vec![]), "an idle agent");
}
