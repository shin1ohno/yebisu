//! Folders with names like secrets, and base64 with slashes.

use super::*;

const RANDOM: &str = "Zq3vK8sWn1TbYx6LrD0mPf5HcJ7uAe2GiO9kQw";

/// What is covered of `token`, as text.
fn covered(token: &str) -> Vec<&str> {
    let values = lone_secrets(token).into_iter();
    values.map(|at| &token[at]).collect()
}

/// The folders above a name do not decide whether it is a secret.
#[test]
fn a_name_like_a_secret_is_found_in_every_path() {
    let long = "a-folder-with-words/".repeat(8);
    for path in [
        "/home/mika/work/NAME".to_owned(),
        "/home/mika/work/lemon-tree/NAME".to_owned(),
        "/Users/shin/Library/Application/NAME".to_owned(),
        "/Users/shin/Library/Application Support/NAME".to_owned(),
        "/Users/shin/Library/Application Support/NAME/Some Folder 2".to_owned(),
        "/srv/NAME/src/main.rs".to_owned(),
        "/srv/NAME".to_owned(),
        "/tmp/NAME/x".to_owned(),
        "~/NAME".to_owned(),
        "~/x1/build/NAME".to_owned(),
        "./NAME/target/debug".to_owned(),
        "../lemon-tree/NAME".to_owned(),
        "/home/mika/仕事/NAME".to_owned(),
        "/work/v1.2.3/http-v2/project2/NAME/SelfService2Config.swift".to_owned(),
        "projects/lemon-tree/NAME".to_owned(),
        "crates/project2/NAME/src/lib.rs".to_owned(),
        format!("/srv/{long}NAME/{long}"),
    ] {
        for name in [RANDOM, &format!("_cacache-{RANDOM}")] {
            assert_eq!(covered(&path.replace("NAME", name)), [name], "{path}");
        }
        let two = path.replace("NAME", &format!("{RANDOM}/lemon/{RANDOM}"));
        assert_eq!(covered(&two), [RANDOM, RANDOM], "{path}");
        let none = path.replace("NAME", "lemon-tree");
        assert_eq!(covered(&none), <[&str; 0]>::default(), "{path}");
    }
}

#[test]
fn what_looks_random_in_other_paths_stays() {
    for path in [
        "/home/mika/.git/objects/3a/f29c1d7e5b6048a9c2d1e0f3b4a5968778695a4b",
        "/Users/shin/Library/Developer/CoreSimulator/Devices/8A3F0C1D-5B6E-4F70-8192-A3B4C5D6E7F8",
        "/var/lib/docker/overlay2/9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08/merged",
        "/nix/store/3x7q2k9lm4tz8wb1yc6nd5rf0hg-hello-2.12.1/bin/hello",
        "https://example.com/code/session_01Ab2Cd3Ef4Gh5Jk6Mn7Pq8R",
        "/usr/lib/python3.12/site-packages/NightReplayRecorder2InstallsItself",
        "/usr/share/X11/locale/iso8859-9/XLC_LOCALE",
        "share/X11/locale/iso8859-9/XLC_LOCALE",
        "/opt/pw-browsers/ffmpeg-1011/INSTALLATION_COMPLETE",
        "/Applications/Xcode16/Contents/Developer/SDKs/MacOSX15",
        "see home/mika/work/Zq3vK8sWn1TbYx6LrD0mPf5HcJ7uAe2GiO9kQw there",
    ] {
        assert_eq!(covered(path), <[&str; 0]>::default(), "{path}");
    }
}

#[test]
fn a_path_is_told_from_base64() {
    for (path, random) in [
        (format!("/srv/mika/work/{RANDOM}"), vec![RANDOM]),
        (
            format!("/srv/mika/work/{RANDOM}/{RANDOM}/src"),
            vec![RANDOM; 2],
        ),
        (format!("~/x1/build/{RANDOM}"), vec![RANDOM]),
        (format!("projects/lemon-tree/{RANDOM}"), vec![RANDOM]),
        ("/srv/mika/work/lemon-tree".to_owned(), vec![]),
    ] {
        assert!(parts(&path).is_some(), "{path}");
        assert_eq!(random_parts(&path), random, "{path}");
    }
    // Made from random bytes, with slashes where they hurt most.
    for value in [
        "/q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE=",
        "q7Zt3Lw9Xk2Vb8Nm/abc/Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE=",
        "/q7Zt3L/w9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgUa+TeQiWoE=",
        "/HbkQfyy/KV5z8Nm4Rf6Hj1Yc5Pd0Sg3Lw9Xk2Vb",
    ] {
        assert!(parts(value).is_none(), "{value}");
        assert_eq!(random_parts(value), [value]);
        assert_eq!(covered(value), [value]);
    }
}

/// Of a hundred thousand random values none or nearly none is read as a path.
#[test]
fn random_base64_is_hardly_ever_a_path() {
    const SIGNS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut sign = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        char::from(SIGNS[(state >> 32) as usize % SIGNS.len()])
    };
    for length in [24, 40, 86] {
        // Two slashes in all of them: most have fewer.
        let values = (0..100_000).map(|_| {
            let mut value: Vec<char> = (0..length).map(|_| sign()).collect();
            value[length / 4] = '/';
            value[length / 2] = '/';
            value.into_iter().collect::<String>()
        });
        let paths = values.filter(|value| parts(value).is_some()).count();
        assert!(paths <= 40, "{length}: {paths}");
    }
}
