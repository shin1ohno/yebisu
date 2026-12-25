use super::*;

fn text(rows: impl IntoIterator<Item = impl AsRef<str>>) -> Text {
    let mut text = Text::default();
    rows.into_iter().for_each(|row| text.row(row.as_ref()));
    text
}

fn numbered(range: std::ops::Range<u32>) -> Vec<String> {
    range
        .map(|n| format!("line {n:06} of the program"))
        .collect()
}

fn tail(rows: &[String], screen: usize) -> Tail {
    Tail {
        text: text(rows),
        screen,
        ..Tail::default()
    }
}

#[test]
fn what_a_program_printed_meanwhile_follows_the_overlap() {
    let ours = tail(&numbered(100..220), 40);
    let found = ours.find(&text(numbered(150..400)), false);
    let expected = Overlap {
        known: 70,
        last: 69,
        proven: true,
    };
    assert_eq!(found, expected);
}

#[test]
fn a_line_that_went_on_is_not_known() {
    let mut rows = numbered(0..50);
    rows.push("line 0000".to_owned());
    let found = tail(&rows, 0).find(&text(numbered(0..60)), false);
    assert_eq!((found.known, found.last, found.proven), (50, 50, true));
}

#[test]
fn rows_that_wrap_elsewhere_still_overlap() {
    let long = "abcdefghij".repeat(30);
    let ours = [numbered(0..20), vec![long.clone()]].concat();
    let theirs = [
        numbered(5..20),
        vec![long[..200].to_owned(), long[200..].to_owned()],
        numbered(20..22),
    ]
    .concat();
    let found = tail(&ours, 0).find(&text(&theirs), false);
    assert_eq!((found.known, found.last, found.proven), (17, 16, true));
}

#[test]
fn lost_lines_prove_nothing() {
    let ours = tail(&numbered(0..200), 80);
    let found = ours.find(&text(numbered(5000..7000)), true);
    assert_eq!(found, NOTHING);
}

#[test]
fn a_little_at_the_very_start_of_history_is_enough_if_it_is_no_accident() {
    let ours = tail(&numbered(0..200), 80);
    // Three lines are 66 characters; two are not enough.
    assert!(ours.find(&text(numbered(197..900)), false).proven);
    assert!(!ours.find(&text(numbered(198..900)), false).proven);
}

#[test]
fn equal_lines_prove_nothing() {
    let same = vec!["y".to_owned(); 300];
    let found = tail(&same, 180).find(&text(&same), true);
    assert!(!found.proven);
    assert!(found.known < 200, "rather twice than never");
    // A block that comes again and again is no better.
    let block: Vec<_> = (0..3000)
        .map(|n| format!("step {} of the loop", n % 200))
        .collect();
    let found = tail(&block[..220], 100).find(&text(&block), false);
    assert!(!found.proven);
    assert_eq!(found.known, 20, "the first of the places");
}

#[test]
fn a_redrawn_prompt_leaves_a_doubt_but_repeats_nothing() {
    let mut ours = numbered(0..100);
    ours.extend(["", "* Thinking 12s", "> "].map(str::to_owned));
    let mut theirs = numbered(40..130);
    theirs.extend(["", "* Thinking 19s", "> "].map(str::to_owned));
    let found = tail(&ours, 60).find(&text(&theirs), true);
    assert_eq!((found.known, found.proven), (60, false));
}

#[test]
fn masked_characters_agree_but_prove_nothing() {
    let mut rows = numbered(0..30);
    rows[25] = "key ****************".to_owned();
    let mut theirs = numbered(0..40);
    theirs[25] = "key sk-1234567890abc".to_owned();
    let mut ours = tail(&rows, 10);
    assert!(!ours.find(&text(&theirs), false).proven);
    ours.masked = true;
    let found = ours.find(&text(&theirs), false);
    assert_eq!((found.known, found.proven), (30, true));
    let mut stars = tail(&vec!["*".repeat(100); 3], 0);
    stars.masked = true;
    assert!(!stars.find(&text(numbered(0..40)), false).proven);
}

#[test]
fn a_nearly_empty_screen_proves_something_only_for_a_moment() {
    let ours = tail(&["$ ".to_owned()], 0);
    let same = text(["$", "", ""]);
    let found = ours.find(&same, true);
    assert_eq!((found.known, found.last, found.proven), (1, 0, true));
    assert!(!ours.find(&same, false).proven);
    assert!(!ours.find(&text(["% ls"]), true).proven);
    let blank = Tail::default().find(&text(["", "first words"]), true);
    assert_eq!((blank.known, blank.last, blank.proven), (0, 0, true));
}

#[test]
fn a_hopeless_search_ends_soon() {
    // Every row nearly agrees with every other one.
    let ours: Vec<_> = (0..220)
        .map(|n| format!("{}{}", "-".repeat(199), n % 2))
        .collect();
    let theirs = vec!["-".repeat(200); 2800];
    let since = std::time::Instant::now();
    let found = tail(&ours, 100).find(&text(&theirs), true);
    assert!(!found.proven);
    assert!(since.elapsed().as_secs() < 20, "{:?}", since.elapsed());
}
