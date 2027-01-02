use super::*;

#[test]
fn nothing_hides_in_a_name() {
    for (name, seen) in [
        ("notes.txt", "notes.txt"),
        ("日本語　資料.pdf", "日本語　資料.pdf"),
        ("☀️.png", "☀️.png"),
        ("gpj.\u{202e}exe", "gpj.\u{fffd}exe"),
        ("a\u{200b}b", "a\u{fffd}b"),
        ("a\u{fe0f}.txt", "a\u{fffd}.txt"),
        ("line\nbreak\t", "line\u{fffd}break\u{fffd}"),
        ("end ", "end\u{fffd}"),
        ("\u{3164}", "\u{fffd}"),
        ("a\u{a0}b", "a\u{fffd}b"),
    ] {
        assert_eq!(shown(name), seen, "{name:?}");
    }
}

#[test]
fn a_proposed_name_is_one_name() {
    assert_eq!(as_name("../../.ssh/authorized_keys"), "authorized_keys");
    assert_eq!(as_name("a\u{202e}b\n.txt"), "ab.txt");
    assert_eq!(as_name("folder/"), "");
    assert_eq!(as_name(&"x".repeat(900)).len(), 240);
    let long = as_name(&format!("{}.json", "日".repeat(300)));
    assert!(long.len() <= 240 && long.ends_with("日….json"), "{long}");
}

/// Other apps go by the ending, so a copy has the one that the person saw.
#[test]
fn a_copy_has_the_name_that_was_shown() {
    for path in [
        "/home/holiday.mobile\u{200b}config",
        "/home/notes.html\u{3164}",
        "/home/report.pdf\u{fe0f}",
        "/home/x\u{34f}y.png ",
        "/home/plain.txt",
    ] {
        assert_eq!(file_name(path), shown(last(path)), "{path:?}");
    }
    // The cut is behind what looks like an ending.
    for ending in [
        ".mobileconfig-notes for reading",
        ".html-notes.and more of them",
    ] {
        let (ends, _) = ending.split_once('-').unwrap_or_default();
        let start = "a".repeat(237 - ends.len());
        let name = file_name(&format!("/home/{start}{ending}"));
        assert!(name.len() <= 240, "{name}");
        assert!(name.contains(ends) && !name.ends_with(ends), "{name}");
    }
}

/// The system would take its direction from the first letter.
#[test]
fn a_name_is_read_to_its_ending() {
    assert_eq!(read("a.png"), "a.png");
    assert_eq!(read("שלום.gpj.exe"), "\u{200e}שלום\u{200e}.gpj.exe");
    assert!(short_path("/home/שלום.exe").ends_with("\u{200e}.exe"));
}

#[test]
fn a_long_path_shows_its_end() {
    assert_eq!(short_path("/home/a"), "/home/a");
    let long = format!("/{}/the-end", "a".repeat(200));
    let short = short_path(&long);
    assert_eq!(short.chars().count(), MAX_LINE);
    assert!(
        short.starts_with('…') && short.ends_with("/the-end"),
        "{short}"
    );
}

#[test]
fn sizes_are_short() {
    for (bytes, words) in [
        (0, "0 bytes"),
        (999, "999 bytes"),
        (1_000, "1.0 KB"),
        (12_345, "12 KB"),
        (999_499, "999 KB"),
        (999_500, "1.0 MB"),
        (3_200_000_000, "3.2 GB"),
        (u64::MAX, "18446744 TB"),
    ] {
        assert_eq!(size(bytes), words);
    }
    assert_eq!((last("/a/b/"), last("/"), last("/a")), ("b", "", "a"));
}

#[test]
fn a_place_of_the_host_becomes_a_folder_or_a_copy() {
    for (path, reveal, folder, marked) in [
        ("/home/a/", false, "/home/a", None),
        ("/", false, "/", None),
        ("/home/a", true, "/home", Some("a")),
        ("/home/a/", true, "/home", Some("a")),
        ("/a", true, "/", Some("a")),
        ("/", true, "/", None),
    ] {
        let wanted = (folder.to_owned(), marked.map(str::to_owned));
        assert_eq!(folder_of(path, reveal), wanted, "{path} {reveal}");
    }
    assert_eq!(file_name("/a/b.pdf"), "b.pdf");
    assert_eq!(file_name("/a/.."), "file");
}
