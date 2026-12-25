//! Which windows lie on top of which, as the host stacks them.

mod support;

use support::{Network, Outcome, Ui, VIEWPORT, arrival, connected, picture, quick};
use yebisu_scene_client::{KeyWindow, Point, Surroundings};
use yebisu_scene_wire::{HostControl, Notes, Viewport};

const SMALL: Viewport = Viewport {
    width: 60,
    height: 40,
    scale: 2.0,
};

#[test]
fn a_popup_lies_over_the_window_and_takes_the_input() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    host.show(&picture(1, VIEWPORT, 1, 1))?;
    ui.until_shade(1)?;
    host.open(2, false)?;
    ui.until(|ui| ui.news.windows.len() == 2)?;
    assert_eq!(ui.shades(), [1], "it has no picture yet");
    host.show(&picture(2, SMALL, 2, 1))?;
    ui.until_shade(2)?;
    assert_eq!(ui.shades(), [1, 2]);
    assert_eq!(ui.screen.title(), Some("window 1"));
    // Both go on.
    for shade in 10..15 {
        host.wait_ready()?;
        host.show(&picture(1, VIEWPORT, shade, 1))?;
        ui.until(|ui| ui.shades() == [shade, 2])?;
    }
    // 100 by 80 points at 10, 20; the popup is 30 by 20 in the middle.
    let around = Surroundings {
        width: 200.0,
        height: 200.0,
        scale: 2.0,
        ..Surroundings::default()
    };
    let mut fit = around.fit().ok_or("no room")?;
    (fit.bounds.x, fit.bounds.y) = (10.0, 20.0);
    (fit.bounds.width, fit.bounds.height) = (100.0, 80.0);
    let hit = |x, y| {
        let (shown, at) = ui.screen.hit(&fit, Point { x, y })?;
        Some((shown.window(), at.x, at.y))
    };
    assert_eq!(hit(45.0, 50.0), Some((2, 0.0, 0.0)));
    assert_eq!(hit(44.0, 50.0), Some((1, 34.0, 30.0)));
    assert_eq!(hit(5.0, 50.0), None);
    host.say(&HostControl::Closed { win: 2 })?;
    ui.until_shade(14)?;
    assert_eq!(ui.shades(), [14]);
    // The last window closes: its picture stays, but takes no input.
    host.say(&HostControl::Closed { win: 1 })?;
    ui.until(|ui| ui.news.windows.is_empty())?;
    assert!(ui.screen.front().is_none() && !ui.screen.is_live());
    assert_eq!(ui.shades(), [14]);
    Ok(())
}

#[test]
fn a_new_main_window_covers_all_before_it() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    host.show(&picture(1, VIEWPORT, 1, 1))?;
    host.open(2, false)?;
    host.show(&picture(2, SMALL, 2, 1))?;
    ui.until(|ui| ui.shades() == [1, 2])?;
    host.open(3, true)?;
    ui.until(|ui| ui.news.windows.len() == 3)?;
    assert_eq!(ui.shades(), [1, 2], "nothing to cover them with yet");
    host.wait_ready()?;
    host.show(&picture(3, VIEWPORT, 3, 1))?;
    ui.until(|ui| ui.shades() == [3])?;
    assert_eq!(ui.screen.title(), Some("window 3"));
    // Late pictures of the covered ones are not painted and hold nothing up.
    for shade in 10..20 {
        host.wait_ready()?;
        host.show(&picture(1, VIEWPORT, shade, 1))?;
        ui.until(|ui| ui.taken.contains(&shade))?;
        assert_eq!(ui.shades(), [3]);
    }
    host.wait_ready()?;
    host.say(&HostControl::Closed { win: 3 })?;
    ui.until(|ui| ui.shades() == [19, 2])
}

#[test]
fn windows_lie_in_the_order_of_their_numbers() -> Outcome {
    // This client comes when window 3 already covers 1 and 2, so the host
    // tells of those only after it closes, when 4 still lies on top.
    let (mut ui, hosts) = Network::default().link(quick())?;
    let mut host = arrival(&hosts)?;
    host.control()?;
    for (win, viewport, shade) in [(3, VIEWPORT, 3), (4, SMALL, 4)] {
        host.open(win, viewport == VIEWPORT)?;
        host.show(&picture(win, viewport, shade, 1))?;
    }
    ui.until(|ui| ui.shades() == [3, 4])?;
    host.wait_ready()?;
    host.say(&HostControl::Closed { win: 3 })?;
    host.open(1, true)?;
    host.open(2, false)?;
    host.show(&picture(2, SMALL, 2, 1))?;
    ui.until(|ui| ui.shades() == [2, 4])?;
    host.wait_ready()?;
    host.show(&picture(1, VIEWPORT, 1, 1))?;
    ui.until(|ui| ui.shades() == [1, 2, 4])?;
    assert_eq!(ui.shade(), Some(4), "in front for keys");
    // A new title moves nothing, also of a window that is covered.
    host.open(5, true)?;
    host.wait_ready()?;
    host.show(&picture(5, VIEWPORT, 5, 1))?;
    ui.until(|ui| ui.shades() == [5])?;
    let title = "changed".to_owned();
    host.say(&HostControl::Window {
        win: 1,
        title: title.clone(),
        main: true,
    })?;
    ui.until(|ui| ui.news.windows.iter().any(|window| window.title == title))?;
    let order: Vec<_> = ui.news.windows.iter().map(|window| window.win).collect();
    assert_eq!((order, ui.shades()), (vec![1, 2, 4, 5], vec![5]));
    // Uncovered again it looks as before, so the host sends no picture.
    host.say(&HostControl::Closed { win: 5 })?;
    ui.until(|ui| ui.shades() == [1, 2, 4])?;
    assert_eq!(ui.screen.title(), Some("changed"));
    Ok(())
}

#[test]
fn the_window_in_front_says_what_the_keys_need() -> Outcome {
    let (mut ui, mut host, _hosts) = connected()?;
    let notes = Notes {
        accepts_text: true,
        ..Notes::default()
    };
    let bytes = host.encode(&picture(1, VIEWPORT, 1, 1), &notes)?;
    host.write(&bytes)?;
    ui.until_shade(1)?;
    let window = |ui: &Ui| ui.screen.front().map(|shown| shown.key_window());
    let expected = |win, accepts_text| {
        Some(KeyWindow {
            connection: 1,
            win,
            accepts_text,
        })
    };
    assert_eq!(window(&ui), expected(1, true));
    host.open(2, false)?;
    host.show(&picture(2, SMALL, 2, 1))?;
    ui.until_shade(2)?;
    assert_eq!(window(&ui), expected(2, false));
    Ok(())
}
