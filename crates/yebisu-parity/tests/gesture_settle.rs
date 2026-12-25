//! Where a row rests after a sideways pan (same rule as the Hosts row).
use yebisu_parity::gesture::settle;

const WIDTH: f32 = 96.0;

#[test]
fn a_row_more_than_half_open_settles_open_and_any_other_closes() {
    assert_eq!(settle(-WIDTH, WIDTH), -WIDTH);
    assert_eq!(settle(-WIDTH / 2.0 - 1.0, WIDTH), -WIDTH);
    assert_eq!(settle(-WIDTH / 2.0, WIDTH), 0.0);
    assert_eq!(settle(-1.0, WIDTH), 0.0);
    assert_eq!(settle(0.0, WIDTH), 0.0);
    assert_eq!(settle(-10.0, 0.0), 0.0, "a row with no room to scroll");
}

#[test]
fn a_number_that_is_not_a_place_settles_closed() {
    assert_eq!(settle(f32::NAN, WIDTH), 0.0);
    assert_eq!(settle(-60.0, f32::NAN), 0.0);
    assert_eq!(settle(-60.0, f32::INFINITY), 0.0);
    assert_eq!(settle(f32::NEG_INFINITY, f32::INFINITY), 0.0);
    assert_eq!(settle(-60.0, -96.0), 0.0);
    assert_eq!(settle(f32::INFINITY, WIDTH), 0.0);
}
