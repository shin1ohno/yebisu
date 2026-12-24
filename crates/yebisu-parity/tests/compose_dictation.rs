//! Dictation: how the words join, how results add up, and the language.
use yebisu_parity::{
    Error, Result,
    compose::{MAX_TEXT_BYTES, Transcript, choose_locale, joiner},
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
