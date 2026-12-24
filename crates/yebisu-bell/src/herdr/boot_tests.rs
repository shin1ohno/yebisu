use super::start_field;

#[test]
fn the_start_time_is_found_behind_any_program_name() {
    let fields = "S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 424242 0 0";
    for name in ["herdr", "a b", "x) R 1 1", ")))", ""] {
        assert_eq!(
            start_field(&format!("77 ({name}) {fields}")),
            Some("424242"),
            "{name}"
        );
    }
    assert_eq!(start_field("77 herdr S 1 2"), None);
    assert_eq!(start_field("77 (herdr) S 1 2"), None);
}
