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
    let found = ours.find(&text(numbered(150..400)));
    let expected = Overlap {
        known: 70,
        last: 69,
        same: false,
    };
    assert_eq!(found, expected);
}

#[test]
fn a_line_that_went_on_is_not_known() {
    let mut rows = numbered(0..50);
    rows.push("line 0000".to_owned());
    let found = tail(&rows, 0).find(&text(numbered(0..60)));
    assert_eq!((found.known, found.last, found.same), (50, 50, false));
}

#[test]
fn rows_that_wrap_elsewhere_still_overlap() {
    let long = "abcdefghij".repeat(30);
    let ours = [numbered(0..20), vec![long.clone()]].concat();
    let theirs = [
        numbered(5..20),
        vec![long[..200].to_owned(), long[200..].to_owned()],
    ]
    .concat();
    let found = tail(&ours, 0).find(&text(&theirs));
    assert_eq!((found.known, found.last), (17, 16));
    let found = tail(&ours, 20).find(&text(&theirs));
    assert!(found.same, "the screen alone is there whole");
}

#[test]
fn only_a_screen_that_is_still_the_same_is_the_same() {
    let ours = tail(&numbered(100..220), 40);
    assert!(ours.find(&text(numbered(100..220))).same);
    assert!(ours.find(&text(numbered(140..220))).same);
    // One row of the screen is gone, or one came behind it.
    assert!(!ours.find(&text(numbered(141..220))).same);
    assert!(!ours.find(&text(numbered(100..221))).same);
    let mut other = numbered(100..220);
    other[119] = "line 000219 of the programme".to_owned();
    assert!(!ours.find(&text(&other)).same);
}

#[test]
fn lost_lines_prove_nothing() {
    let ours = tail(&numbered(0..200), 80);
    let found = ours.find(&text(numbered(5000..7000)));
    assert_eq!(found, NOTHING);
}

#[test]
fn a_little_at_the_very_start_of_history_joins_if_it_is_no_accident() {
    let ours = tail(&numbered(0..200), 80);
    // Three lines are 66 characters; two are not enough.
    assert_eq!(ours.find(&text(numbered(197..900))).known, 3);
    assert_eq!(ours.find(&text(numbered(198..900))), NOTHING);
}

#[test]
fn equal_lines_prove_nothing() {
    let same = vec!["y".to_owned(); 300];
    let found = tail(&same, 180).find(&text(&same));
    assert!(!found.same);
    assert!(found.known < 200, "rather twice than never");
    // A block that comes again and again is no better.
    let block: Vec<_> = (0..3000)
        .map(|n| format!("step {} of the loop", n % 200))
        .collect();
    let found = tail(&block[..220], 100).find(&text(&block));
    assert!(!found.same);
    assert_eq!(found.known, 20, "the first of the places");
}

#[test]
fn a_redrawn_prompt_repeats_nothing() {
    let mut ours = numbered(0..100);
    ours.extend(["", "* Thinking 12s", "> "].map(str::to_owned));
    let mut theirs = numbered(40..100);
    theirs.extend(["", "* Thinking 19s", "> "].map(str::to_owned));
    let found = tail(&ours, 60).find(&text(&theirs));
    assert_eq!((found.known, found.same), (60, false));
}

#[test]
fn masked_characters_agree_but_count_for_nothing() {
    let mut rows = numbered(0..30);
    rows[25] = "key ****************".to_owned();
    let mut theirs = numbered(0..30);
    theirs[25] = "key sk-1234567890abc".to_owned();
    let mut ours = tail(&rows, 10);
    assert!(!ours.find(&text(&theirs)).same);
    ours.masked = true;
    let found = ours.find(&text(&theirs));
    assert_eq!((found.known, found.same), (30, true));
    // Another text with the same few words beside the masked ones.
    let mostly = |secret: &str| {
        vec![format!(
            "{} the forty characters behind it that all agree",
            secret
        )]
    };
    let mut stars = tail(&mostly(&"*".repeat(100)), 0);
    stars.masked = true;
    assert!(!stars.find(&text(mostly(&"0123456789".repeat(10)))).same);
    let mut stars = tail(&vec!["*".repeat(100); 3], 0);
    stars.masked = true;
    assert_eq!(stars.find(&text(numbered(0..40))), NOTHING);
}

#[test]
fn a_nearly_empty_screen_joins_and_proves_nothing() {
    let ours = tail(&["$ ".to_owned()], 0);
    let found = ours.find(&text(["$", "", ""]));
    assert_eq!((found.known, found.last, found.same), (1, 0, false));
    assert_eq!(ours.find(&text(["% ls"])), NOTHING);
    // Two blank screens, and one behind which 50000 lines have passed.
    for theirs in [
        text([""; 3]),
        text(["", "first words"]),
        text(numbered(0..9)),
    ] {
        let blank = Tail::default().find(&theirs);
        assert_eq!((blank.known, blank.last, blank.same), (0, 0, false));
    }
}

#[test]
fn a_hopeless_search_ends_soon() {
    // Every row nearly agrees with every other one.
    let ours: Vec<_> = (0..220)
        .map(|n| format!("{}{}", "-".repeat(199), n % 2))
        .collect();
    let theirs = vec!["-".repeat(200); 2800];
    let since = std::time::Instant::now();
    let found = tail(&ours, 100).find(&text(&theirs));
    assert!(!found.same);
    assert!(since.elapsed().as_secs() < 20, "{:?}", since.elapsed());
}
