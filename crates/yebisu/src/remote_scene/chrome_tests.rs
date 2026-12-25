use super::*;

#[test]
fn the_row_takes_as_many_lines_as_its_keys_need() {
    assert_eq!(KEYS, 13);
    let one = KEY + 2.0 * GAP;
    // 13 keys of 44 points, 12 gaps and the two ends.
    let wide = 13.0 * KEY + 12.0 * GAP + 2.0 * PAD;
    assert_eq!(row_height(wide), one);
    assert_eq!(row_height(wide - 1.0), one + KEY + GAP);
    // The narrowest window of an iPad has them in three lines.
    assert_eq!(per_line(320.0), 6);
    assert_eq!(row_height(320.0), 3.0 * (KEY + GAP) + GAP);
    // No width at all is still a row.
    assert_eq!(per_line(0.0), 1);
    assert_eq!(per_line(-50.0), 1);
}

#[test]
fn every_key_has_a_name_for_voiceover() {
    let mut names: Vec<_> = HELD.map(|key| face(key).1).to_vec();
    names.extend(MODIFIERS.map(|modifier| modifier_face(modifier).1));
    assert!(names.iter().all(|name| name.len() > 2));
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), HELD.len() + MODIFIERS.len());
}

#[test]
fn voiceover_hears_whether_a_modifier_stays() {
    assert_eq!(latch_label("Shift", Latch::Off), "Shift");
    let armed = latch_label("Shift", Latch::Armed);
    assert_eq!(armed, "Shift, on for the next key");
    assert_eq!(latch_label("Shift", Latch::Locked), "Shift, locked");
}
