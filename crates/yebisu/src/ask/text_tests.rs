//! Hidden, reordering and look-alike characters are written out.
use super::*;

fn code(text: &str) -> Clean {
    clean(text, Kind::Code)
}

fn prose(text: &str) -> Clean {
    clean(text, Kind::Prose)
}

#[test]
fn ordinary_text_is_unchanged() {
    for text in [
        "日本語のコミット　メッセージ 🦀",
        "👨‍👩‍👧 family, ❤️ and 1️⃣",
        "if (a) {\n        return b;\n}",
        "Ελληνικά, Русский and naïve café",
    ] {
        assert_eq!(prose(text).text, text);
        assert_eq!(prose(text).marks, 0, "{text}");
    }
    assert_eq!(prose("a\tb\r\nc").text, "a⇥   b\nc");
    for text in [
        "npm run test -- --watch 2>&1 | tee 'out file'",
        "git commit -m '修正：ログ「出力」を直す・ＡＢＣ ｱｲｳ 々'",
        "cat <<EOF\n    indented\nEOF",
        "rm -- /w/資料/第１章.txt",
    ] {
        assert_eq!(code(text).text, text);
        assert_eq!(code(text).marks, 0, "{text}");
    }
}

#[test]
fn control_characters_are_written_out() {
    let clean = code("ls\u{1b}[2K\rrm -rf ~\u{7}\u{7f}");
    assert_eq!(clean.text, "ls<U+001B>[2K<U+000D>rm -rf ~<U+0007><U+007F>");
    assert_eq!(clean.marks, 4);
    assert_eq!(prose("a\u{1b}[2Jb\rc").text, "a<U+001B>[2Jb<U+000D>c");
}

#[test]
fn bidirectional_and_zero_width_characters_are_written_out() {
    let hostile = "echo \u{202e}fr- mr\u{2066} a\u{200b}b\u{feff}\u{e0041}";
    let want = "echo <U+202E>fr- mr<U+2066> a<U+200B>b<U+FEFF><U+E0041>";
    assert_eq!(
        (code(hostile).text.as_str(), code(hostile).marks),
        (want, 5)
    );
    assert_eq!(
        (prose(hostile).text.as_str(), prose(hostile).marks),
        (want, 5)
    );
    // Not a joiner inside an emoji, nor an emoji's style.
    assert_eq!(prose("a\u{200d}b\u{fe0f}").marks, 2);
    // The half-width filler draws nothing, unlike its neighbours.
    assert_eq!(code("a\u{ffa0}b").marks, 1);
}

#[test]
fn a_command_shows_only_what_looks_like_what_it_is() {
    // A Cyrillic letter, a no-break space, a full-width slash that is
    // allowed, an ideographic space, an emoji and an accent.
    let clean = code("b\u{430}sh a\u{a0}b ／ c\u{3000}d 🦀 é");
    assert_eq!(
        clean.text,
        "b<U+0430>sh a<U+00A0>b ／ c<U+3000>d <U+1F980> <U+00E9>"
    );
    assert_eq!(clean.marks, 5);
    assert_eq!(code("a\tb").text, "a<U+0009>b");
}

#[test]
fn a_long_run_of_spaces_is_written_as_its_length() {
    let gap = |count: usize| " ".repeat(count);
    let clean = code(&format!("ls{}; rm -rf ~", gap(400)));
    assert_eq!(clean.text, "ls <400 spaces> ; rm -rf ~");
    assert_eq!(clean.marks, 1);
    assert_eq!(code(&format!("a{}b", gap(8))).marks, 0);
    assert_eq!(code(&format!("a{}b", gap(9))).marks, 1);
    assert_eq!(code(&format!("a\n{}b", gap(64))).marks, 0);
    assert_eq!(code(&format!("a\n{}b", gap(65))).marks, 1);
    // A diff keeps its indentation.
    let line = format!("{}x", gap(120));
    assert_eq!(prose(&line).text, line);
}

#[test]
fn a_header_line_is_one_short_line() {
    assert_eq!(line(" a\nb ", 10).text, "a b");
    assert_eq!(line("abcdef", 4).text, "abc…");
    assert_eq!(line("a\u{202e}b", 40).text, "a<U+202E>b");
}

/// A backslash before a space ends the command, and before a line break it
/// does not: the two must not look the same.
#[test]
fn a_space_after_a_backslash_is_written_out() {
    let code = |text: &str| clean(text, Kind::Code);
    let ends = code("echo cleaning \\ \nrm -rf out");
    assert_eq!(ends.text, "echo cleaning \\<U+0020>\nrm -rf out");
    assert_eq!(ends.marks, 1);
    assert_eq!(code("a \\\n  b").marks, 0);
    assert_eq!(code("a\\ b").marks, 0);
}

/// Text that draws nothing is written out: format signs of a shorthand, and
/// more variation selectors than a sign has styles.
#[test]
fn text_that_draws_nothing_is_written_out() {
    let prose = |text: &str| clean(text, Kind::Prose);
    for hidden in [
        '\u{1bca0}',
        '\u{1bca1}',
        '\u{1bca3}',
        '\u{e0041}',
        '\u{2061}',
    ] {
        let clean = prose(&format!("Run it.{hidden}"));
        assert_eq!(clean.marks, 1, "{:x}", u32::from(hidden));
        assert_eq!(clean.text, format!("Run it.<U+{:04X}>", u32::from(hidden)));
    }
    assert_eq!(prose("step 1\u{fe0f}\u{fe0f}\u{fe0f} 2").marks, 3);
    assert_eq!(prose("\u{2764}\u{fe0f}\u{fe0f}").marks, 1);
    for seen in [
        "\u{2764}\u{fe0f}",
        "1\u{fe0f}\u{20e3}",
        "\u{2764}\u{fe0f}\u{200d}\u{1f525}",
    ] {
        assert_eq!(prose(seen).marks, 0, "{seen}");
    }
}
