use super::*;
#[test]
fn english_catalog_preserves_existing_command_labels() {
    assert!(ENGLISH.is_some(), "all P10 Fluent files must parse");
    for info in sheprd_commands::COMMANDS {
        let old = include_str!("commands.ftl")
            .lines()
            .find_map(|line| {
                let (key, value) = line.split_once(" = ")?;
                (key == info.message).then_some(value)
            })
            .unwrap_or(info.name)
            .replace(
                "{ $number }",
                &info.command.number().unwrap_or(0).to_string(),
            );
        assert_eq!(command(info), old, "{}", info.message);
    }
}

/// Integration 2: L2b added `Command::Workspace` to the supported catalog, and
/// its OS menu row and palette row showed the raw name "new_workspace" (Find
/// showed "find" the same way).
/// Every command the app offers has an English label.
#[test]
fn every_supported_command_has_a_label() {
    for info in sheprd_commands::COMMANDS {
        if crate::actions::supported(info.command) {
            assert_ne!(command(info), info.name, "{} has no label", info.message);
        }
    }
    let workspace = sheprd_commands::COMMANDS
        .iter()
        .find(|info| info.command == sheprd_commands::Command::Workspace)
        .unwrap_or_else(|| panic!("Workspace is in the catalog"));
    assert_eq!(command(workspace), "New Space");
}

/// Predicted echo speaks both languages: the same messages with the same
/// values, and nothing invisible around a value in the copied text.
#[test]
fn typing_words_exist_in_english_and_japanese() {
    use sheprd_i18n::{Catalog, Locale};
    let ids = |source: &str| {
        let id = |line: &str| Some(line.split_once(" = ")?.0.to_owned());
        source
            .lines()
            .filter(|line| line.starts_with("typing-"))
            .filter_map(id)
            .collect::<Vec<_>>()
    };
    let english = ids(typing::FILES[0].source);
    assert!(!english.is_empty());
    assert_eq!(english, ids(typing::FILES[1].source));
    let values = [
        ("count", 3.into()),
        ("keys", 3.into()),
        ("minutes", 3.into()),
        ("max", "9 ms".into()),
        ("p50", "1 ms".into()),
        ("p95", "2 ms".into()),
        ("seconds", 4.into()),
    ];
    let tag = |tag: &str| tag.parse::<Locale>().unwrap_or_else(|e| panic!("{e}"));
    for (locale, stall) in [
        (Locale::FALLBACK, "3 keystrokes not confirmed for 4 s"),
        (tag("ja"), "未確定の打鍵 3 回・4 秒前から"),
    ] {
        let catalog = Catalog::new(typing::FILES, locale).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            typing::format(&catalog, "typing-unconfirmed", &values),
            stall
        );
        for id in &english {
            let text = typing::format(&catalog, id, &values);
            let plain = !text.contains(['{', '$', '\u{2068}', '\u{2069}']);
            assert!(plain && text != *id, "{id}: {text}");
        }
    }
    let available = Catalog::available(typing::FILES);
    let ipad = [tag("ja-JP"), tag("en-US")];
    assert_eq!(sheprd_i18n::negotiate(&ipad, &available), tag("ja"));
    assert_eq!(
        sheprd_i18n::negotiate(&[tag("fr-FR")], &available),
        Locale::FALLBACK
    );
}
