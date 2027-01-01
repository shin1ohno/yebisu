use super::{Place, Selection};
use crate::host_files::text;

fn copied(selection: Selection, lines: &[&str]) -> String {
    let shown: Vec<_> = lines.iter().map(|line| text::line(line, 2000)).collect();
    selection.copy(lines.len(), |index| {
        Some((*lines.get(index)?, shown.get(index)?))
    })
}

fn place(line: usize, byte: usize) -> Place {
    Place { line, byte }
}

#[test]
fn taps_select_a_line_then_up_to_another_then_nothing() {
    let one = Selection::tapped(None, 4);
    assert_eq!(one, Some(Selection::lines(4, 4)));
    let three = Selection::tapped(one, 6);
    assert_eq!(three, Some(Selection::lines(4, 6)));
    assert_eq!(three.map(|selection| selection.count()), Some(3));
    assert_eq!(Selection::tapped(three, 1), Some(Selection::lines(1, 6)));
    assert_eq!(Selection::tapped(one, 4), None);
}

#[test]
fn a_copy_has_the_files_tabs_and_not_what_the_screen_adds() {
    let lines = ["\tlet x = 1;", "", "é\ty\u{202e}z"];
    assert_eq!(
        copied(Selection::lines(0, 2), &lines),
        "\tlet x = 1;\n\né\tyz"
    );
    // Drawn: four blanks, then the text.
    assert_eq!(
        copied(Selection::between(place(0, 7), place(0, 4)), &lines),
        "let"
    );
    assert_eq!(
        copied(Selection::between(place(2, 5), place(2, 6)), &lines),
        "y"
    );
    assert_eq!(copied(Selection::lines(2, 9), &lines), "é\tyz");
    let long = "x".repeat(5000);
    assert_eq!(
        copied(Selection::lines(0, 0), &[&long]),
        long,
        "cut on screen only"
    );
}
