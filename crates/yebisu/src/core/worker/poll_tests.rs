//! The bounded wait of each pass goes to every live pane in turn.
use super::waiter;
use crate::core::screen::Screen;

fn screens(ended: &[bool]) -> Vec<Screen> {
    ended
        .iter()
        .map(|&ended| Screen {
            ended,
            ..Screen::default()
        })
        .collect()
}

#[test]
fn one_live_pane_waits_each_pass_in_turn() {
    let all = screens(&[false; 17]);
    let mut pass = 0;
    let turns = (0..34).map(|_| waiter(&all, &mut pass)).collect::<Vec<_>>();
    // Every pane waits once per 17 passes, never two in one pass.
    for index in 0..17 {
        assert_eq!(turns.iter().filter(|t| **t == Some(index)).count(), 2);
    }
    let some_ended = screens(&[true, false, true]);
    let mut pass = 0;
    assert_eq!(waiter(&some_ended, &mut pass), Some(1));
    assert_eq!(waiter(&some_ended, &mut pass), Some(1));
    assert_eq!(waiter(&screens(&[true, true]), &mut pass), None);
    assert_eq!(waiter(&[], &mut pass), None);
}
