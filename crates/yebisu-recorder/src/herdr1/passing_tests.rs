use super::*;

const ROWS: usize = 24;

fn rows(lines: &[String]) -> Vec<Row> {
    let mut rows: Vec<Row> = lines.iter().map(|line| Row::plain(line, false)).collect();
    rows.resize(rows.len().max(ROWS), Row::default());
    rows
}

fn numbered(name: &str, from: usize, count: usize) -> Vec<String> {
    (from..from + count)
        .map(|n| format!("{name} {n}"))
        .collect()
}

struct Case {
    was: Vec<String>,
    now: Vec<String>,
    history: bool,
    resized: bool,
    entered: bool,
    reads: u64,
    started: bool,
}

fn case(was: &[String], now: &[String]) -> Case {
    Case {
        was: was.to_vec(),
        now: now.to_vec(),
        history: true,
        resized: false,
        entered: false,
        reads: 3,
        started: true,
    }
}

impl Case {
    fn judge(&self) -> Passed {
        let was = rows(&self.was);
        let now: Vec<Placed> = rows(&self.now)
            .into_iter()
            .map(|row| Placed {
                line: 0,
                before: 0,
                row,
            })
            .collect();
        Sight {
            was: &was,
            now: &now,
            rows: ROWS,
            resized: self.resized,
            history: self.history,
            entered: self.entered,
            reads: self.reads,
            started: self.started,
        }
        .judge()
    }

    fn lost(&self) -> bool {
        self.judge().lost
    }
}

/// Lines of a shell with something else below them.
fn below(name: &str, from: usize, count: usize) -> Vec<String> {
    let mut lines = numbered("above", 0, 12);
    lines.extend(numbered(name, from, count));
    lines
}

#[test]
fn a_window_that_rolled_on_lost_lines() {
    let mut rolls = case(&below("roll", 0, 6), &below("roll", 100, 6));
    assert!(rolls.lost());
    // One write cannot have shown two of them.
    rolls.reads = 1;
    assert!(!rolls.lost());
    // Half of it is still there.
    assert!(!case(&below("roll", 0, 6), &below("roll", 3, 6)).lost());
}

#[test]
fn a_prompt_a_spinner_and_counting_rows_are_no_window() {
    let three = below("› ask me", 0, 3);
    assert!(!case(&three, &below("choose one", 7, 3)).lost());
    let layers = |done: usize| -> Vec<String> {
        let names = ["ape", "bee", "cat", "dog", "eel", "fox"];
        let rows = names.map(|name| format!("{name}: Downloading {done} of 99 MB"));
        rows.to_vec()
    };
    assert!(!case(&layers(3), &layers(40)).lost());
}

#[test]
fn rows_that_scrolled_out_are_not_lost_but_rows_wiped_away_are() {
    let before = numbered("line", 0, ROWS);
    let mut after = numbered("line", 0, 40);
    assert!(!case(&before, &after).lost());
    // The screen was wiped while more came: the last ones went with it.
    after = numbered("line", 0, 10);
    after.push("$ ".to_owned());
    after.resize(ROWS + 10, String::new());
    assert!(case(&before, &after).lost());
}

#[test]
fn a_screen_without_history_is_judged_by_what_is_left_of_it() {
    let bare = |was: &[String], now: &[String], reads: u64| {
        let mut case = case(was, now);
        (case.history, case.reads) = (false, reads);
        case.judge()
    };
    let screen = |from| numbered("row", from, ROWS);
    let scrolled = bare(&screen(0), &screen(10), 5);
    assert_eq!((scrolled.lost, scrolled.runs), (false, true));
    assert!(
        bare(&screen(0), &screen(40), 1).lost,
        "one write may hold it"
    );
    // Cleared, with something else on it.
    let few = numbered("$ make", 0, 3);
    assert!(bare(&few, &["ready".to_owned()], 2).lost);
    assert!(!bare(&few, &["ready".to_owned()], 1).lost);
    // A line that counts is still that line.
    let spin = |n: usize| vec![format!("⠋ working {n}s")];
    assert!(!bare(&spin(1), &spin(2), 9).lost);
}

#[test]
fn a_screen_that_shows_no_more_than_a_prompt_may_have_been_cleared() {
    let bare = |was: &[&str], now: &[&str], reads: u64| {
        let lines = |rows: &[&str]| rows.iter().map(|row| (*row).to_owned()).collect::<Vec<_>>();
        let mut case = case(&lines(was), &lines(now));
        (case.history, case.reads) = (false, reads);
        case
    };
    let prompt = ["~/work main", "$ "];
    let typed = ["~/work main", "$ make test; clear"];
    let more = ["~/work main", "$ ls", "a", "b", "~/work main", "$ "];
    for was in [&prompt[..], &typed, &more] {
        assert!(bare(was, &prompt, 3).lost(), "{was:?}");
        assert!(!bare(was, &prompt, 1).lost(), "{was:?}: one write");
    }
    assert!(!bare(&prompt, &typed, 9).lost(), "only typed");
    assert!(bare(&prompt, &[], 2).lost());
    // Nothing was there, and nothing is; or each row had a read of its own.
    assert!(bare(&[], &[], 2).lost());
    assert!(!bare(&[], &["Compiling a", "Compiling b"], 3).lost());
    assert!(bare(&[], &["$ "], 3).lost());
    // The shell of a new pane says a lot before its first prompt.
    let mut first = bare(&[], &["$ "], 8);
    first.started = false;
    assert!(!first.lost());
    first.reads = 15;
    assert!(first.lost());
}

#[test]
fn a_new_size_is_compared_by_lines() {
    let mut resized = case(&numbered("a line of some length", 0, 20), &[]);
    (resized.resized, resized.history) = (true, false);
    resized.now = numbered("a line of some length", 5, 12);
    assert!(!resized.lost());
    resized.now = numbered("another line of the same", 80, 20);
    assert!(resized.lost());
    // Cut to a narrower screen it is still the same line.
    let cut = numbered("a line of some length", 5, 12);
    resized.now = cut.iter().map(|line| line[..20].to_owned()).collect();
    assert!(!resized.lost());
}

#[test]
fn a_history_begins_with_the_screen_it_grew_from() {
    let placed = |lines: &[String]| -> Vec<Placed> {
        let rows = rows(lines).into_iter();
        rows.map(|row| Placed {
            line: 0,
            before: 0,
            row,
        })
        .collect()
    };
    let before = numbered("line", 0, 8);
    assert_eq!(
        leads(&rows(&before), &placed(&numbered("line", 0, 90))),
        Some(true)
    );
    assert_eq!(
        leads(&rows(&before), &placed(&numbered("line", 4, 90))),
        Some(false)
    );
    assert_eq!(leads(&rows(&[]), &placed(&before)), None);
    // A program that draws its last rows again.
    let mut drawn = numbered("line", 0, 6);
    drawn.extend(numbered("more", 0, 50));
    assert_eq!(leads(&rows(&before), &placed(&drawn)), Some(true));
    // A line of progress gave way to output; a prompt alone was cleared.
    let progress = ["$ make", "⠋ working"].map(str::to_owned);
    let mut after = vec!["$ make".to_owned()];
    after.extend(numbered("made", 0, 50));
    assert_eq!(leads(&rows(&progress), &placed(&after)), Some(true));
    assert_eq!(
        leads(&rows(&progress[..1]), &placed(&after[1..])),
        Some(false)
    );
}
