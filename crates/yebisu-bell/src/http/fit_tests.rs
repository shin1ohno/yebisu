#![allow(clippy::unwrap_used)]

use super::*;

fn words(count: usize, length: usize) -> Vec<String> {
    vec!["x".repeat(length); count]
}

fn counts(lists: Vec<Vec<String>>, mut room: usize) -> Vec<usize> {
    let whole = room;
    let kept = share(lists, &mut room).unwrap();
    let used: usize = kept.iter().flatten().map(|item| item.len() + 3).sum();
    assert_eq!(whole - room, used);
    kept.iter().map(Vec::len).collect()
}

/// Each word takes its length, two quotes and a comma.
#[test]
fn every_host_gets_as_much_room_as_the_others() {
    let (small, large) = (words(100, 7), words(100, 97));
    assert_eq!(counts(vec![small.clone(); 2], 200), [10, 10]);
    // By size and not by number.
    assert_eq!(counts(vec![large.clone(), small.clone()], 2_000), [10, 100]);
    // What one does not need is for the others.
    assert_eq!(counts(vec![large.clone(), words(3, 7)], 2_000), [19, 3]);
    assert_eq!(
        counts(vec![words(0, 0), small, words(1, 7)], 100),
        [0, 9, 1]
    );
    assert_eq!(counts(vec![large], 99), [0]);
    assert_eq!(counts(Vec::new(), 99), [0; 0]);
}

#[test]
fn the_first_of_a_list_are_kept_in_order() {
    let list: Vec<u32> = (10..99).collect();
    let mut room = 30;
    let kept = share(vec![list.clone(), list], &mut room).unwrap();
    assert_eq!(kept, [[10, 11, 12, 13, 14], [10, 11, 12, 13, 14]]);
}
