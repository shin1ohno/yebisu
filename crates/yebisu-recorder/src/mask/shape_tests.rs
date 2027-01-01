//! Random values, and what only looks long.

use super::*;

#[test]
fn a_learned_label_value_is_random() {
    for value in ["q7Zt3Lw9Xk2Vb8Nm", "9f8e7d6c5b4a39281706f5e4"] {
        assert!(is_random(value), "{value}");
    }
    for value in [
        "self.next_token2()",
        "SelfService2Config",
        "crate::secret2::SecretKey",
        "550e8400-e29b-41d4-a716-446655440000",
        "correct horse 1 battery",
        "hunter2",
        "aaaaaaaaaaa1",
        "https://example2.com",
        "日本語のパスワード123",
    ] {
        assert!(!is_random(value), "{value}");
    }
}

#[test]
fn a_lone_value_is_neither_digest_nor_text() {
    assert!(is_lone_secret(
        "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE="
    ));
    for line in [
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
        "sha256-q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE=",
        // "a readable sentence in base64 1" and such
        "YSByZWFkYWJsZSBzZW50ZW5jZSBpbiBiYXNlNjQgMSwgMiwgMw==",
        "NightReplayRecorder2InstallsItself",
        "KEY=q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5",
        "short1Aa",
    ] {
        assert!(!is_lone_secret(line), "{line}");
    }
}

#[test]
fn half_a_token_ends_the_line() {
    assert_eq!(half_token("using ops_eyJzaWdu"), Some(6..18));
    for line in [
        "Compiling",
        "user@host:~/directory$",
        "ends v1.2.3",
        "in the readme.txt",
        "",
    ] {
        assert_eq!(half_token(line), None, "{line}");
    }
}

#[test]
fn the_rest_of_a_token_is_no_word() {
    let text = "<Ab3Cd4Ef5Gx7 next";
    assert_eq!(with_rest(text, &(0..text.len()), 1..9, false), 1..13);
    let text = "folder-Ab3Cd4Ef";
    assert_eq!(with_rest(text, &(0..text.len()), 7..15, false), 7..15);
    // Never past the line.
    let text = "Ab3Cd4EfGh1";
    assert_eq!(with_rest(text, &(0..8), 0..8, false), 0..8);
}

#[test]
fn a_path_is_told_from_base64() {
    let random = "Zq3vK8sWn1TbYx6LrD0mPf5HcJ7uAe2GiO9kQw";
    for (path, parts) in [
        (format!("/srv/mika/work/{random}"), vec![random]),
        (
            format!("/srv/mika/work/{random}/{random}/src"),
            vec![random; 2],
        ),
        (format!("~/x1/build/{random}"), vec![random]),
        (format!("projects/lemon-tree/{random}"), vec![random]),
        ("/srv/mika/work/lemon-tree".to_owned(), vec![]),
    ] {
        assert!(path_parts(&path).is_some(), "{path}");
        assert_eq!(random_parts(&path), parts, "{path}");
    }
    // Made from random bytes, with slashes where they hurt most.
    for value in [
        "/q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE=",
        "q7Zt3Lw9Xk2Vb8Nm/abc/Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE=",
        "/q7Zt3L/w9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgUa+TeQiWoE=",
    ] {
        assert!(path_parts(value).is_none(), "{value}");
        assert_eq!(random_parts(value), [value]);
    }
}
