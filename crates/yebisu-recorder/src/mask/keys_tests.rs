//! Private keys on pages that show only parts of them.

use super::*;
use crate::mask::{boxes, scenarios::PEM};

fn lines(rows: &[&str], continues: bool, known: &[&str]) -> (Vec<String>, Option<bool>) {
    let (mut page, mut pieces) = (Page::default(), Vec::new());
    for (at, row) in rows.iter().enumerate() {
        page.push_text(row, at as u64 * 1_000);
        boxes::pieces(&page, at, &mut pieces);
    }
    let known: Vec<_> = known
        .iter()
        .filter_map(|text| page.text.find(text).map(|at| at..at + text.len()))
        .collect();
    let keys = find(&page, &pieces, continues, &known);
    let mut lines: Vec<_> = keys
        .lines
        .into_iter()
        .map(|(range, _)| page.text[range].to_owned())
        .collect();
    lines.sort();
    (lines, keys.open)
}

fn sorted(lines: &[&str]) -> Vec<String> {
    let mut lines: Vec<_> = lines.iter().map(|line| (*line).to_owned()).collect();
    lines.sort();
    lines
}

const BEGIN: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
const END: &str = "-----END OPENSSH PRIVATE KEY-----";

#[test]
fn a_block_is_hidden_from_begin_to_end() {
    let rows = [
        "$ cat id", BEGIN, PEM[0], PEM[1], PEM[3], END, "$ ls", "README",
    ];
    assert_eq!(
        lines(&rows, false, &[]),
        (sorted(&[PEM[0], PEM[1], PEM[3]]), Some(false))
    );
}

#[test]
fn half_a_block_is_enough() {
    assert_eq!(
        lines(&[BEGIN, PEM[1], PEM[2], "$ next -v"], false, &[]),
        (sorted(&[PEM[1], PEM[2]]), Some(true))
    );
    assert_eq!(
        lines(&["$ tail -3 id", PEM[2], PEM[3], END], false, &[]),
        (sorted(&[PEM[2], PEM[3]]), Some(false))
    );
    // The first line of a key is like no other.
    assert_eq!(
        lines(&["$ sed 1d id", PEM[0], PEM[1]], false, &[]).0,
        sorted(&[PEM[0], PEM[1]])
    );
}

#[test]
fn a_block_goes_on_after_a_page_or_next_to_a_known_line() {
    let middle = ["status", PEM[1], PEM[2], "~"];
    assert_eq!(lines(&middle, false, &[]).0, Vec::<String>::new());
    assert_eq!(lines(&middle, true, &[]).0, sorted(&[PEM[1], PEM[2]]));
    // The known line itself is covered already.
    assert_eq!(lines(&middle, false, &[PEM[2]]).0, sorted(&[PEM[1]]));
}

#[test]
fn gutters_and_boxes_are_no_part_of_a_line() {
    for before in ["  12 ", "+", "> ", "12: ", "keys/id.pem:3:", "│ 7 │ "] {
        let rows: Vec<String> = [BEGIN, PEM[1], END]
            .iter()
            .map(|line| format!("{before}{line}"))
            .collect();
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        let found = lines(&rows, false, &[]).0;
        assert!(
            found.len() == 1 && found[0].ends_with(PEM[1]),
            "{before:?}: {found:?}"
        );
    }
}

#[test]
fn certificates_and_public_keys_stay() {
    let rows = [
        "-----BEGIN CERTIFICATE-----",
        "MIIDdzCCAl+gAwIBAgIEAgAAuTANBgkqhkiG9w0BAQUFADBaMQswCQYDVQQGEwJJ",
        PEM[1],
        "-----END CERTIFICATE-----",
    ];
    assert_eq!(lines(&rows, false, &[]), (Vec::new(), None));
    let rows = [
        "-----BEGIN PUBLIC KEY-----",
        "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAu1SU1LfVLPHCozMxH2Mo",
        "-----END PUBLIC KEY-----",
    ];
    assert_eq!(lines(&rows, false, &[]), (Vec::new(), None));
}
