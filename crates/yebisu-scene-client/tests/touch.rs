//! What a finger means: on made-up regions, and on the regions that herdr-app
//! really had while it was recorded.

mod support;

use support::{
    Outcome,
    recorded::{APP, unpack},
};
use yebisu_scene_client::{FINGER, Pan, Point, Tap, pan, tap};
use yebisu_scene_wire::{Area, Kinds, Notes, Region};

const PRESS: Kinds = Kinds::PRESS;
const CLICK: Kinds = Kinds::CLICK;

/// Regions in points of a window at scale 2.
fn notes(regions: &[([u16; 4], Kinds)]) -> Notes {
    let region = |([x, y, w, h], kinds): &([u16; 4], Kinds)| Region {
        area: Area {
            x: x * 2,
            y: y * 2,
            w: w * 2,
            h: h * 2,
        },
        kinds: *kinds,
    };
    Notes {
        regions: regions.iter().map(region).collect(),
        ..Notes::default()
    }
}

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// The region a tap was moved to.
fn moved(notes: &Notes, x: f32, y: f32) -> Option<usize> {
    let tap = tap(notes, 2.0, at(x, y));
    if tap.moved_to.is_none() {
        assert_eq!(tap.at, at(x, y), "a tap that is not moved stays exact");
    }
    tap.moved_to
}

fn drags(notes: &Notes, x: f32, y: f32) -> bool {
    matches!(pan(notes, 2.0, at(x, y)), Pan::Drag { .. })
}

#[test]
fn a_near_miss_reaches_a_small_control() {
    // A 12 point cross and a 100 by 60 card, far apart.
    let notes = notes(&[([100, 100, 12, 12], CLICK), ([300, 100, 100, 60], CLICK)]);
    // The cross reaches as far as if it were 44 points wide and high.
    assert_eq!(moved(&notes, 84.5, 106.0), Some(0));
    assert_eq!(moved(&notes, 83.5, 106.0), None);
    assert_eq!(moved(&notes, 106.0, 127.5), Some(0));
    assert_eq!(moved(&notes, 106.0, 128.5), None);
    // The card is large enough: 8 points around it.
    assert_eq!(moved(&notes, 293.0, 130.0), Some(1));
    assert_eq!(moved(&notes, 291.0, 130.0), None);
    // It lands a little inside the nearest edge, not in the middle.
    let landed = tap(&notes, 2.0, at(293.0, 130.0)).at;
    assert_eq!(landed, at(302.0, 130.0));
    // Nothing anywhere, and nowhere.
    assert_eq!(moved(&Notes::default(), 5.0, 5.0), None);
    let nowhere = at(f32::NAN, 106.0);
    assert_eq!(tap(&notes, 2.0, nowhere).moved_to, None);
}

#[test]
fn what_was_hit_is_never_robbed() {
    // A row, a small button in it, and a tiny one right below the row.
    let notes = notes(&[
        ([0, 100, 250, 26], CLICK),
        ([200, 105, 15, 15], CLICK),
        ([20, 128, 10, 10], CLICK),
    ]);
    assert_eq!(moved(&notes, 199.0, 112.0), None, "one point beside the +");
    assert_eq!(moved(&notes, 25.0, 125.5), None, "just above the tiny one");
    // Other ways to react are hits as well.
    for kinds in [
        Kinds::DRAG,
        PRESS,
        PRESS | Kinds::HOVER,
        PRESS | Kinds::HOVER | Kinds::WHEEL | Kinds::FOCUS,
        PRESS | Kinds::WHEEL | Kinds::FOCUS,
    ] {
        let notes = self::notes(&[([0, 0, 200, 200], kinds), ([100, 100, 12, 12], CLICK)]);
        // Plain PRESS is ground here, for it has the button inside.
        let expected = (kinds == PRESS).then_some(1);
        assert_eq!(moved(&notes, 95.0, 106.0), expected, "{kinds:?}");
    }
    // With nothing inside it, raw presses are a control of their own.
    let alone = self::notes(&[([0, 0, 200, 200], PRESS), ([210, 100, 12, 12], CLICK)]);
    assert_eq!(moved(&alone, 199.0, 106.0), None);
}

#[test]
fn hover_and_scroll_regions_are_no_hits() {
    let notes = notes(&[
        ([0, 0, 300, 300], Kinds::SCROLL),
        ([0, 100, 300, 24], Kinds::HOVER),
        ([0, 100, 18, 24], CLICK),
        ([22, 100, 150, 24], CLICK),
    ]);
    // Between the arrow and the name of a heading that shows more on hover.
    assert_eq!(moved(&notes, 19.0, 112.0), Some(2));
    assert_eq!(moved(&notes, 21.5, 112.0), Some(3));
    assert_eq!(moved(&notes, 250.0, 112.0), None);
}

#[test]
fn of_two_the_one_the_finger_is_deeper_in() {
    // 8 points from a large card, 9 points from a cross that reaches 16.
    let notes = notes(&[([0, 0, 100, 100], CLICK), ([116, 40, 12, 12], CLICK)]);
    assert_eq!(moved(&notes, 107.0, 46.0), Some(1));
    assert_eq!(moved(&notes, 101.0, 46.0), Some(0));
    // On a tie the one on top.
    let same = self::notes(&[([100, 0, 20, 20], CLICK), ([60, 0, 20, 20], CLICK)]);
    assert_eq!(moved(&same, 90.0, 10.0), Some(1));
}

/// As herdr-app paints a popup: a sheet over the window that closes it, the
/// body that stops presses, and the entries.
fn popup() -> Notes {
    notes(&[
        ([0, 0, 1000, 800], PRESS | Kinds::FOCUS),
        ([480, 180, 20, 20], CLICK),
        ([0, 0, 1000, 800], PRESS),
        ([500, 200, 200, 90], PRESS),
        ([504, 204, 192, 26], CLICK | Kinds::HOVER),
        ([504, 230, 192, 26], CLICK | Kinds::HOVER),
        ([504, 256, 192, 26], CLICK | Kinds::HOVER),
    ])
}

#[test]
fn a_tap_beside_a_popup_closes_it() {
    let popup = popup();
    // Close to the entries, but outside of the popup.
    assert_eq!(moved(&popup, 498.0, 243.0), None);
    assert_eq!(moved(&popup, 600.0, 292.0), None);
    // Close to a button that the sheet covers.
    assert_eq!(moved(&popup, 478.0, 178.0), None);
    // Between the edge of the popup and an entry.
    assert_eq!(moved(&popup, 502.0, 243.0), Some(5));
    assert_eq!(moved(&popup, 600.0, 285.0), Some(6));
}

#[test]
fn a_frame_around_one_control_is_no_wall() {
    // A wrapper that stops presses, as mods put around buttons.
    let notes = notes(&[
        ([0, 0, 1000, 800], PRESS),
        ([98, 98, 16, 16], PRESS),
        ([100, 100, 12, 12], CLICK),
    ]);
    assert_eq!(moved(&notes, 90.0, 106.0), Some(2));
}

#[test]
fn a_tap_means_no_divider() {
    let notes = notes(&[
        ([0, 0, 1000, 800], PRESS),
        ([265, 0, 6, 800], PRESS),
        ([234, 700, 26, 26], CLICK),
    ]);
    // One point from the divider, two from the button.
    assert_eq!(moved(&notes, 262.0, 712.0), Some(2));
    assert_eq!(moved(&notes, 262.0, 300.0), None);
}

#[test]
fn a_flood_of_regions_does_not_hold_up_the_ui() {
    // As many as the wire allows, all near the finger and none of them usable:
    // each is covered by the next one.
    let mut regions = vec![([0, 0, 1000, 800], PRESS)];
    regions.extend((0..8191).map(|_| ([100, 100, 20, 20], PRESS)));
    regions.push(([90, 90, 300, 300], Kinds::HOVER));
    let notes = notes(&regions);
    let start = std::time::Instant::now();
    for _ in 0..10 {
        moved(&notes, 95.0, 95.0);
        drags(&notes, 95.0, 95.0);
    }
    let took = start.elapsed() / 20;
    println!("{took:?} per decision, unoptimized");
    assert!(took < std::time::Duration::from_millis(50), "{took:?}");
}

#[test]
fn a_moving_finger_scrolls_lists_and_drags_the_rest() {
    let terminal = PRESS | Kinds::HOVER | Kinds::WHEEL | Kinds::FOCUS;
    let notes = notes(&[
        ([0, 0, 1000, 800], PRESS | Kinds::FOCUS),
        // 1, 2: a dock with a list; 3 to 5: its rows.
        ([0, 40, 260, 700], PRESS),
        ([0, 80, 260, 600], Kinds::SCROLL),
        ([8, 80, 244, 26], CLICK | Kinds::HOVER),
        ([8, 110, 244, 26], PRESS | Kinds::HOVER),
        ([8, 140, 244, 18], PRESS | Kinds::HOVER),
        // 6 and 7: a slider and a knob in the list.
        ([100, 200, 120, 14], PRESS),
        ([8, 240, 244, 26], CLICK | Kinds::DRAG),
        // 8: the divider beside it, 9: a terminal.
        ([260, 0, 6, 800], PRESS),
        ([266, 0, 400, 800], terminal),
        // 10: a board that takes raw presses, 11: a card on it that drags.
        ([670, 0, 300, 400], PRESS),
        ([670, 420, 300, 300], PRESS),
        ([700, 500, 100, 60], CLICK | Kinds::DRAG),
        // 13: a slider that says what it is, in a list.
        ([8, 300, 244, 16], PRESS | Kinds::DRAG),
    ]);
    let cases = [
        (100.0, 90.0, false, "a row that is clicked"),
        (100.0, 120.0, false, "a row that hears raw presses"),
        (100.0, 150.0, false, "a thin row as wide as its list"),
        (150.0, 207.0, true, "a slider in a list"),
        (100.0, 250.0, false, "a row that can also be dragged away"),
        (100.0, 308.0, true, "a track as wide as the list"),
        (100.0, 400.0, false, "the list where it is empty"),
        (100.0, 60.0, false, "the dock above the list"),
        (263.0, 400.0, true, "the divider"),
        (400.0, 400.0, false, "the terminal"),
        (800.0, 200.0, true, "a board without anything in it"),
        (800.0, 700.0, false, "ground around a card"),
        (750.0, 530.0, true, "a card where nothing scrolls"),
        (985.0, 300.0, false, "the window itself"),
    ];
    for (x, y, expected, what) in cases {
        assert_eq!(drags(&notes, x, y), expected, "{what}");
    }
    // A finger cannot hit 6 points: beside the divider means the divider.
    assert_eq!(
        pan(&notes, 2.0, at(273.0, 400.0)),
        Pan::Drag {
            from: at(263.0, 400.0)
        }
    );
    assert_eq!(
        pan(&notes, 2.0, at(253.0, 400.0)),
        Pan::Drag {
            from: at(263.0, 400.0)
        }
    );
    assert_eq!(pan(&notes, 2.0, at(275.0, 400.0)), Pan::Scroll);
    // On the handle itself the point stays.
    assert_eq!(
        pan(&notes, 2.0, at(261.0, 400.0)),
        Pan::Drag {
            from: at(261.0, 400.0)
        }
    );
}

#[test]
fn a_covered_divider_does_not_drag() {
    let notes = notes(&[
        ([0, 0, 1000, 800], PRESS),
        ([500, 0, 6, 800], PRESS),
        // A popup with a list over it.
        ([0, 0, 1000, 800], PRESS),
        ([400, 200, 200, 300], PRESS),
        ([400, 200, 200, 300], Kinds::SCROLL),
        ([404, 204, 192, 26], CLICK),
    ]);
    assert_eq!(pan(&notes, 2.0, at(503.0, 300.0)), Pan::Scroll);
    assert_eq!(pan(&notes, 2.0, at(510.0, 215.0)), Pan::Scroll);
}

/// Every different set of regions in the recording, and the scale.
fn recorded_notes() -> Outcome<Vec<(Notes, f32, [f32; 2])>> {
    let mut all: Vec<(Notes, f32, [f32; 2])> = Vec::new();
    for (scene, notes) in unpack(APP).map_err(|error| error.to_string())? {
        if all
            .last()
            .is_none_or(|(last, ..)| last.regions != notes.regions)
        {
            let size = [scene.width, scene.height].map(|side| f32::from(side) / scene.scale);
            all.push((notes, scene.scale, size));
        }
    }
    Ok(all)
}

fn topmost(notes: &Notes, scale: f32, at: Point) -> Option<(usize, &Region)> {
    let [x, y] = [at.x * scale, at.y * scale];
    let inside = |area: Area| {
        let [left, top] = [f32::from(area.x), f32::from(area.y)];
        let [right, bottom] = [left + f32::from(area.w), top + f32::from(area.h)];
        x >= left && x < right && y >= top && y < bottom
    };
    let pressable = CLICK | PRESS | Kinds::DRAG;
    let regions = notes.regions.iter().enumerate();
    regions
        .filter(|(_, region)| region.kinds.has_any(pressable) && inside(region.area))
        .last()
}

#[test]
fn on_real_screens_every_moved_tap_lands_on_what_it_names() -> Outcome {
    let screens = recorded_notes()?;
    let (mut taps, mut moves, mut clicks) = (0, 0, 0);
    for (notes, scale, [width, height]) in &screens {
        for y in (1..*height as u32).step_by(3) {
            for x in (1..*width as u32).step_by(3) {
                let finger = at(x as f32, y as f32);
                let Tap {
                    at: landed,
                    moved_to,
                } = tap(notes, *scale, finger);
                taps += 1;
                let hit = topmost(notes, *scale, finger);
                let on_control = hit.is_some_and(|(_, hit)| {
                    let own = CLICK | Kinds::DRAG | Kinds::HOVER;
                    hit.kinds.has_any(own)
                });
                clicks += u32::from(on_control);
                let Some(index) = moved_to else {
                    assert_eq!(landed, finger);
                    continue;
                };
                assert!(!on_control, "robbed at {finger:?}");
                let (top, _) = topmost(notes, *scale, landed).ok_or("on nothing")?;
                assert_eq!(top, index, "{finger:?} to {landed:?}");
                let far = (landed.x - finger.x).abs().max((landed.y - finger.y).abs());
                assert!(far <= FINGER / 2.0 + 2.0, "{far} points");
                moves += 1;
            }
        }
    }
    println!(
        "{} screens, {taps} taps: {clicks} on a control, {moves} moved to one",
        screens.len()
    );
    assert!(moves > 0 && moves < taps / 10, "{moves} of {taps}");
    Ok(())
}

#[test]
fn on_a_real_screen_the_known_places_behave() -> Outcome {
    let screens = recorded_notes()?;
    let (notes, scale, _) = screens.last().ok_or("no screen")?;
    let kinds_at = |x, y| topmost(notes, *scale, at(x, y)).map(|(_, region)| region.kinds);
    // The gear at the end of the dock, 26 points wide, from 6 points beside it.
    let gear = tap(notes, *scale, at(228.0, 818.0));
    let landed = topmost(notes, *scale, gear.at).ok_or("on nothing")?.1;
    assert_eq!(
        landed.area,
        Area {
            x: 468,
            y: 1611,
            w: 52,
            h: 52
        }
    );
    // A row of the dock and the terminal stay as they are.
    for (x, y) in [(100.0, 510.0), (500.0, 400.0), (900.0, 700.0)] {
        assert!(kinds_at(x, y).is_some());
        assert_eq!(tap(notes, *scale, at(x, y)).moved_to, None, "{x} {y}");
    }
    // The dock scrolls, the terminals scroll, the dividers drag.
    let pan = |x, y| pan(notes, *scale, at(x, y));
    assert_eq!(pan(100.0, 510.0), Pan::Scroll);
    assert_eq!(pan(100.0, 140.0), Pan::Scroll);
    assert_eq!(pan(350.0, 25.0), Pan::Scroll);
    assert_eq!(pan(500.0, 400.0), Pan::Scroll);
    for (x, y) in [(268.0, 300.0), (727.0, 400.0), (100.0, 423.5)] {
        assert!(matches!(pan(x, y), Pan::Drag { .. }), "{x} {y}");
    }
    assert_eq!(
        pan(735.0, 400.0),
        Pan::Drag {
            from: at(727.0, 400.0)
        }
    );
    Ok(())
}
