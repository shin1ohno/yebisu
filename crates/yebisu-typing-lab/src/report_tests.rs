use super::*;

#[test]
fn totals_add_up() {
    let judged = KeyScore {
        input: true,
        judged: true,
        visible: true,
        first: Some(8_000),
        ..KeyScore::default()
    };
    let wrong = KeyScore {
        input: true,
        wrong: 3,
        wrong_caret: true,
        reason: Reason::Drawn,
        ..KeyScore::default()
    };
    let late = KeyScore {
        visible: false,
        first: Some(100_000),
        ..judged
    };
    let mut one = Totals::default();
    one.key(&judged, false);
    one.key(&wrong, false);
    let mut two = Totals::default();
    two.key(&late, false);
    two.key(&KeyScore::default(), true);
    one.add(&two);
    assert_eq!((one.keys, one.input, one.grouped, one.judged), (4, 3, 1, 2));
    assert_eq!((one.wrong, one.wrong_cells, one.wrong_caret), (1, 3, 0));
    assert_eq!((one.secret, one.drawn), (1, 1));
    assert!((one.visible_share() - 50.0).abs() < 1e-9);
    assert!((one.per_thousand(one.wrong) - 1000.0 / 3.0).abs() < 1e-9);
    assert!((one.first_at(0.5) - 8.0).abs() < 1e-9);
    assert!((one.first_at(0.95) - 100.0).abs() < 1e-9);
}
