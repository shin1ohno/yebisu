use super::{super::fake, *};
use crate::recordings::test_support::some;

/// What a wide window has for three lines, and a narrow one.
const WIDE: usize = 300;
const NARROW: usize = 90;

fn talker() -> Told {
    tell(&fake::full(), fake::ZONE).swap_remove(fake::TALKER_ROW)
}

fn said(sentences: &[Sentence]) -> Vec<String> {
    sentences.iter().map(Sentence::whole).collect()
}

/// Thirteen facts are four lines: why it is finished, the tests, its own words in one
/// piece and the commits in one.
#[test]
fn a_closed_block_has_a_few_lines() {
    let told = talker();
    let keys: Vec<Key> = told.short.iter().map(|one| one.key).collect();
    assert_eq!(keys, [0, 1, 11, 2, 10].map(Key::Fact));
    let commits = told.short[4].whole();
    assert_eq!(
        commits,
        "Committed on rounding, merged into main, pushed: a1a1a1a (0a0a0a0 before it was \
         amended) Round half to even; b2b2b2b Return Money from Invoice::total; Committed on \
         main, not pushed: c3c3c3c Describe the rounding in the handbook"
    );
}

/// No sentence is lost: each fact, each commit and each wait has a line that opens
/// its own moment.
#[test]
fn an_open_block_has_every_sentence() {
    let full = fake::full();
    let all = tell(&full, fake::ZONE);
    assert_eq!(all.len(), full.rows.len());
    for (row, told) in full.rows.iter().zip(&all) {
        for (number, fact) in row.facts.iter().enumerate() {
            let sentence = told.whole.iter().find(|one| one.key == Key::Fact(number));
            let sentence = some(sentence);
            assert_eq!(sentence.opens, Opens::Proof(fact.evidence.clone()));
        }
        // What is chosen in a closed block is there in an open one.
        for one in &told.short {
            assert!(told.whole.iter().any(|whole| whole.key == one.key));
            assert_eq!(some(told.get(one.key)).opens, one.opens);
        }
    }
    let lines = said(&all[fake::TALKER_ROW].whole);
    let expected = [
        "Said: Invoices now round half to even, in billing/round.rs, and the change is in #408.",
        "The nightly job has to be started once by hand. … 9 more",
        "b2b2b2b Return Money from Invoice::total",
        "Its terminal was closed at 01:42, after its work",
    ];
    for line in expected {
        assert!(lines.iter().any(|one| one == line), "{line:?} {lines:#?}");
    }
    let waited = some(all[1].whole.iter().find(|one| one.key == Key::Answered(0)));
    assert_eq!(
        waited.whole(),
        "Waited 12 min for permission, 00:10 to 00:22, and got it: approve Bash: just migrate"
    );
    assert!(all[1].short.iter().all(|one| one.key != Key::Answered(0)));
    assert_eq!(
        said(&all[0].short)[1],
        "Went on at 03:20, when it was told: t2 api-tests waits for a permission"
    );
}

#[test]
fn closing_words_are_cut_and_the_rest_is_counted() {
    let told = talker();
    let closing = &told.short[3];
    for columns in [WIDE, NARROW] {
        let (text, whole) = closing.cut(columns);
        assert!(
            !whole && text.width() <= columns,
            "{}: {text}",
            text.width()
        );
        // No less than most of the room, and no mark of bold letters or code.
        assert!(text.width() > columns - 40, "{}: {text}", text.width());
        assert!(text.starts_with("Said: Invoices now round half to even"));
        assert!(text.ends_with(" more"), "{text}");
    }
    let (text, _) = closing.cut(NARROW);
    assert!(text.ends_with("… 14 more"), "five points and nine: {text}");
    // What fits is whole, and says how much is only in the recording.
    let (text, whole) = closing.cut(5_000);
    assert!(whole && text.ends_with("by hand. … 9 more"), "{text}");
    assert!(text.contains("no longer f64. · I did not touch"), "{text}");
}

#[test]
fn a_cut_is_between_words_or_letters() {
    let one = |said: &str| {
        Sentence::one(
            Key::Fact(0),
            said.into(),
            None,
            Opens::Moment(fake::uid(1), fake::NOW),
        )
    };
    let (text, whole) = one("asks: may I remove the folder with the old pictures now").cut(40);
    assert_eq!((text.as_str(), whole), ("asks: may I remove the…", false));
    let (text, _) = one(&"古い写真のフォルダを".repeat(9)).cut(40);
    assert_eq!(text, "古い写真のフォルダを古い写…");
    let (text, whole) = one("short").cut(40);
    assert_eq!((text.as_str(), whole), ("short", true));
    // Nothing fits, and nothing breaks.
    for columns in 0..20 {
        let (text, whole) = one("言葉 and words that do not fit").cut(columns);
        assert!(!whole && text.ends_with('…'), "{text}");
    }
}

/// An older recorder asks no Git: its screens name the commits.
#[test]
fn commits_without_git_are_one_line_too() {
    let mut full = fake::full();
    full.beside = Default::default();
    let told = tell(&full, fake::ZONE).swap_remove(fake::TALKER_ROW);
    assert_eq!(
        said(&told.short)[4],
        "Committed a1a1a1a Round half to even; b2b2b2b Return Money from Invoice::total; \
         c3c3c3c Describe the rounding in the handbook"
    );
    assert!(
        said(&told.whole).contains(&"Committed b2b2b2b Return Money from Invoice::total".into())
    );
}

/// Git knows commits that no fact tells, for a task has at most 16 facts.
#[test]
fn a_commit_without_a_fact_opens_its_moment() {
    let mut full = fake::full();
    let row = &mut full.rows[fake::TALKER_ROW];
    row.facts
        .retain(|one| !matches!(&one.fact, Fact::Commit { id, .. } if id != "c3c3c3c"));
    // A fact can have the id from before it was amended.
    row.facts.iter_mut().for_each(|one| {
        if let Fact::Commit { id, .. } = &mut one.fact {
            *id = "0a0a0a0".into();
        }
    });
    let told = tell(&full, fake::ZONE).swap_remove(fake::TALKER_ROW);
    let commits = told
        .whole
        .iter()
        .filter(|one| one.whole().contains("2b2b") || matches!(one.key, Key::Commit(_)));
    let commits: Vec<(Key, Moment)> = commits.map(|one| (one.key, one.at())).collect();
    assert_eq!(
        commits,
        [
            (Key::Commit(1), fake::at(128)),
            (Key::Commit(2), fake::at(130))
        ]
    );
    let first = some(
        told.whole
            .iter()
            .find(|one| one.whole().contains("a1a1a1a")),
    );
    assert!(matches!(first.key, Key::Fact(_)));
}

/// A word from long before the end is told when there is none at the end.
#[test]
fn a_task_at_work_shows_what_it_said_last() {
    let mut full = fake::full();
    let row = &mut full.rows[19];
    let mut said = row.facts[0].clone();
    said.fact = Fact::Said {
        text: "One module after the other.".into(),
    };
    said.evidence.place.at = fake::at(300);
    row.facts.push(said);
    let told = tell(&full, fake::ZONE).swap_remove(19);
    assert_eq!(told.short.len(), 2);
    assert_eq!(told.short[1].whole(), "Said: One module after the other.");
    assert_eq!(told.short[1].at(), fake::at(300));
}
