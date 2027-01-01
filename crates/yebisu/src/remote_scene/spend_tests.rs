use super::*;
use yebisu_scene_wire::{Background, Fix, Inset, Matrix, Rgba};

const INK: Rgba = Rgba::new(1, 2, 3, 255);

fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect { x, y, w, h }
}

#[test]
fn only_what_is_seen_counts() {
    let clip = Area {
        x: 10,
        y: 10,
        w: 20,
        h: 30,
    };
    let fill = |rect| Paint::Fill { rect, color: INK };
    assert_eq!(seen(&fill(rect(0, 0, 100, 100)), clip), 600);
    assert_eq!(seen(&fill(rect(25, 35, 100, 100)), clip), 25);
    assert_eq!(seen(&fill(rect(30, 10, 100, 100)), clip), 0);
    assert_eq!(
        seen(&fill(rect(i32::MIN, i32::MIN, u32::MAX, u32::MAX)), clip),
        600
    );
    let shadow = |inset| Paint::Shadow {
        shape: rect(40, 40, 10, 10),
        radii: [Fix::ZERO; 4],
        sigma: Fix::from_px(5.0),
        color: INK,
        inset,
    };
    // It reaches 15 pixels beyond its shape.
    assert_eq!(seen(&shadow(None), clip), 5 * 15);
    let element = Inset {
        rect: rect(0, 0, 11, 11),
        radii: [Fix::ZERO; 4],
    };
    assert_eq!(seen(&shadow(Some(element)), clip), 1);
    let line = |wavy| Paint::Line {
        x: 0,
        y: 12,
        width: 15,
        thickness: 2,
        color: INK,
        wavy,
    };
    assert_eq!(
        (seen(&line(false), clip), seen(&line(true), clip)),
        (10, 30)
    );
    // These are counted once their place is known.
    let path = Paint::Path {
        path: 1,
        x: 0,
        y: 0,
        background: Background::Solid(INK),
    };
    let turned = Paint::Mask {
        tile: 1,
        rect: rect(0, 0, 100, 100),
        color: INK,
        matrix: Some(Matrix {
            linear: [1.0, 0.0, 0.0, 1.0],
            translation: [0.0; 2],
        }),
    };
    assert_eq!((seen(&path, clip), seen(&turned, clip)), (0, 0));
}

#[test]
fn all_windows_share_what_there_is() {
    let whole = 100 * 100;
    let mut spend = Spend::on(whole);
    assert_eq!(spend.begin_window(1.0, 10), 10);
    for at in 0..MAX_PAINTED_WINDOWS {
        assert!(spend.pixels(whole), "{at}");
    }
    assert!(!spend.pixels(1), "nothing is left");
    // A window above it brings nothing with it.
    assert_eq!(spend.begin_window(1.0, MAX_OPERATIONS), MAX_OPERATIONS - 10);
    assert!(!spend.pixels(1));
    assert!(spend.pixels(0));
    assert_eq!(spend.begin_window(1.0, 1), 0);
}

/// The picture of a window before a resize, or of one that is too large.
#[test]
fn a_shrunk_window_costs_what_it_covers() {
    let mut spend = Spend::on(100 * 100);
    spend.begin_window(0.5, 1);
    for at in 0..MAX_PAINTED_WINDOWS {
        assert!(spend.pixels(200 * 200), "{at}");
    }
    assert!(!spend.pixels(2));
}

#[test]
fn what_does_not_fit_leaves_room_for_what_does() {
    let mut spend = Spend::default();
    assert!(!spend.vertices(MAX_VERTICES + 1));
    assert!(spend.vertices(MAX_VERTICES));
    assert!(!spend.vertices(1));
    let groups = (0..).take_while(|_| spend.group()).count();
    assert_eq!(groups, MAX_GROUPS);
    let groups = (0..).take_while(|_| spend.outline_group()).count();
    assert_eq!(groups, MAX_OUTLINE_GROUPS);
}
