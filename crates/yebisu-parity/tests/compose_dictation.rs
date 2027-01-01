//! Dictation: how the words join, how results add up, and the language.
use yebisu_parity::{
    Error, Result,
    compose::{Languages, MAX_TEXT_BYTES, Spoken, Transcript, choose_locale, joiner},
};

#[test]
fn a_space_goes_between_latin_words_and_never_beside_japanese() {
    for (before, after, join) in [
        (Some('x'), Some('t'), " "),
        (Some('.'), Some('T'), " "),
        (Some('3'), Some('f'), " "),
        (Some('다'), Some('나'), " "),
        (Some('😀'), Some('o'), " "),
        (Some('ם'), Some('ש'), " "),
        (Some('は'), Some('天'), ""),
        (Some('x'), Some('日'), ""),
        (Some('。'), Some('A'), ""),
        (Some('ｶ'), Some('a'), ""),
        (Some('ก'), Some('ข'), ""),
        (Some('x'), Some('.'), ""),
        (Some('x'), Some('?'), ""),
        (Some('ا'), Some('؟'), ""),
        (Some('/'), Some('r'), ""),
        (Some('@'), Some('s'), ""),
        (Some('('), Some('a'), ""),
        (Some(' '), Some('a'), ""),
        (Some('\n'), Some('a'), ""),
        (Some('a'), Some(' '), ""),
        (None, Some('a'), ""),
        (Some('a'), None, ""),
    ] {
        assert_eq!(joiner(before, after), join, "{before:?} {after:?}");
    }
}

#[test]
fn earlier_segments_stay_when_the_recognizer_starts_again() -> Result<()> {
    let mut words = Transcript::default();
    words.partial("fix the", false)?;
    words.partial("fix this bug", false)?;
    assert_eq!(words.text(), "fix this bug");
    words.partial("Fix this bug.", true)?;
    words.partial("then", false)?;
    words.partial("Then run tests", false)?;
    assert_eq!(words.text(), "Fix this bug. Then run tests");
    let mut words = Transcript::default();
    words.partial("今日は", true)?;
    words.partial(" 晴れです ", false)?;
    assert_eq!(words.text(), "今日は晴れです");
    Ok(())
}

#[test]
fn a_transcript_is_clean_and_bounded() -> Result<()> {
    let mut words = Transcript::default();
    words.partial("a\u{1b}[201~b", true)?;
    assert_eq!(words.text(), "a[201~b");
    assert_eq!(
        words.partial(&"x".repeat(MAX_TEXT_BYTES), false),
        Err(Error::TooLarge {
            what: "the text",
            limit: MAX_TEXT_BYTES
        })
    );
    assert_eq!(words.text(), "a[201~b");
    Ok(())
}

fn tags(list: &[&str]) -> Vec<String> {
    list.iter().map(|&tag| tag.to_owned()).collect()
}

#[test]
fn the_language_follows_the_last_choice_then_the_ipads_order() {
    let supported = tags(&[
        "en-AU", "zh-TW", "ja-JP", "en-US", "pt-PT", "pt-BR", "zh-CN", "zh-HK", "sv-SE", "en-GB",
    ]);
    for (preferred, last, chosen) in [
        (&["ja-JP", "en-JP"][..], None, Some("ja-JP")),
        (&["ja-JP"], Some("en-GB"), Some("en-GB")),
        (&["ja-JP"], Some("en_gb"), Some("en-GB")),
        (&["ja-JP"], Some("xx-YY"), Some("ja-JP")),
        (&["ja_US"], None, Some("ja-JP")),
        (&["en-JP"], None, Some("en-US")),
        (&["en-GB", "ja-JP"], None, Some("en-GB")),
        (&["zh-Hant-HK"], None, Some("zh-HK")),
        (&["zh-Hant"], None, Some("zh-TW")),
        (&["zh-Hans-JP"], None, Some("zh-CN")),
        (&["pt"], None, Some("pt-BR")),
        (&["sv"], None, Some("sv-SE")),
        (&["tlh", "", "-", "ja"], None, Some("ja-JP")),
        (&["tlh"], None, None),
        (&[], None, None),
    ] {
        assert_eq!(
            choose_locale(&tags(preferred), &supported, last).as_deref(),
            chosen,
            "{preferred:?} {last:?}"
        );
    }
    assert_eq!(choose_locale(&tags(&["ja"]), &[], Some("ja-JP")), None);
    // The recognizer gives its list in any order; the answer is the same.
    for list in [["en-NZ", "en-AU"], ["en-AU", "en-NZ"]] {
        assert_eq!(
            choose_locale(&tags(&["en-JP"]), &tags(&list), None).as_deref(),
            Some("en-AU")
        );
    }
}

#[test]
fn an_empty_end_of_a_segment_keeps_its_words() -> Result<()> {
    let mut words = Transcript::default();
    words.partial("fix this bug", false)?;
    words.partial(" ", true)?;
    assert_eq!(words.text(), "fix this bug");
    words.partial("now", false)?;
    assert_eq!(words.text(), "fix this bug now");
    // The recognizer can still take back words before their segment ends.
    words.partial("", false)?;
    assert_eq!(words.text(), "fix this bug");
    Ok(())
}

#[test]
fn a_language_without_a_region_is_a_choice_too() {
    let supported = tags(&["de", "en", "zh-Hans", "zh-Hant"]);
    for (preferred, last, chosen) in [
        (&["de"][..], Some("en"), "en"),
        (&["zh-Hant", "de"], None, "zh-Hant"),
        (&["en-GB"], None, "en"),
    ] {
        assert_eq!(
            choose_locale(&tags(preferred), &supported, last).as_deref(),
            Some(chosen)
        );
    }
}

#[test]
fn the_end_adds_only_words_that_are_new() -> Result<()> {
    let mut words = Transcript::default();
    words.partial("直して", true)?;
    words.partial("", true)?;
    words.finish("直して。")?;
    assert_eq!(words.text(), "直して。");
    // The person said the same word twice, and the recognizer heard both.
    let mut words = Transcript::default();
    words.partial("yes", true)?;
    words.partial("ye", false)?;
    words.finish("Yes")?;
    assert_eq!(words.text(), "yes Yes");
    // An empty end keeps everything.
    let mut words = Transcript::default();
    words.partial("！", true)?;
    words.finish("")?;
    assert_eq!(words.text(), "！");
    words.partial("live", false)?;
    words.finish("\u{7}")?;
    assert_eq!(words.text(), "！live");
    Ok(())
}

#[test]
fn all_segments_share_one_limit() -> Result<()> {
    let part = "x".repeat(MAX_TEXT_BYTES / 3);
    let mut words = Transcript::default();
    words.partial(&part, true)?;
    words.partial(&part, true)?;
    let before = words.clone();
    for end in [false, true] {
        assert!(matches!(
            words.partial(&format!("{part}xx"), end),
            Err(Error::TooLarge { .. })
        ));
    }
    assert!(words.finish(&format!("y{part}xx")).is_err());
    assert_eq!(words, before);
    Ok(())
}

/// English first on the iPad, and a Japanese keyboard: it hears Japanese.
#[test]
fn dictation_hears_the_language_of_the_keyboard_in_use() {
    let supported = tags(&["en-US", "fr-FR", "ja-JP"]);
    let preferred = tags(&["en-JP", "ja-JP"]);
    for (chosen, keyboard, now, next) in [
        (None, Some("ja-JP"), "ja-JP", "en-US"),
        (None, Some("en-US"), "en-US", "ja-JP"),
        // What a tap chose is before the keyboard.
        (Some("en-US"), Some("ja-JP"), "en-US", "ja-JP"),
        (Some("tlh"), Some("ja-JP"), "ja-JP", "en-US"),
        // These keyboards have no language, and here is none at all.
        (None, Some("emoji"), "en-US", "ja-JP"),
        (None, Some("dictation"), "en-US", "ja-JP"),
        (None, None, "en-US", "ja-JP"),
        // One that is in no list can still be left.
        (None, Some("fr-FR"), "fr-FR", "ja-JP"),
    ] {
        let spoken = Spoken {
            chosen: chosen.map(Into::into),
            keyboard: keyboard.map(Into::into),
            keyboards: tags(&["ja-JP", "emoji", "en-US"]),
        };
        let languages = Languages::choose(&spoken, &preferred, &supported);
        let languages = languages.unwrap_or_else(|| panic!("{spoken:?}"));
        assert_eq!(
            (languages.now(), languages.next()),
            (now, Some(next)),
            "{spoken:?}"
        );
    }
}

#[test]
fn one_language_has_no_other_to_change_to() {
    let spoken = Spoken {
        keyboard: Some("ja-JP".into()),
        ..Default::default()
    };
    let languages = Languages::choose(&spoken, &tags(&["ja"]), &tags(&["en-US", "ja-JP"]));
    assert_eq!(languages.as_ref().map(Languages::now), Some("ja-JP"));
    assert_eq!(languages.as_ref().and_then(Languages::next), None);
    assert_eq!(Languages::choose(&spoken, &[], &tags(&["en-US"])), None);
}
