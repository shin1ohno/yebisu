use super::*;

fn span(state: State, from: u64, to: u64) -> Span {
    Span(state, Moment(from), Moment(to))
}

#[test]
fn painting_keeps_the_order_and_leaves_no_hole() {
    let mut spans = Spans::new(Moment(0), Moment(100));
    spans.paint(Moment(20), Moment(60), State::Working);
    spans.paint(Moment(60), Moment(70), State::Waits);
    spans.paint(Moment(40), Moment(65), State::Gap);
    // Nothing outside the night, nothing without length.
    spans.paint(Moment(90), Moment(500), State::Failed);
    spans.paint(Moment(5), Moment(5), State::Failed);
    assert_eq!(
        spans.0,
        [
            span(State::Idle, 0, 20),
            span(State::Working, 20, 40),
            span(State::Gap, 40, 65),
            span(State::Waits, 65, 70),
            span(State::Idle, 70, 90),
            span(State::Failed, 90, 100),
        ]
    );
}

#[test]
fn gaps_cover_whatever_was_there() {
    let covered = |gaps: &[(u64, u64)]| {
        let mut spans = Spans(vec![
            span(State::Idle, 0, 50),
            span(State::Working, 50, 100),
        ]);
        let gaps: Vec<_> = gaps
            .iter()
            .map(|(from, to)| (Moment(*from), Moment(*to)))
            .collect();
        spans.cover(&gaps, State::Gap);
        spans.0
    };
    assert_eq!(
        covered(&[(10, 20), (40, 60), (70, 70), (90, 500)]),
        [
            span(State::Idle, 0, 10),
            span(State::Gap, 10, 20),
            span(State::Idle, 20, 40),
            span(State::Gap, 40, 60),
            span(State::Working, 60, 90),
            span(State::Gap, 90, 100),
        ]
    );
    assert_eq!(covered(&[(0, 100)]), [span(State::Gap, 0, 100)]);
    assert_eq!(covered(&[]).len(), 2);
}

#[test]
fn a_long_night_of_turns_becomes_few_spans() {
    let night: Vec<Span> = (0..10_000_u64)
        .map(|at| {
            span(
                if at % 2 == 0 {
                    State::Working
                } else {
                    State::Idle
                },
                at * 3000,
                (at + 1) * 3000,
            )
        })
        .collect();
    let short = abridged(&night, 48);
    assert!(!short.is_empty() && short.len() <= 48);
    assert_eq!(
        (short[0].1, short[short.len() - 1].2),
        (Moment(0), Moment(30_000_000))
    );
    assert!(short.windows(2).all(|pair| pair[0].2 == pair[1].1));
}

#[test]
fn a_lane_that_is_short_stays_as_it_is() {
    let night = [
        span(State::Working, 0, 1000),
        span(State::Waits, 1000, 5000),
    ];
    assert_eq!(abridged(&night, 48), night);
    assert_eq!(abridged(&[], 48), []);
}
