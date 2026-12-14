//! U1 (C1.5, plan 3.9 "Save notes"): the jump rows and the notes of a save.
use super::*;

const J: &str = "j@j.home.local";
const K: &str = "k@k.home.local";
const T: &str = "t@t.home.local";
const U: &str = "u@u.home.local";

fn options(jumps: &[&str], alias: Option<&str>) -> SshOptions {
    SshOptions {
        jumps: jumps.iter().map(|jump| (*jump).to_owned()).collect(),
        host_key_alias: alias.and_then(|alias| herdr_ssh::PinName::alias(alias).ok()),
    }
}

fn through(jumps: &[&str]) -> SshOptions {
    options(jumps, None)
}

/// `targets` saved; each `(target, options)` set.
fn saved(targets: &[&str], set: &[(&str, SshOptions)]) -> SavedHosts {
    SavedHosts {
        targets: targets.iter().map(|target| (*target).to_owned()).collect(),
        selected: String::new(),
        names: Default::default(),
        ssh_options: set
            .iter()
            .map(|(target, options)| ((*target).to_owned(), options.clone()))
            .collect(),
    }
}

fn entries(row: &JumpRow) -> Vec<&str> {
    row.set.iter().map(PermitOpen::as_str).collect()
}

#[test]
fn a_new_route_asks_for_the_jumps_new_line() {
    let lines = jump_lines(&saved(&[J, T], &[]), T, &through(&[J]));
    assert_eq!(lines.rows.len(), 1);
    let row = &lines.rows[0];
    assert_eq!(row.jump, J);
    assert_eq!(entries(row), vec!["t.home.local:22"]);
    assert!(row.install);
    assert_eq!(
        row.title(),
        "Line for j@j.home.local — forwards to t.home.local:22"
    );
    assert_eq!(
        row.install_note().as_deref(),
        Some("Install the new line on j@j.home.local")
    );
    assert_eq!(
        row.exec_note(),
        "This line also lets this iPad run commands on j@j.home.local, as the line you installed for Herdr does."
    );
    assert_eq!(
        row.forward_label(),
        "also opens every local port of j@j.home.local"
    );
    assert!(lines.drops.is_empty());
}

#[test]
fn a_saved_route_needs_no_new_line() {
    let set = saved(&[J, T], &[(T, through(&[J]))]);
    let lines = jump_lines(&set, T, &through(&[J]));
    assert_eq!(lines.rows.len(), 1);
    assert!(!lines.rows[0].install);
    assert_eq!(lines.rows[0].install_note(), None);
}

#[test]
fn each_jump_of_the_chain_lists_only_its_next_host_in_route_order() {
    let set = saved(&[J, K, T], &[(K, through(&[J]))]);
    let lines = jump_lines(&set, T, &through(&[K]));
    let jumps: Vec<&str> = lines.rows.iter().map(|row| row.jump.as_str()).collect();
    assert_eq!(jumps, vec![J, K], "first contacted first");
    assert_eq!(entries(&lines.rows[0]), vec!["k.home.local:22"]);
    assert!(!lines.rows[0].install, "J already opens K");
    assert_eq!(entries(&lines.rows[1]), vec!["t.home.local:22"]);
    assert!(lines.rows[1].install);
}

#[test]
fn a_jump_lists_every_route_through_it() {
    let set = saved(&[J, T, U], &[(U, through(&[J]))]);
    let lines = jump_lines(&set, T, &through(&[J]));
    assert_eq!(
        entries(&lines.rows[0]),
        vec!["t.home.local:22", "u.home.local:22"]
    );
    assert_eq!(
        lines.rows[0].title(),
        "Line for j@j.home.local — forwards to t.home.local:22, u.home.local:22"
    );
}

#[test]
fn a_host_that_is_a_jump_shows_its_own_line() {
    let set = saved(&[T, U], &[(U, through(&[T]))]);
    let lines = jump_lines(&set, T, &SshOptions::default());
    assert_eq!(lines.rows.len(), 1);
    assert_eq!(lines.rows[0].jump, T);
    assert_eq!(entries(&lines.rows[0]), vec!["u.home.local:22"]);
    assert!(!lines.rows[0].install);
}

#[test]
fn a_jump_that_only_loses_routes_can_drop_them() {
    let set = saved(&[J, T, U], &[(T, through(&[J])), (U, through(&[J]))]);
    let lines = jump_lines(&set, T, &SshOptions::default());
    assert!(lines.rows.is_empty(), "T is direct now");
    assert_eq!(
        lines.drops,
        vec!["j@j.home.local's line can drop t.home.local:22".to_owned()]
    );
    // T moves behind U, which still goes through J: J only loses T.
    let moved = jump_lines(&set, T, &through(&[U]));
    let jumps: Vec<&str> = moved.rows.iter().map(|row| row.jump.as_str()).collect();
    assert_eq!(jumps, vec![J, U]);
    assert_eq!(
        moved.drops,
        vec!["j@j.home.local's line can drop t.home.local:22".to_owned()]
    );
    // A jump that also gains an entry gets a new line, not a drop note.
    let next = saved(&[J, K, T], &[(T, through(&[J]))]);
    let gained = jump_lines(&next, T, &through(&[J, K]));
    assert!(gained.drops.is_empty(), "{:?}", gained.drops);
    assert_eq!(entries(&gained.rows[0]), vec!["k.home.local:22"]);
    assert!(gained.rows[0].install);
    let last = saved(&[J, T], &[(T, through(&[J]))]);
    assert_eq!(
        jump_lines(&last, T, &SshOptions::default()).drops,
        vec!["j@j.home.local's line can drop t.home.local:22".to_owned()]
    );
}

#[test]
fn an_alias_change_keeps_a_key_another_host_still_uses() {
    let set = saved(&[T, U], &[(U, options(&[], Some("t.home.local")))]);
    assert_eq!(
        pin_note(&set, T, &options(&[], Some("other.home.local"))).as_deref(),
        Some("The old key stays pinned for u@u.home.local")
    );
}

#[test]
fn an_alias_change_removes_a_key_nobody_else_uses() {
    let set = saved(&[T], &[(T, options(&[], Some("work.home.local")))]);
    assert_eq!(
        pin_note(&set, T, &SshOptions::default()).as_deref(),
        Some("The key pinned as work.home.local was removed: no other host uses it.")
    );
}

#[test]
fn no_pin_note_without_a_new_pin_name() {
    let set = saved(&[J, T], &[]);
    assert_eq!(
        pin_note(&set, T, &through(&[J])),
        None,
        "a jump keeps the name"
    );
    assert_eq!(
        pin_note(&set, U, &options(&[], Some("x.home.local"))),
        None,
        "a new host has no old key"
    );
}

#[test]
fn the_also_note_names_every_other_route_that_changes() {
    assert_eq!(also_note(&[]), None);
    assert_eq!(
        also_note(&[J.to_owned(), K.to_owned()]).as_deref(),
        Some("Also changes how j@j.home.local, k@k.home.local are reached")
    );
}
