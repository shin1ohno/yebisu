//! Which rows name the values of other rows.

use super::*;

fn values(rows: &[&str]) -> Vec<String> {
    let mut page = Page::default();
    for (at, row) in rows.iter().enumerate() {
        page.push_text(row, at as u64 * 1_000);
    }
    let named: Vec<usize> = (0..rows.len())
        .filter(|row| {
            let text = rows[*row].to_ascii_lowercase();
            ANCHORS.iter().any(|anchor| text.contains(anchor))
        })
        .collect();
    let mut found = Vec::new();
    find(&page, &named, &mut Clean::default(), &mut found);
    found
        .into_iter()
        .map(|range| page.text[range].to_owned())
        .collect()
}

const NONE: [&str; 0] = [];

#[test]
fn a_label_names_the_row_below() {
    assert_eq!(
        values(&["password:", "  hunter2hunter2", "$"]),
        ["hunter2hunter2"]
    );
    assert_eq!(
        values(&["password: |", "  hunter2hunter2"]),
        ["hunter2hunter2"]
    );
    assert_eq!(
        values(&["Your new password is:", "", "  Tr0ub4dor&3xyz"]),
        ["Tr0ub4dor&3xyz"]
    );
    assert_eq!(
        values(&["新しいパスワードは次の通りです：", "`hunter2X9`"]),
        ["hunter2X9"]
    );
    for rows in [
        ["password:", "  type: string"],
        ["Password:", "Username:"],
        ["token:", "  required"],
        ["the password:", "is at /etc/x1"],
        ["secret:", "  v1.20.3"],
        ["tokens:", "  hunter2X9"],
    ] {
        assert_eq!(values(&rows), NONE, "{rows:?}");
    }
}

#[test]
fn a_head_names_its_column() {
    assert_eq!(
        values(&[
            " name | password",
            "------+----------------",
            " bob  | hunter2hunter2",
            " eve  | Tr0ub4dor&3",
            "(2 rows)",
        ]),
        ["hunter2hunter2", "Tr0ub4dor&3"]
    );
    assert_eq!(
        values(&["│ API key            │", "│ 9sKd8Jf7Hg6Lq5Wz4X │"]),
        ["9sKd8Jf7Hg6Lq5Wz4X"]
    );
    assert_eq!(
        values(&[
            "ID   TOKEN       AGE",
            "1    a1b2c3d4e5  3d",
            "2    -           4h"
        ]),
        ["a1b2c3d4e5"]
    );
    assert_eq!(values(&["token", "file1.txt"]), NONE);
    assert_eq!(values(&["| tokens |", "| a1b2c3d |"]), NONE);
}

#[test]
fn what_a_maker_of_secrets_prints_is_one() {
    let hex = "9f8e7d6c5b4a39281706f5e4d3c2b1a0";
    assert_eq!(values(&["$ openssl rand -hex 16", hex, "$ ls"]), [hex]);
    assert_eq!(
        values(&[
            "$ pwgen 12 4",
            "aiW5ohcaesha Ohj4Aegah7oo",
            "uuJ1moochae9",
            ""
        ]),
        ["aiW5ohcaesha Ohj4Aegah7oo", "uuJ1moochae9"]
    );
    assert_eq!(values(&["$ openssl rand -hex 16 > key", hex]), NONE);
    assert_eq!(values(&["use openssl rand here", "and then go on"]), NONE);
}

#[test]
fn the_other_half_of_a_pair_is_found() {
    let id = ["AKIA", "Q3EGZ7XW2M5N8KTP"].concat();
    let key = ["q7Zt3Lw9Xk2Vb8Nm", "4Rf6Hj1Yc5Pd0SgUaTeQiWoE"].concat();
    assert_eq!(values(&[&id, &key]), [key.as_str()]);
    assert_eq!(values(&["x", &key]), NONE);
}

#[test]
fn a_secret_of_kubernetes_is_read() {
    assert_eq!(
        values(&[
            "apiVersion: v1",
            "data:",
            "  db: aHVudGVyMmh1bnRlcjJ4eXo=",
            "  mode: fast",
            "  key: q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg=",
            "kind: Secret",
            "  other: aHVudGVyMmh1bnRlcjJ4eXo=",
        ]),
        [
            "aHVudGVyMmh1bnRlcjJ4eXo=",
            "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg="
        ]
    );
    assert_eq!(
        values(&["stringData:", "  user: bobby", "type: Opaque"]),
        ["bobby"]
    );
}
