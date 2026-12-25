//! What the two sets of rules find in one line, and what they leave.

use super::*;
use crate::mask::tests::rules;

fn values(rules: &Rules, line: &str) -> Vec<String> {
    let spans = rules.spans_of(line);
    spans
        .into_iter()
        .map(|span| line[span.range].to_owned())
        .collect()
}

#[test]
fn a_missing_key_refuses() {
    assert!(matches!(Rules::load(b" \n"), Err(Error::KeyMissing)));
    assert!(matches!(Rules::load(b""), Err(Error::KeyMissing)));
}

#[test]
fn anchors_never_hide_a_match() {
    // Every rule of t1 is asked for by an anchor in whatever it matches.
    let rules = rules();
    // Made up, and in two parts: a scanner for lost secrets reads this file too.
    let samples = [
        ("npm_", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5"),
        (
            "pypi-",
            "AgEIcHlwaS5vcmcCJDU3ZTk4YjM0LTRkYTUtNGQ3Yy1hNzY4LWQ4ZTY",
        ),
        ("hf_", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3z"),
        ("sk_live_", "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Y"),
        ("whsec_", "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgU"),
        (
            "SG.",
            "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj.TwL2iGABf9DHoTf09kqeF8tAmbihYzrnopKcq7Zt3Lw",
        ),
        ("ya29.", "a0AfH6SMBx7Zt3Lw9Xk2Vb8Nm4Rf6"),
        ("GOCSPX-", "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Y"),
        ("dckr_pat_", "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Y"),
        ("shpat_", "0123456789abcdef0123456789abcdef"),
        ("hvs.", "CAESIq7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Y"),
        (
            "AGE-SECRET-KEY-1",
            "QQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQQPQ",
        ),
        ("xoxe.xoxp-1-", "Mi0yLTk3MjA5MjQ0MTQ1"),
        ("glrt-", "q7Zt3Lw9Xk2Vb8Nm4Rf6"),
        ("figd_", "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg"),
        ("re_123456Ab_", "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj"),
        ("dp.pt.", "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgUaTeQiWoEaa"),
    ];
    for (kind, value) in samples {
        let sample = [kind, value].concat();
        assert_eq!(values(&rules, &format!("a {sample} b")), [sample.as_str()]);
        assert_eq!(
            values(&rules, &format!("鍵は{sample}です")),
            [sample],
            "after Japanese"
        );
    }
}

#[test]
fn cut_tokens_are_found_and_words_are_not() {
    let rules = rules();
    assert_eq!(
        values(&rules, "ghp_a1B2c3… sk-proj-Zx8Q"),
        ["ghp_a1B2c3", "sk-proj-Zx8Q"]
    );
    let token = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOi";
    assert_eq!(values(&rules, token), [token]);
    for line in [
        "npm_config_registry npm_lifecycle_event",
        "highs_total laughs_per_day",
        "pip install sk-learn",
        "region ASIAPACIFIC and AKIAEXAMPLE",
        "gh[pousr]_[A-Za-z0-9]{36,}",
        "hf_hub_download(repo)",
        "http://localhost:4873/@types/node",
        "https://github.com/user/repo/pull/12",
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
        "550e8400-e29b-41d4-a716-446655440000",
        "パスワード: 未設定",
        "パスワードは8文字以上にしてください",
        "トークン: 12,345",
        "Password: none",
        "tokens: 12.5k",
        "exit code: 101",
        "error code: 1234567",
    ] {
        assert_eq!(values(&rules, line), Vec::<String>::new(), "{line}");
    }
}

#[test]
fn the_end_of_a_line_can_be_a_beginning() {
    let rules = rules();
    let open = |line: &str, typed| {
        rules
            .unfinished(line, typed)
            .map(|(range, sure)| (line[range].to_owned(), sure))
    };
    assert_eq!(open("key ghp_a1", false), Some(("a1".to_owned(), true)));
    assert_eq!(open("password: hun", true), Some(("hun".to_owned(), true)));
    assert_eq!(
        open("postgres://app:s3c", false),
        Some(("s3c".to_owned(), false))
    );
    assert_eq!(
        open("postgres://app:s3c@", true),
        Some(("s3c@".to_owned(), true))
    );
    for (line, typed) in [
        ("password: hun", false),
        ("tokens: 12.5k", true),
        ("on http://localhost:3000", true),
        ("on http://localhost:3000/path", true),
        ("install sk-learn", true),
        ("ghp_", true),
        ("$ ls", true),
    ] {
        assert_eq!(open(line, typed), None, "{line}");
    }
}

#[test]
fn findings_that_overlap_are_one() {
    let span = |range, kind, shape| Span { range, kind, shape };
    let found = vec![
        span(5..9, "b", Shape::Known),
        span(0..6, "a", Shape::Labelled),
        span(9..12, "c", Shape::Labelled),
    ];
    let expected = [
        span(0..9, "b", Shape::Known),
        span(9..12, "c", Shape::Labelled),
    ];
    assert_eq!(merged(found), expected);
}
