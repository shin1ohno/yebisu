use super::*;

/// A letter for every way to hide that Unicode has.
#[test]
fn nothing_hides() {
    let shown = |letter: char| marked(&format!("a{letter}b")) != format!("a{letter}b");
    for range in [
        '\u{0}'..='\u{1f}',
        '\u{7f}'..='\u{a0}',
        '\u{2000}'..='\u{200f}',
        '\u{2028}'..='\u{202f}',
        '\u{205f}'..='\u{206f}',
        '\u{fe00}'..='\u{fe0f}',
        '\u{fff0}'..='\u{fffb}',
        '\u{1d173}'..='\u{1d17a}',
        '\u{e0000}'..='\u{e0fff}',
    ] {
        for letter in range {
            assert!(shown(letter), "{:x}", u32::from(letter));
        }
    }
    for letter in "\u{ad}\u{34f}\u{61c}\u{115f}\u{1160}\u{1680}\u{17b4}\u{17b5}\u{180b}\u{180e}\u{2800}\u{3164}\u{feff}\u{ffa0}\u{fffe}\u{1bca0}\u{10ffff}".chars() {
        assert!(shown(letter), "{:x}", u32::from(letter));
    }
    for letter in "é日\u{3000}אع\u{301}\u{e0a0}→".chars() {
        assert!(!shown(letter), "{:x}", u32::from(letter));
    }
}

#[test]
fn a_sign_of_several_stays_whole_and_nothing_passes_for_a_part_of_it() {
    for whole in [
        "👨\u{200d}👩\u{200d}👧",
        "❤\u{fe0f}\u{200d}🔥",
        "☀\u{fe0f}",
        "1\u{fe0f}\u{20e3}",
    ] {
        assert_eq!(marked(whole), whole);
    }
    for (text, seen) in [
        ("pay\u{200d}pal", "pay\u{fffd}pal"),
        ("é\u{200d}x", "é\u{fffd}x"),
        ("👨\u{200d}x", "👨\u{fffd}x"),
        ("👨\u{200d}", "👨\u{fffd}"),
        ("☀\u{fe0f}\u{fe0f}", "☀\u{fe0f}\u{fffd}"),
        ("a\u{fe0f}", "a\u{fffd}"),
    ] {
        assert_eq!(marked(text), seen, "{text:?}");
    }
}

#[test]
fn letters_without_a_width_do_not_pile_up() {
    let few = format!("o{}", "\u{301}".repeat(MOST_PILED));
    assert_eq!(marked(&few), few);
    let many = marked(&format!("א{}", "\u{5b0}".repeat(600)));
    assert_eq!(many.matches(MARK).count(), 100, "{many:?}");
}

/// How a line looks by the rules of Unicode, from left to right.
fn looks(line: &str) -> String {
    let info = unicode_bidi::BidiInfo::new(line, None);
    let whole = info.paragraphs.first();
    let turned = whole.map(|all| info.reorder_line(all, all.range.clone()));
    let turned = turned.unwrap_or_default();
    turned.chars().filter(|c| *c != LEFT_TO_RIGHT).collect()
}

#[test]
fn what_runs_stands_where_it_runs() {
    for line in [
        "א=greeting; rm -rf ~/work; ב=2 # say hello",
        "א; 12; (ب) | sh #א",
        "echo א 1 ב; x",
        "/home/א/12/ב.png.exe",
    ] {
        assert_eq!(looks(&in_order(line)), line);
    }
    assert_ne!(looks("א=1; rm -rf x # 2=ב"), "א=1; rm -rf x # 2=ב");
    // A word, and two of them, are still read from the right.
    assert_eq!(looks(&in_order("echo אבג דהו;")), "echo והד גבא;");
    assert_eq!(in_order("cargo build"), "cargo build");
}
