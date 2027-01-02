//! The search that reaches every terminal.
use yebisu_parity::jump::{Entry, LIMIT, Matched, fold, search};
use yebisu_parity::map::Mark;

fn entry(key: u64, name: &str) -> Entry {
    Entry {
        key,
        name: name.to_owned(),
        mark: Mark::NoStatus,
        ..Entry::default()
    }
}

fn keys(entries: &[Entry], query: &str) -> Vec<u64> {
    search(entries, query, LIMIT)
        .into_iter()
        .map(|hit| hit.key)
        .collect()
}

#[test]
fn every_word_must_match_somewhere() {
    let mut build = entry(1, "build");
    build.space = "yebisu".into();
    build.host = "mac-mini".into();
    let mut shell = entry(2, "zsh");
    shell.space = "yebisu".into();
    shell.folder = "/Users/me/src/herdr".into();
    let all = [build, shell];
    assert_eq!(keys(&all, "yebisu"), [1, 2]);
    assert_eq!(keys(&all, "mini yebisu build"), [1]);
    assert_eq!(keys(&all, "yebisu herdr"), [2]);
    assert!(keys(&all, "yebisu nothing").is_empty());
}

#[test]
fn a_prefix_beats_a_word_start_beats_a_match_inside() {
    let all = [
        entry(1, "rebuild"),
        entry(2, "ios build"),
        entry(3, "Build tools"),
    ];
    let hits = search(&all, "build", LIMIT);
    let ranked: Vec<_> = hits.iter().map(|hit| (hit.key, hit.matched)).collect();
    assert_eq!(
        ranked,
        [
            (3, Matched::Prefix),
            (2, Matched::WordStart),
            (1, Matched::Contains)
        ]
    );
    // The best field counts for a word.
    let mut both = entry(4, "rebuild");
    both.title = "ios build".into();
    assert_eq!(
        search(&[both], "build", LIMIT)[0].matched,
        Matched::WordStart
    );
    // The weakest word decides.
    assert_eq!(
        search(&all, "build ios", LIMIT)[0].matched,
        Matched::WordStart
    );
    assert_eq!(search(&all, "io uild", LIMIT)[0].matched, Matched::Contains);
    assert_eq!(search(&all, "uild io", LIMIT)[0].matched, Matched::Contains);
    assert_eq!(search(&all, "build t", LIMIT)[0].matched, Matched::Prefix);
}

#[test]
fn where_a_terminal_is_ranks_below_what_it_is() {
    let mut here = entry(1, "zsh");
    here.host = "claude-box".into();
    here.mark = Mark::NeedsYou;
    let mut agent = entry(2, "");
    agent.title = "\u{2733} Claude Code".into();
    let hits = search(&[here, agent], "claude", LIMIT);
    let ranked: Vec<_> = hits.iter().map(|hit| (hit.key, hit.matched)).collect();
    assert_eq!(ranked, [(2, Matched::Prefix), (1, Matched::WordStart)]);
}

#[test]
fn among_equal_matches_needs_you_comes_first_then_the_last_used() {
    let mut all = [
        entry(1, "api"),
        entry(2, "api"),
        entry(3, "api"),
        entry(4, "api"),
        entry(5, "api"),
    ];
    all[1].last_used_ms = 900;
    all[2].last_used_ms = 500;
    all[2].mark = Mark::NeedsYou;
    // An old error does not push away the terminal used a moment ago.
    all[3].mark = Mark::Error;
    all[4].last_used_ms = 100;
    assert_eq!(keys(&all, "api"), [3, 2, 5, 1, 4]);
}

#[test]
fn an_empty_query_lists_needs_you_then_the_recent_terminals() {
    let mut all = [entry(1, "a"), entry(2, "b"), entry(3, "c"), entry(4, "d")];
    all[1].last_used_ms = 10;
    all[2].last_used_ms = 20;
    all[3].mark = Mark::NeedsYou;
    for query in ["", "   ", "\u{3000}", "\u{200b}\n"] {
        assert_eq!(keys(&all, query), [4, 3, 2, 1], "{query:?}");
    }
    assert_eq!(search(&all, "", LIMIT)[0].matched, Matched::Listed);
}

#[test]
fn full_width_letters_and_spaces_match_half_width_ones() {
    let mut all = [entry(1, "Claude build"), entry(2, "ＡＰＩ－１")];
    all[0].space = "yebisu".into();
    assert_eq!(keys(&all, "ｃｌａｕｄｅ"), [1]);
    assert_eq!(keys(&all, "ｂｕｉｌｄ　ｙｅｂｉｓｕ"), [1]);
    assert_eq!(keys(&all, "api-1"), [2]);
}

#[test]
fn hiragana_katakana_and_half_width_katakana_match_each_other() {
    let all = [
        entry(1, "検索サーバー"),
        entry(2, "ばっち"),
        entry(3, "ｶﾞﾗｽ"),
        // A folder name from macOS holds the voiced mark on its own.
        entry(4, "か\u{3099}そ\u{3099}う"),
    ];
    assert_eq!(keys(&all, "さーば"), [1]);
    assert_eq!(keys(&all, "ｻｰﾊﾞｰ"), [1]);
    assert_eq!(keys(&all, "バッチ"), [2]);
    assert_eq!(keys(&all, "ガラス"), [3]);
    assert_eq!(keys(&all, "がぞう"), [4]);
    // は and ば are different letters.
    assert!(keys(&all, "はっち").is_empty());
    // A change of script starts a word: there are no spaces to do it.
    assert_eq!(
        search(&all, "サーバー", LIMIT)[0].matched,
        Matched::WordStart
    );
    assert_eq!(search(&all, "索", LIMIT)[0].matched, Matched::Contains);
    // A sign does not start a word, and 々 belongs to the kanji before it.
    let all = [entry(1, "サーバー+a"), entry(2, "佐々木")];
    assert_eq!(search(&all, "+a", LIMIT)[0].matched, Matched::Contains);
    assert_eq!(search(&all, "々木", LIMIT)[0].matched, Matched::Contains);
}

#[test]
fn folding_gives_one_form_for_every_width_and_kana() {
    assert_eq!(fold("ＡＢＣ　ｘｙｚ！", 100), "abc xyz!");
    assert_eq!(fold("ﾊﾟﾋﾞﾌﾟ ｳﾞ ヴ ヾ", 100), "ぱびぷ ゔ ゔ ゞ");
    assert_eq!(fold("ワ゛ｱﾞ", 100), "わあ");
    assert_eq!(fold("  a\t\n b\u{0007}c  ", 100), "a b c");
    assert_eq!(fold("\u{202e}abc\u{2066}d\u{feff}", 100), "abcd");
    assert_eq!(fold("STRASSE ΣΑΣ", 100), "strasse σασ");
    assert_eq!(fold("a\u{2212}b\u{2010}c", 100), "a-b-c");
    assert_eq!(fold("ﾞﾟ", 100), "");
    assert_eq!(fold("日本語テキスト", 3), "日本語");
    assert_eq!(
        fold("ÀÁÂÃÄÅ ÈÉÊË ÌÍÎÏ ÒÓÔÕÖ ÙÚÛÜ Ýÿ", 100),
        "aaaaaa eeee iiii ooooo uuuu yy"
    );
    assert_eq!(fold("çñ ğış řšťž łøæß", 100), "cn gıs rstz łøæß");
}

#[test]
fn folding_twice_changes_nothing_for_any_character() {
    assert_eq!(fold("İstanbul cafe\u{301}", 100), "istanbul cafe");
    for c in (0..=0x10_ffff).filter_map(char::from_u32) {
        let once = fold(&format!("は{c}"), 100);
        assert_eq!(fold(&once, 100), once, "{c:?} {}", u32::from(c));
    }
}

#[test]
fn at_most_two_hundred_hits_come_back() {
    let all: Vec<Entry> = (0..5_000)
        .map(|n| Entry {
            last_used_ms: n,
            ..entry(n, "shell")
        })
        .collect();
    let hits = search(&all, "she", usize::MAX);
    assert_eq!((LIMIT, hits.len()), (200, 200));
    assert_eq!(hits[0].key, 4_999);
    assert_eq!(search(&all, "", usize::MAX).len(), 200);
    assert_eq!(search(&all, "she", 3).len(), 3);
    assert!(search(&all, "she", 0).is_empty());
}

#[test]
fn a_helper_says_how_deep_it_is_and_a_cycle_ends() {
    let mut all = [
        entry(1, "lead"),
        entry(2, "lead helper"),
        entry(3, "lead leaf"),
        entry(4, "loop"),
        entry(5, "loop"),
        entry(6, "orphan"),
    ];
    all[1].parent = Some(1);
    all[2].parent = Some(2);
    all[3].parent = Some(5);
    all[4].parent = Some(4);
    all[5].parent = Some(77);
    let depth = |query: &str| -> Vec<(u64, usize)> {
        search(&all, query, LIMIT)
            .iter()
            .map(|hit| (hit.key, hit.depth))
            .collect()
    };
    assert_eq!(depth("lead"), [(1, 0), (2, 1), (3, 2)]);
    assert_eq!(depth("loop"), [(4, 1), (5, 1)]);
    assert_eq!(depth("orphan"), [(6, 0)]);
    let chain: Vec<Entry> = (0..100)
        .map(|n| Entry {
            parent: (n > 0).then(|| n - 1),
            ..entry(n, "chain")
        })
        .collect();
    let hits = search(&chain, "", LIMIT);
    assert_eq!(
        (hits[32].depth, hits[33].depth, hits[99].depth),
        (32, 32, 32)
    );
}

#[test]
fn one_key_gives_one_hit() {
    let all = [entry(1, "api"), entry(1, "api"), entry(2, "api")];
    assert_eq!(keys(&all, "api"), [1, 2]);
}

#[test]
fn right_to_left_emoji_and_symbols_are_searched_as_they_are() {
    let all = [
        entry(1, "שרת בנייה"),
        entry(2, "خادم"),
        entry(3, "🚀 deploy"),
        entry(4, "c++"),
    ];
    assert_eq!(keys(&all, "בנייה"), [1]);
    assert_eq!(keys(&all, "خادم"), [2]);
    assert_eq!(keys(&all, "🚀"), [3]);
    assert_eq!(search(&all, "deploy", LIMIT)[0].matched, Matched::Prefix);
    assert_eq!(keys(&all, "++"), [4]);
}

#[test]
fn very_long_text_and_queries_are_cut_not_scanned_for_ever() {
    let mut long = entry(1, &"a".repeat(1_000_000));
    long.title = format!("{}needle", "b".repeat(100_000));
    let all = [long, entry(2, "short")];
    assert!(keys(&all, "needle").is_empty());
    assert_eq!(keys(&all, "aaa"), [1]);
    assert!(keys(&all, &"short ".repeat(100_000)).contains(&2));
    assert!(keys(&all, &"x".repeat(1_000_000)).is_empty());
}

#[test]
fn an_accent_matches_however_it_was_typed_or_saved() {
    // An iPad types one letter; a folder name from a Mac holds two characters.
    let all = [
        entry(1, "caf\u{e9}"),
        entry(2, "cafe\u{301}"),
        entry(3, "cafe"),
        entry(4, "T\u{14d}ky\u{14d}"),
    ];
    for query in ["caf\u{e9}", "cafe\u{301}", "cafe", "CAF\u{c9}"] {
        assert_eq!(keys(&all, query), [1, 2, 3], "{query:?}");
    }
    assert_eq!(keys(&all, "tokyo"), [4]);
}

#[test]
fn what_an_ipad_keyboard_makes_of_a_tilde_or_a_quote_still_matches() {
    let mut all = [entry(1, "zsh"), entry(2, "rock'n \"roll\"")];
    all[0].folder = "~/src".into();
    // U+301C is the Japanese keyboard's `~`, the others are smart quotes.
    assert_eq!(keys(&all, "\u{301c}/src"), [1]);
    assert_eq!(keys(&all, "rock\u{2019}n \u{201c}roll\u{201d}"), [2]);
}

#[test]
fn the_last_folder_of_a_very_long_path_is_found() {
    let mut deep = entry(1, "zsh");
    deep.folder = format!("/{}/yebisu", "\u{65e5}/".repeat(400));
    assert_eq!(keys(&[deep], "yebisu"), [1]);
}

#[test]
fn a_long_text_pasted_as_the_query_finds_its_terminal() {
    // Both are cut at 256 characters, so the ends do not matter.
    let name = "a".repeat(255);
    let all = [entry(1, &format!("{name}bcd"))];
    assert_eq!(keys(&all, &format!("{name}bxx")), [1]);
    assert!(keys(&all, &format!("{name}c")).is_empty());
    assert!(keys(&all, "bc").is_empty());
}

#[test]
fn sixteen_different_words_count_and_the_rest_do_not() {
    let words: Vec<String> = (10..26).map(|n| format!("w{n}")).collect();
    let all = [entry(1, &words.join(" "))];
    let backwards: Vec<&str> = words.iter().rev().map(String::as_str).collect();
    let query = backwards.join(" ");
    assert_eq!(keys(&all, &format!("{query} nothing")), [1]);
    assert!(keys(&all, &format!("nothing {query}")).is_empty());
}
