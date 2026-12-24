//! Compares each fixture's report with the file next to it.

use ledger::{parser::parse_csv, report};

fn check(name: &str, month: &str) {
    let csv = std::fs::read_to_string(format!("tests/fixtures/{name}.csv")).expect("fixture");
    let want = std::fs::read_to_string(format!("tests/fixtures/{name}.golden")).expect("golden");
    let entries = parse_csv(&csv).expect("parse");
    assert_eq!(report::render(&report::month(&entries, month)), want);
}

#[test]
fn first_quarter() {
    check("2026-q1", "2026-02");
}

#[test]
fn quoted_payees() {
    check("quoted", "2026-03");
}
