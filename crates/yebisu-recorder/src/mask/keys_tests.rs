//! Private keys on pages that show only parts of them.

use super::*;
use crate::mask::{boxes, scenarios::PEM};

fn lines(rows: &[&str], on_a_page: bool, known: &[&str]) -> (Vec<String>, Option<bool>) {
    let before = Before {
        on_a_page,
        lead: None,
    };
    let (lines, keys) = found(rows, &before, known);
    (lines, keys.open)
}

fn found(rows: &[&str], before: &Before, known: &[&str]) -> (Vec<String>, Keys) {
    let (mut page, mut pieces) = (Page::default(), Vec::new());
    for (at, row) in rows.iter().enumerate() {
        page.push_text(row, at as u64 * 1_000);
        boxes::pieces(&page, at, &mut pieces);
    }
    let known: Vec<_> = known
        .iter()
        .filter_map(|text| page.text.find(text).map(|at| at..at + text.len()))
        .collect();
    let keys = find(&page, &pieces, before, &known);
    let mut lines: Vec<_> = keys
        .lines
        .iter()
        .map(|(range, _)| page.text[range.clone()].to_owned())
        .collect();
    lines.sort();
    (lines, keys)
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
    let around = [
        ("  12 ", ""),
        ("+", ""),
        ("> ", ""),
        ("12: ", ""),
        ("keys/id.pem:3:", ""),
        ("keys/id.pem-3-", ""),
        ("│ 7 │ ", ""),
        ("# ", ""),
        ("// ", ""),
        (" * ", ""),
        ("2026-12-25T01:02:03Z ", ""),
        ("web-1  | ", ""),
        ("[12:03:04 INFO] ", ""),
        ("  \"", "\\n\" +"),
        ("  '", "',"),
        ("", "$"),
        ("", " \\"),
        ("", ">"),
    ];
    for (before, after) in around {
        // A short last line has less to show for itself.
        let rows: Vec<String> = [BEGIN, "", PEM[1], PEM[2], &PEM[3][..12], END]
            .iter()
            .map(|line| format!("{before}{line}{after}"))
            .collect();
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        let found = lines(&rows, false, &[]).0;
        for line in [PEM[1], PEM[2], &PEM[3][..12]] {
            assert!(
                found.iter().any(|found| found.contains(line)),
                "{before:?} {after:?}: {found:?}"
            );
        }
        assert_eq!(found.len(), 3, "{before:?} {after:?}");
    }
}

#[test]
fn a_block_goes_on_on_the_next_page_until_something_else_comes() {
    let (_, keys) = found(
        &["# -----BEGIN PGP PRIVATE KEY BLOCK-----", "# "],
        &Before::default(),
        &[],
    );
    assert_eq!(keys.lead.as_deref(), Some("# "));
    let before = Before {
        on_a_page: false,
        lead: keys.lead,
    };
    let row = format!("# {}", PEM[2]);
    let (lines, keys) = found(&["a clock 12:03", &row], &before, &[]);
    assert_eq!(lines, [PEM[2]]);
    assert_eq!(keys.lead.as_deref(), Some("# "));
    let (lines, keys) = found(&[&row, "$ ls", "README"], &before, &[]);
    assert_eq!((lines, keys.lead), (sorted(&[PEM[2]]), None));
    let (lines, _) = found(
        &["$ ls", "README", "Compiling yebisu-recorder"],
        &before,
        &[],
    );
    assert_eq!(lines, Vec::<String>::new());
}

#[test]
fn a_key_can_begin_and_end_inside_its_rows() {
    // A box broke one long string.
    let one = format!("{BEGIN}\\n{}\\n{}\\n{END}\\n", PEM[1], PEM[2]);
    let rows: Vec<String> = one
        .as_bytes()
        .chunks(48)
        .map(|part| format!("│ {:<48} │", String::from_utf8_lossy(part)))
        .collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let left = lines(&rows, false, &[]).0.concat();
    let all: usize = left.chars().filter(char::is_ascii_alphanumeric).count();
    assert!(all >= PEM[1].len() + PEM[2].len(), "{left}");
}

#[test]
fn a_key_in_base64_again_is_a_key() {
    let text = format!("{BEGIN}\n{}\n{}\n{END}\n", PEM[1], PEM[2]);
    let encoded = crate::mask::scenarios::base64(text.as_bytes());
    let rows: Vec<String> = encoded
        .as_bytes()
        .chunks(76)
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect();
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    assert_eq!(lines(&rows, false, &[]).0, sorted(&rows));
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
