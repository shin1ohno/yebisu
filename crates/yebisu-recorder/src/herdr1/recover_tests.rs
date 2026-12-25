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
    let joint = join(&lines(0, 100), &snapshot(lines(50, 200)), false);
    assert_eq!(
        joint,
        Joint {
            place: at(50),
            proven: true
        }
    );
    // Rows wrapped otherwise and blanks lost are the same text.
    let mut rows = lines(0, 100);
    let last = rows.pop().unwrap_or_default();
    let (a, b) = last.split_at(9);
    rows.extend([a.to_owned(), b.to_owned(), String::new()]);
    let joint = join(&rows, &snapshot(lines(50, 200)), false);
    assert_eq!(
        joint,
        Joint {
            place: at(50),
            proven: true
        }
    );
}

#[test]
fn a_masked_character_agrees_but_proves_nothing() {
    let mut rows = lines(0, 100);
    rows[98] = "test result **: ok in 686ms".to_owned();
    assert!(join(&rows, &snapshot(lines(50, 200)), false).proven);
    let stars = vec!["*".repeat(80); 20];
    assert!(!join(&stars, &snapshot(lines(50, 200)), false).proven);
}

#[test]
fn a_redrawn_prompt_is_found_but_not_proven() {
    let mut rows = lines(0, 100);
    rows.push("> what next?".to_owned());
    let mut now = lines(50, 100);
    now.push("> and another question".to_owned());
    let joint = join(&rows, &snapshot(now), false);
    assert_eq!(
        joint,
        Joint {
            place: at(50),
            proven: false
        }
    );
}

#[test]
fn what_occurs_twice_keeps_the_first() {
    let mut now = lines(0, 20);
    now.extend(lines(0, 20));
    now.extend(lines(500, 510));
    let joint = join(&lines(10, 20), &snapshot(now), false);
    assert_eq!(
        joint,
        Joint {
            place: at(20),
            proven: false
        }
    );
}

#[test]
fn nothing_in_common_is_nothing_known() {
    let joint = join(&lines(0, 100), &snapshot(lines(300, 400)), true);
    assert_eq!(
        joint,
        Joint {
            place: at(0),
            proven: false
        }
    );
}

#[test]
fn a_nearly_empty_pane_is_the_same_only_after_a_moment() {
    let prompt = vec!["root@host:~# ".to_owned()];
    let now = snapshot(vec!["root@host:~#".to_owned()]);
    assert_eq!(
        join(&prompt, &now, true),
        Joint {
            place: at(1),
            proven: true
        }
    );
    assert!(!join(&prompt, &now, false).proven);
    assert!(!join(&[], &now, true).proven);
}

#[test]
fn a_search_that_would_not_end_is_given_up() {
    let same = "ab".repeat(50);
    let ours = vec![same.clone(); 400];
    let started = std::time::Instant::now();
    let theirs = snapshot(vec![format!("{same}c"); 20_000]);
    assert!(!join(&ours, &theirs, false).proven);
    assert!(started.elapsed().as_secs() < 20);
}
