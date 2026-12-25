use super::*;
use crate::herdr1::row::Row;

fn snapshot(lines: Vec<String>) -> Snapshot {
    Snapshot {
        base: lines.len() as u64,
        cols: 80,
        rows: 1,
        above: lines.len(),
        lines,
        open: 0,
        cut: false,
        whole: true,
        depth: 0,
        screen: vec![Row::default()],
        owners: Vec::new(),
    }
}

fn lines(from: usize, to: usize) -> Vec<String> {
    (from..to)
        .map(|n| format!("test result {n}: ok in {}ms", n * 7))
        .collect()
}

fn at(line: usize) -> Place {
    Place { line, skip: 0 }
}

#[test]
fn a_recording_goes_on_where_it_ended() {
    let joint = join(&lines(0, 100), &snapshot(lines(50, 200)));
    assert_eq!((joint.place, joint.proven), (at(50), true));
    // Rows wrapped otherwise and blanks lost are the same text.
    let mut rows = lines(0, 100);
    let last = rows.pop().unwrap_or_default();
    let (a, b) = last.split_at(9);
    rows.extend([a.to_owned(), b.to_owned(), String::new()]);
    let joint = join(&rows, &snapshot(lines(50, 200)));
    assert_eq!((joint.place, joint.proven), (at(50), true));
}

#[test]
fn a_masked_character_agrees_but_proves_nothing() {
    let mut rows = lines(0, 100);
    rows[98] = "test result **: ok in 686ms".to_owned();
    assert!(join(&rows, &snapshot(lines(50, 200))).proven);
    let stars = vec!["*".repeat(80); 20];
    assert!(!join(&stars, &snapshot(lines(50, 200))).proven);
}

#[test]
fn a_redrawn_prompt_is_found_but_not_proven() {
    let mut rows = lines(0, 100);
    rows.push("> what next?".to_owned());
    let mut now = lines(50, 100);
    now.push("> and another question".to_owned());
    let joint = join(&rows, &snapshot(now));
    assert_eq!((joint.place, joint.proven), (at(50), false));
}

#[test]
fn what_occurs_twice_keeps_the_first() {
    let mut now = lines(0, 20);
    now.extend(lines(0, 20));
    now.extend(lines(500, 510));
    let joint = join(&lines(10, 20), &snapshot(now));
    assert_eq!((joint.place, joint.proven), (at(20), false));
}

#[test]
fn nothing_in_common_is_nothing_known() {
    let joint = join(&lines(0, 100), &snapshot(lines(300, 400)));
    assert_eq!((joint.place, joint.proven), (at(0), false));
}

#[test]
fn a_nearly_empty_pane_proves_nothing() {
    // Thousands of lines and a `clear` leave the same.
    let prompt = vec!["root@host:~# ".to_owned()];
    let now = snapshot(vec!["root@host:~#".to_owned()]);
    let joint = join(&prompt, &now);
    assert_eq!((joint.place, joint.proven), (at(1), false));
    assert!(!join(&[], &now).proven);
}

#[test]
fn the_part_that_agrees_has_a_beginning() {
    let joint = join(&lines(100, 120), &snapshot(lines(50, 200)));
    assert_eq!((joint.from, joint.place), (50, at(70)));
    assert!(joint.alone);
}

#[test]
fn a_search_that_would_not_end_is_given_up() {
    let same = "ab".repeat(50);
    let ours = vec![same.clone(); 400];
    let started = std::time::Instant::now();
    let theirs = snapshot(vec![format!("{same}c"); 20_000]);
    assert!(!join(&ours, &theirs).proven);
    assert!(started.elapsed().as_secs() < 20);
}
