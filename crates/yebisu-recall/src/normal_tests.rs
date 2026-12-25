use super::{composes_as_second, extends, fold, normalize, plain, signs_agree};
use icu_normalizer::{
    ComposingNormalizerBorrowed,
    properties::{CanonicalCombiningClassMapBorrowed, CanonicalDecompositionBorrowed, Decomposed},
};

fn folded(text: &str) -> String {
    normalize(text).text
}

/// A small deterministic generator: tests need no crate for it.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides
    }
}

#[test]
fn spelling_width_and_case_do_not_matter() {
    assert_eq!(folded("Ｃａｒｇｏ　ＴＥＳＴ"), "cargotest");
    assert_eq!(folded("ﾊﾞｸﾞ修正 ｶﾞﾝﾊﾞﾙ"), "バグ修正ガンバル");
    assert_eq!(folded("ハ\u{3099}ク\u{309b}"), "バグ");
    assert_eq!(folded("㍿ ① ㌔"), "株式会社1キロ");
    assert_eq!(folded("STRASSE"), folded("straße"));
    assert_eq!(folded("ΟΔΟΣ"), folded("οδος"));
    assert_eq!(folded("e\u{301}"), folded("É"));
    assert_eq!(folded("한국어 ㅋㅋㅠㅠ"), "한국어ㅋㅋㅠㅠ");
}

#[test]
fn frames_gutters_and_spinners_do_not_matter() {
    assert_eq!(
        folded("│ この文は箱の右端で折り │\n│ 返されています。       │"),
        "この文は箱の右端で折り返されています。"
    );
    assert_eq!(folded("> quoted text\n> goes on"), "quotedtextgoeson");
    assert_eq!(folded("| ascii box |\n| too       |"), "asciiboxtoo");
    assert_eq!(folded("❯ git status"), "gitstatus");
    assert_eq!(folded("⠋ Building"), folded("⠙ Building"));
    assert_eq!(folded("✻ Thinking…"), folded("✽ Thinking…"));
    assert_eq!(folded("[=====>   ] 5/9 ████▌"), "[=====]5/9");
}

#[test]
fn a_command_is_found_wherever_a_program_wrapped_it() {
    for (rows, typed) in [
        (
            "cat a.txt | grep -v tests |\nwc -l",
            "grep -v tests | wc -l",
        ),
        (
            "cat a.txt | grep -v tests\n| wc -l",
            "grep -v tests | wc -l",
        ),
        ("writes its text to the\n> /tmp/out", "to the > /tmp/out"),
        ("cargo test 2>\n&1 | tee log", "test 2>&1 | tee"),
        ("does not exist ||\ntrue", "exist || true"),
        ("│ jobs ＞\n│ out.txt ｜ x", "jobs > out.txt | x"),
    ] {
        assert!(folded(rows).contains(&folded(typed)), "{typed:?}");
        assert!(signs_agree(rows, typed), "{typed:?}");
    }
}

#[test]
fn signs_tell_hits_apart() {
    assert_eq!(folded("a | b"), folded("a b"));
    assert!(signs_agree("ls -l a|b", "A | B"));
    assert!(!signs_agree("ls -l a b", "a | b"));
    assert!(signs_agree("ls -l a|b", "a b"));
    assert!(!signs_agree("x < y", "x > y"));
}

#[test]
fn emoji_meet_whatever_joins_them() {
    assert_eq!(folded("👨\u{200d}👩\u{200d}👧 ok"), folded("👨👩👧 ok"));
    assert_eq!(folded("❤\u{fe0f}"), folded("❤"));
}

#[test]
fn a_match_leads_back_to_the_original() {
    let original = "  │ ＡＢ ﾊﾞｸﾞ がある │";
    let normal = normalize(original);
    assert_eq!(normal.text, "abバグがある");
    let at = normal.text.find("bバグが").unwrap_or(usize::MAX);
    let source = normal
        .source(at..at + "bバグが".len())
        .unwrap_or_else(|| panic!("no way back"));
    assert_eq!(&original[source], "Ｂ ﾊﾞｸﾞ が");
    assert_eq!(normal.back.len(), normal.text.len());
    assert_eq!(normal.source(3..3), None);
    assert_eq!(normal.source(0..normal.text.len() + 1), None);
}

#[test]
fn folding_twice_changes_no_character() {
    // The planes behind the third hold ideographs and nothing that folds.
    for c in ('\0'..='\u{2ffff}').chain('\u{e0000}'..='\u{e0fff}') {
        // Most of the first and second are ideographs and syllables too.
        if matches!(c, '\u{4f00}'..='\u{9f00}' | '\u{ac80}'..='\u{d700}' | '\u{20000}'..='\u{2f000}')
        {
            continue;
        }
        for text in [c.to_string(), format!("a{c}"), format!("か{c}\u{3099}x")] {
            let once = folded(&text);
            assert_eq!(folded(&once), once, "U+{:04X}", u32::from(c));
        }
    }
}

/// Characters that are likely to misbehave next to each other.
const TRICKY: &[char] = &[
    'a', 'B', 'ß', ' ', ' ', '\n', '>', '|', '＞', '│', '●', 'か', 'ｶ', '\u{ff9e}', '\u{ff9f}',
    '\u{3099}', '\u{309b}', '\u{309a}', '\u{301}', '\u{327}', '\u{345}', '\u{344}', 'α', 'ς', 'Å',
    '\u{212b}', 'ㄱ', 'ᄀ', 'ᅡ', 'ᆨ', '가', '￡', '㌔', 'ﷺ', '́', '´', '¨', '\u{200d}', '\u{fe0f}',
    '👩', 'ो', 'ে', 'া', '𝅗', '𝅥', '漢', '㍿', '≯', '\u{338}', 'ŉ', 'İ', 'ǆ', '\u{9be}', '\u{9c7}',
    '\t', '\u{3000}',
];

fn tricky(dice: &mut Dice) -> String {
    let len = 1 + dice.roll(12);
    (0..len).map(|_| TRICKY[dice.roll(TRICKY.len())]).collect()
}

#[test]
fn folding_twice_changes_no_text() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    for _ in 0..20_000 {
        let text = tricky(&mut dice);
        let once = folded(&text);
        assert_eq!(folded(&once), once, "{text:?}");
    }
}

#[test]
fn lines_fold_one_by_one_and_both_ways_agree() {
    let mut dice = Dice(0x1234_5678_9abc_def1);
    for _ in 0..10_000 {
        let (a, b) = (tricky(&mut dice), tricky(&mut dice));
        let whole = format!("{a}\n{b}");
        let mut parts = String::new();
        fold(&a, &mut parts);
        fold(&b, &mut parts);
        assert_eq!(parts, folded(&whole), "{whole:?}");
        let normal = normalize(&whole);
        assert_eq!(normal.back.len(), normal.text.len());
        for (from, to) in normal.back {
            assert!(
                from < to
                    && whole.is_char_boundary(from as usize)
                    && whole.is_char_boundary(to as usize)
            );
        }
    }
}

#[test]
fn a_piece_folds_to_a_piece() {
    let mut dice = Dice(0x0bad_cafe_dead_beef);
    for _ in 0..10_000 {
        let line: String = tricky(&mut dice).replace('\n', "x");
        let chars: Vec<char> = line.chars().collect();
        let from = dice.roll(chars.len());
        let to = from + dice.roll(chars.len() - from + 1);
        // A cut in front of a mark takes it from its letter.
        if chars.get(from).is_some_and(|c| extends(*c))
            || chars.get(to).is_some_and(|c| extends(*c))
        {
            continue;
        }
        let piece: String = chars[from..to].iter().collect();
        assert!(
            folded(&line).contains(&folded(&piece)),
            "{line:?} {piece:?}"
        );
    }
}

#[test]
fn the_table_of_second_halves_is_complete() {
    let classes = CanonicalCombiningClassMapBorrowed::new();
    let parts = CanonicalDecompositionBorrowed::new();
    let nfc = ComposingNormalizerBorrowed::new_nfc();
    for c in '\0'..=char::MAX {
        if let Decomposed::Expansion(a, b) = parts.decompose(c)
            && nfc.normalize_iter([a, b].into_iter()).eq([c])
        {
            assert!(
                classes.get_u8(b) != 0 || composes_as_second(b),
                "U+{:04X}",
                u32::from(b)
            );
            assert!(extends(b), "U+{:04X}", u32::from(b));
        }
        if classes.get_u8(c) != 0 {
            assert!(extends(c), "U+{:04X}", u32::from(c));
        }
        assert_eq!(plain(plain(c)), plain(c));
    }
}

#[test]
fn stacked_marks_stay_bounded() {
    let hostile = format!("a{}", "\u{301}".repeat(1 << 20));
    let once = folded(&hostile);
    assert!(once.len() < 256, "{}", once.len());
    assert_eq!(folded(&once), once);
}
