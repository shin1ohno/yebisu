//! Which printed words are links, and where one ends: words with a slash
//! that name no file, addresses and paths with Chinese or Japanese text
//! right after them, Windows paths, and `file:` addresses that name a server.
use super::{Link, Refusal, Target, at, surface, web, write, write_as};

/// `text` written at column 5 of row 0, read at column `column`.
fn read_at(text: &str, column: u16) -> Option<Link> {
    let mut s = surface();
    s.frame.width = 80;
    s.frame.cells = vec![super::blank(); 80 * usize::from(s.frame.height)];
    s.panes[0].inner_rect.width = 80;
    write(&mut s, 5, 0, text);
    at(&s, column, 0)
}

fn path() -> Option<Target> {
    Some(Target::Refused(Refusal::Path))
}

#[test]
fn issue_1749_a_word_with_a_slash_is_a_path_only_with_a_paths_shape() {
    for text in [
        "/help",
        "and/or",
        "24/7",
        "example.com/docs",
        "TCP/IP",
        "1/2.5",
        "s/old/new/",
        "//",
    ] {
        assert_eq!(read_at(text, 6), None, "{text}");
    }
    for text in [
        "/etc/hosts",
        "~/notes.txt",
        "~/notes",
        "./build/out.log",
        "./build",
        "../up",
        "src/main.rs:12",
        "src/main.rs:12:3",
        "a/src/main.rs",
        "home/.gitignore",
        "/a.txt",
    ] {
        assert_eq!(read_at(text, 6).map(|l| l.target), path(), "{text}");
    }
}

#[test]
fn issue_1480_an_address_ends_where_chinese_or_japanese_text_follows_it() {
    let mut s = surface();
    write(&mut s, 0, 0, "https://example.com/path中文说明");
    let link = at(&s, 3, 0);
    assert_eq!(
        link.as_ref().map(|l| (&l.target, l.columns.clone())),
        Some((&web("https://example.com/path"), 0..24))
    );
    assert_eq!(link.map(|l| l.unproven), Some(false));
    assert_eq!(at(&s, 25, 0), None, "the text after it");
    for (text, column, url) in [
        (
            "詳細はhttps://example.com/aを参照。",
            12,
            "https://example.com/a",
        ),
        ("https://example.comを参照", 6, "https://example.com"),
        ("http://localhost:3000で確認", 6, "http://localhost:3000"),
        ("https://example.com/a）と", 6, "https://example.com/a"),
        (
            "（https://example.com/日本）",
            8,
            "https://example.com/日本",
        ),
        ("(https://example.com/a)を参照", 8, "https://example.com/a"),
        ("https://example.com/、次", 6, "https://example.com/"),
        (
            "https://example.com/日本/xを参照",
            6,
            "https://example.com/日本/x",
        ),
        (
            "https://example.com/a링크입니다",
            6,
            "https://example.com/a",
        ),
        ("https://a.test/xとhttps://b.test/y", 25, "https://b.test/y"),
        ("https://example.com/を参照", 6, "https://example.com/"),
        ("https://a.test/xや/etc/hosts", 6, "https://a.test/x"),
        ("https://a.test/x参照.", 6, "https://a.test/x"),
        ("https://a.test/?id=3を参照", 6, "https://a.test/?id=3"),
        ("https://a.test/?q=Rust를", 6, "https://a.test/?q=Rust"),
        (
            "https://ja.wikipedia.org/wiki/Rust（言語）",
            6,
            "https://ja.wikipedia.org/wiki/Rust",
        ),
        (
            "https://ja.wikipedia.org/wiki/Unixを参照",
            6,
            "https://ja.wikipedia.org/wiki/Unix",
        ),
    ] {
        let link = read_at(text, column);
        assert_eq!(link.map(|l| l.target), Some(web(url)), "{text}");
    }
}

/// The same characters inside an address stay: cut there, another page or
/// another host would open.
#[test]
fn issue_1480_chinese_and_japanese_text_inside_an_address_stays() {
    for url in [
        "https://example.com/日本/x",
        "https://ja.wikipedia.org/wiki/日本語",
        "https://ja.wikipedia.org/wiki/令和6年",
        "https://ja.wikipedia.org/wiki/漢字（中国）",
        "https://example.com/?q=日本&r=東京",
        "https://example.com/a-日本",
        "https://日本語.jp/a",
        "https://example日本.jp/a",
        "https://ja.wikipedia.org/wiki/C言語",
        "https://ja.wikipedia.org/wiki/JR東日本",
        "https://ja.wikipedia.org/wiki/Tシャツ",
        "https://ko.wikipedia.org/wiki/C언어",
        "https://zh.wikipedia.org/zh-cn/C语言",
        "https://a.test/search?q=C言語&l=ja",
        "https://a.test/README.md#API仕様",
        "https://a.test/docs/API仕様書.html",
        "https://a.test/v2資料/a",
    ] {
        assert_eq!(read_at(url, 7).map(|l| l.target), Some(web(url)), "{url}");
    }
}

#[test]
fn issue_1480_a_path_ends_where_japanese_text_follows_it() {
    let link = read_at("src/main.rsを参照", 6);
    assert_eq!(link.map(|l| (l.target, l.columns)), path().zip(Some(5..16)));
    assert_eq!(read_at("src/main.rsを参照", 17), None);
    let link = read_at("詳細は、src/main.rs:12", 14);
    assert_eq!(
        link.map(|l| (l.target, l.columns)),
        path().zip(Some(13..27)),
        "a path after a comma"
    );
    let link = read_at("docs/API仕様書.md", 6);
    assert_eq!(link.map(|l| l.target), path(), "a file name in two scripts");
}

#[test]
fn issue_1319_a_windows_path_is_a_path_from_its_drive_letter() {
    for text in [
        r"E:\proj\README.md",
        r"E:\proj\README.md:5",
        "E:/proj/README.md",
        "C:/Windows/win.ini",
        r"C:\Windows",
        r"\\srv\share\a.txt",
    ] {
        let end = 5 + u16::try_from(text.len()).unwrap_or(0);
        for column in [5, 6, end - 1] {
            assert_eq!(
                read_at(text, column).map(|l| (l.target, l.columns)),
                path().zip(Some(5..end)),
                "{text} at {column}"
            );
        }
    }
    for text in ["a:b", r"\n", r"\\n", "12:30"] {
        assert_eq!(read_at(text, 6), None, "{text}");
    }
    // A one-letter scheme is still a scheme.
    assert_eq!(
        read_at("x://host/a", 6).map(|l| l.target),
        Some(Target::Refused(Refusal::Scheme("x".into())))
    );
    for destination in [r"C:\a.txt", "C:/a.txt"] {
        assert_eq!(hyperlink(destination), path(), "{destination}");
    }
}

/// The target of an OSC 8 hyperlink to `destination`, drawn as text.
fn hyperlink(destination: &str) -> Option<Target> {
    let mut s = surface();
    s.frame.hyperlinks = vec![destination.into()];
    write_as(&mut s, 0, 0, "click here", Some(0), false);
    at(&s, 1, 0).map(|link| link.target)
}

#[test]
fn issue_1245_a_file_link_that_names_a_server_never_opens() {
    for destination in [
        "file://evil.example/share/x",
        "file:////evil/share/x",
        "FILE://evil/share",
        r"\\evil\share\x",
        "//evil/share/x",
    ] {
        assert_eq!(hyperlink(destination), path(), "{destination}");
        assert_eq!(
            read_at(destination, 6).map(|l| l.target),
            path(),
            "{destination} as text"
        );
    }
}
