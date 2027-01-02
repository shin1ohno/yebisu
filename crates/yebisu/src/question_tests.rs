use super::*;

#[test]
fn nothing_answers_what_could_not_be_read() {
    let start = Instant::now();
    let soon = CALM / 2;
    let mut gate = Gate::default();
    let all = [start, start + CALM, start + CALM * 100];
    gate.down(start);
    gate.up();
    for now in all {
        assert!(!gate.takes_press_at(now), "there is no question");
    }
    assert!(gate.open());
    for now in all {
        // It is open, but no picture has shown it.
        assert!(!gate.is_calm_at(now) && !gate.takes_press_at(now));
    }
    gate.readable = Some(start);
    assert!(gate.down(start + soon), "too early");
    gate.up();
    assert!(
        !gate.takes_press_at(start + CALM * 2),
        "it has to be read anew"
    );
    gate.readable = Some(start + soon);
    assert!(!gate.takes_press_at(start + CALM * 2), "and pressed anew");
    gate.readable = Some(start);
    assert!(!gate.down(start + CALM));
    gate.up();
    assert!(gate.takes_press_at(start + CALM * 2));
    gate.start_over();
    assert!(
        !gate.takes_press_at(start + CALM * 2),
        "something was above it"
    );
    gate.close();
    assert!(!gate.is_open());
}

#[test]
fn no_question_comes_up_under_a_press() {
    let now = Instant::now();
    let mut gate = Gate::default();
    gate.down(now);
    assert!(!gate.open() && !gate.is_open());
    assert!(gate.up());
    assert!(!gate.up(), "it ends once");
    assert!(gate.open());
}
