//! Hostile, huge and odd input.
use std::collections::{BTreeMap, BTreeSet};
use unicode_segmentation::UnicodeSegmentation;
use yebisu_parity::inbox::{
    AgentKey, Batch, Effect, Group, Herdr, Inbox, MAX_AGENTS, MAX_HOSTS, MAX_REPORTS, MAX_TEXT,
    ReadMarks, Report, Word,
};

fn key(host: &str, pane: &str) -> AgentKey {
    AgentKey {
        host: host.into(),
        herdr: Herdr::Two,
        pane: pane.into(),
    }
}

fn list(host: &str, reports: Vec<Report>) -> Batch {
    Batch {
        host: host.into(),
        herdr: Herdr::Two,
        epoch: "a".into(),
        now_ms: 1,
        complete: true,
        reports,
    }
}

fn count(inbox: &Inbox) -> usize {
    inbox
        .sections(&|_| None, &|_| 0)
        .iter()
        .map(|(_, rows)| rows.len())
        .sum()
}

fn title(text: &str) -> String {
    let mut report = Report::new(key("mac", "t1"), Word::Idle);
    report.title = text.into();
    let mut inbox = Inbox::default();
    inbox.observe(list("mac", vec![report]), &BTreeSet::new());
    inbox.sections(&|_| None, &|_| 0)[0].1[0].title.clone()
}

#[test]
fn text_is_one_line_without_controls() {
    assert_eq!(
        title("\u{1b}[31mfix\u{7}\r\n\tthe   build "),
        "[31mfix the build"
    );
    assert_eq!(title(" \n\u{0} "), "");
    assert_eq!(title(""), "");
    // A name of only wide or fixed spaces draws nothing: it is no name.
    assert_eq!(title("\u{3000}\u{a0}"), "");
    assert_eq!(
        title("\u{3000}請求書\u{3000}\u{3000}修正\u{a0}"),
        "請求書 修正"
    );
    assert_eq!(title("一行目\u{2028}二行目"), "一行目 二行目");
    // Overrides could make a row read as something else.
    assert_eq!(title("a\u{202e}gpj.exe\u{2066}\u{200b}b"), "agpj.exeb");
    // Text that is only written from the right stays as it is.
    assert_eq!(title("إصلاح الخطأ"), "إصلاح الخطأ");
    assert_eq!(
        title("👨\u{200d}👩\u{200d}👧 家族"),
        "👨\u{200d}👩\u{200d}👧 家族"
    );
}

#[test]
fn long_text_is_cut_between_characters() {
    assert_eq!(MAX_TEXT, 160);
    assert_eq!(title(&"あ".repeat(160)), "あ".repeat(160));
    assert_eq!(title(&"あ".repeat(161)), format!("{}…", "あ".repeat(159)));
    let flags = title(&"🇯🇵".repeat(400));
    assert_eq!(flags, format!("{}…", "🇯🇵".repeat(159)));
    // A vowel sign belongs to its letter.
    let hindi = title(&"नि".repeat(161));
    assert_eq!(hindi, format!("{}…", "नि".repeat(159)));
    let huge = title(&"x".repeat(5_000_000));
    assert_eq!(huge.graphemes(true).count(), 160);
    // One character with a million accents would paint over other rows.
    let accents = title(&format!("a{}", "\u{301}".repeat(1_000_000)));
    assert_eq!(accents, "\u{fffd}…");
    let most = format!("é{}", "\u{301}".repeat(31));
    assert_eq!((most.len(), title(&most)), (64, most.clone()));
    assert_eq!(title(&format!("{most}\u{301}")), "\u{fffd}");
    assert_eq!(title("e\u{301}te\u{301}"), "e\u{301}te\u{301}");
}

#[test]
fn reports_that_are_not_of_this_list_are_ignored() {
    let mut inbox = Inbox::default();
    let mut old = Report::new(key("mac", "t2"), Word::Blocked);
    old.key.herdr = Herdr::One;
    let reports = vec![
        Report::new(key("mac", "t1"), Word::Idle),
        Report::new(key("vps", "t1"), Word::Blocked),
        old,
        Report::new(key("mac", ""), Word::Blocked),
        Report::new(key("mac", &"x".repeat(2_000)), Word::Blocked),
        // The same agent twice: the first one counts.
        Report::new(key("mac", "t1"), Word::Blocked),
    ];
    inbox.observe(list("mac", reports), &BTreeSet::new());
    let sections = inbox.sections(&|_| None, &|_| 0);
    assert_eq!(sections.len(), 1);
    assert_eq!((sections[0].0, sections[0].1.len()), (Group::Idle, 1));
}

#[test]
fn a_host_without_a_usable_name_is_ignored() {
    let mut inbox = Inbox::default();
    for host in [String::new(), "h".repeat(2_000)] {
        let report = Report::new(key(&host, "t1"), Word::Idle);
        assert_eq!(
            inbox.observe(list(&host, vec![report]), &BTreeSet::new()),
            []
        );
    }
    assert_eq!(count(&inbox), 0);
}

#[test]
fn a_huge_epoch_is_not_kept() {
    let mut report = Report::new(key("mac", "t1"), Word::Idle);
    report.turn = Some(1);
    let mut batch = list("mac", vec![report]);
    batch.epoch = "e".repeat(100_000);
    let mut inbox = Inbox::default();
    inbox.observe(batch, &BTreeSet::new());
    let rows = inbox.sections(&|_| None, &|_| 0);
    assert_eq!(rows[0].1[0].epoch, "");
}

#[test]
fn agents_and_hosts_are_bounded() {
    let mut inbox = Inbox::default();
    let many = |host: &str, n: usize| {
        let reports = (0..n)
            .map(|at| Report::new(key(host, &format!("t{at:05}")), Word::Idle))
            .collect();
        list(host, reports)
    };
    inbox.observe(many("h0", MAX_REPORTS + 5), &BTreeSet::new());
    assert_eq!(count(&inbox), MAX_REPORTS);
    for host in 1..=MAX_AGENTS / MAX_REPORTS {
        inbox.observe(many(&format!("h{host}"), MAX_REPORTS), &BTreeSet::new());
    }
    assert_eq!(count(&inbox), MAX_AGENTS);
    // A host that is away gives its room to one that is here.
    inbox.disconnect("h0", Herdr::Two);
    inbox.observe(many("new", 3), &BTreeSet::new());
    assert_eq!(count(&inbox), MAX_AGENTS - MAX_REPORTS + 3);

    let mut inbox = Inbox::default();
    for host in 0..MAX_HOSTS + 1 {
        inbox.observe(many(&format!("h{host}"), 1), &BTreeSet::new());
    }
    assert_eq!(count(&inbox), MAX_HOSTS);
    inbox.disconnect("h3", Herdr::Two);
    inbox.observe(many("new", 1), &BTreeSet::new());
    assert_eq!(count(&inbox), MAX_HOSTS);
}

#[test]
fn turns_at_the_end_of_the_range_do_not_overflow() {
    let at = |word, turn, seen| {
        let mut report = Report::new(key("mac", "t1"), word);
        report.turn = Some(turn);
        report.seen_turn = seen;
        list("mac", vec![report])
    };
    let mut inbox = Inbox::default();
    let none = BTreeSet::new();
    inbox.observe(at(Word::Working, u64::MAX, Some(0)), &none);
    inbox.observe(at(Word::Blocked, u64::MAX, Some(0)), &none);
    inbox.observe(at(Word::Idle, u64::MAX, Some(u64::MAX)), &none);
    let effects = inbox.mark_unread(&key("mac", "t1"));
    assert!(effects.contains(&Effect::WriteSeen {
        key: key("mac", "t1"),
        turn: u64::MAX - 1
    }));
    inbox.observe(at(Word::Idle, 0, None), &none);
    assert_eq!(inbox.unread(), 0);
}

/// A small fixed-seed generator, so a failure repeats.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

#[test]
fn random_histories_keep_the_rules() {
    const WORDS: [Word; 6] = [
        Word::Blocked,
        Word::Error,
        Word::Working,
        Word::Done,
        Word::Idle,
        Word::Unknown,
    ];
    let mut banners = 0;
    for seed in 1..=300 {
        let mut dice = Dice(seed * 0x9e37_79b9);
        let mut inbox = Inbox::default();
        let mut turns: BTreeMap<AgentKey, u64> = BTreeMap::new();
        let mut told: BTreeSet<(AgentKey, u64)> = BTreeSet::new();
        for step in 0..120 {
            let mut reports = Vec::new();
            let whole = dice.roll(10) > 0;
            for pane in ["t1", "t2", "t3"] {
                let key = key("mac", pane);
                if dice.roll(12) == 0 {
                    // A pane that leaves the whole list comes back as new.
                    told.retain(|(agent, _)| !whole || *agent != key);
                    continue;
                }
                let turn = turns.entry(key.clone()).or_default();
                *turn += u64::from(dice.roll(3) == 0);
                let mut report = Report::new(key, WORDS[dice.roll(6) as usize]);
                report.turn = Some(*turn);
                report.seen_turn = (dice.roll(3) > 0).then(|| dice.roll(*turn + 2));
                reports.push(report);
            }
            let drawn: BTreeSet<_> = ["t1", "t2"]
                .into_iter()
                .filter(|_| dice.roll(4) == 0)
                .map(|pane| key("mac", pane))
                .collect();
            let mut batch = list("mac", reports);
            batch.now_ms = step;
            batch.complete = whole;
            let mut effects = inbox.observe(batch, &drawn);
            match dice.roll(8) {
                0 => effects.extend(inbox.mark_read(&key("mac", "t1"))),
                1 => effects.extend(inbox.mark_unread(&key("mac", "t2"))),
                2 => inbox.disconnect("mac", Herdr::Two),
                _ => {}
            }
            for effect in &effects {
                match effect {
                    Effect::Banner(banner) => {
                        banners += 1;
                        assert!(!drawn.contains(&banner.key));
                        let turn = banner.turn.unwrap_or_default();
                        let first = told.insert((banner.key.clone(), turn));
                        assert!(first, "seed {seed} step {step}: {banner:?}");
                    }
                    Effect::WriteSeen { key, turn } => assert!(*turn <= turns[key]),
                    Effect::Save => {}
                }
            }
            let sections = inbox.sections(&|_| None, &|_| 0);
            let mut unread = 0;
            for (group, rows) in &sections {
                assert!(!rows.is_empty());
                for row in rows {
                    assert_eq!(row.group, *group);
                    assert_eq!(row.unread, *group == Group::Done);
                    unread += usize::from(row.unread);
                }
            }
            assert_eq!(inbox.unread(), unread);
            let back = inbox.marks().encode().and_then(|b| ReadMarks::decode(&b));
            assert_eq!(back.as_ref(), Ok(inbox.marks()));
        }
    }
    assert!(banners > 1_000, "{banners}");
}
