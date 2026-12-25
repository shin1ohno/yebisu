use super::*;

#[test]
fn a_file_name_from_another_app_is_cleaned() {
    for (name, clean) in [
        ("notes.txt", "notes.txt"),
        ("report 1.pdf", "report 1.pdf"),
        ("請求書.pdf", "請求書.pdf"),
        ("../../.ssh/authorized_keys", "authorized_keys"),
        ("a\\b\\c.txt", "c.txt"),
        ("evil\u{202e}fdp.sh\n", "evilfdp.sh"),
        ("a\u{2028}b\u{61c}.txt", "ab.txt"),
        (".bashrc", ".bashrc"),
        ("..", UNNAMED),
        ("dir/", UNNAMED),
        ("\u{200b}", UNNAMED),
        ("", UNNAMED),
    ] {
        assert_eq!(clean_name(name), clean, "{name:?}");
    }
    let long = clean_name(&format!("{}.pdf", "長".repeat(300)));
    assert!(
        long.len() <= NAME_LIMIT && long.ends_with("長.pdf"),
        "{long}"
    );
    let odd = clean_name(&format!("a.{}", "x".repeat(300)));
    assert_eq!(odd.len(), NAME_LIMIT);
}

#[test]
fn a_file_is_told_from_a_link_by_its_types_alone() {
    let item = |types: &[&str]| types.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
    let kind = |types: &[&str]| {
        let found = file_types(&[item(types)])?;
        assert_eq!(found[0].0, 0);
        Some(found[0].1.clone())
    };
    assert_eq!(
        kind(&["com.adobe.pdf", FILE_URL]).as_deref(),
        Some("com.adobe.pdf")
    );
    assert_eq!(
        kind(&[FILE_URL, "com.apple.x", "public.plain-text"]).as_deref(),
        Some("public.plain-text")
    );
    assert_eq!(kind(&["public.url", "public.url-name"]), None);
    assert_eq!(kind(&["com.apple.uikit.color", "dyn.ah62d4"]), None);
    assert_eq!(file_types(&[]), None);
    // Several files keep their places and their order.
    let several = [
        item(&["com.adobe.pdf"]),
        item(&["public.url"]),
        item(&["public.zip-archive"]),
    ];
    let found = [
        (0, "com.adobe.pdf".to_owned()),
        (2, "public.zip-archive".to_owned()),
    ];
    assert_eq!(file_types(&several).as_deref(), Some(&found[..]));
    // Text and pictures are pasted as before.
    assert_eq!(
        kind(&["com.apple.flat-rtfd", "public.utf8-plain-text"]),
        None
    );
    assert_eq!(kind(&["com.example.canvas", "public.png"]), None);
}

#[test]
fn the_name_comes_from_the_address_or_the_type() {
    let name = |url: &str| url_name(url);
    assert_eq!(
        name("file:///private/var/a/report%201.pdf").as_deref(),
        Some("report 1.pdf")
    );
    assert_eq!(name("file:///a/%E8%AB%8B.pdf").as_deref(), Some("請.pdf"));
    // Decoded after the split, so an escaped slash is cleaned later.
    assert_eq!(
        name("file:///a/..%2Fb").map(|n| clean_name(&n)).as_deref(),
        Some("b")
    );
    for bad in [
        "https://x/a.pdf",
        "file:///a/%",
        "file:///a/%zz",
        "file:///a/%ff",
        "file:///",
    ] {
        assert_eq!(name(bad), None, "{bad}");
    }
    assert_eq!(unnamed("com.adobe.pdf"), "pasted-file.pdf");
    assert_eq!(unnamed("public.plain-text"), "pasted-file.txt");
    assert_eq!(unnamed("public.heic"), "pasted-file.heic");
    assert_eq!(
        unnamed("org.openxmlformats.spreadsheetml.sheet"),
        "pasted-file.sheet"
    );
    assert_eq!(unnamed("com.example.something"), "pasted-file");
}
