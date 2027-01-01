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
    // What `openssl rand` and its like printed: some of it looks like words.
    for line in [
        "Y2G20fjom3VFewOIdseztF7kzssSWu/blGrJAfS5",
        "pklvWb2ZjcexWQzKSXxU9PX5tgfgsCFPh1vAlxV2",
        "9vAOtn+Nyrlw34IjRS2GxgQOabimnquknqkd4tun",
        "igaw4UTE0jKjkhNdlbyNlZLWMWoJYKMQSgddnPJ5",
    ] {
        assert!(is_lone_secret(line), "{line}");
    }
    for name in [
        "ModelWithNoPastState2Config",
        "kAudioFilePropertyID3Tag",
        "ReadsAes256KeyFromFileTests",
        "testSH154CoreImageIsDrawn",
        "precomputed_key_export_V1_48",
    ] {
        assert!(!is_lone_secret(name), "{name}");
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

/// One value of 24 letters in sixty has no digit, and is taken for something else.
#[test]
fn hardly_any_random_value_reads_like_words() {
    const SIGNS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut sign = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        char::from(SIGNS[(state >> 32) as usize % SIGNS.len()])
    };
    for (length, most) in [(24, 80), (40, 3), (86, 0)] {
        let values = (0..2_000).map(|_| (0..length).map(|_| sign()).collect::<String>());
        let missed = values.filter(|value| !is_lone_secret(value)).count();
        assert!(missed <= most, "{length}: {missed}");
    }
}
