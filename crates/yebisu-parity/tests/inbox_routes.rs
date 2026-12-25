//! One daemon that is listed under two addresses, one after the other
//! (herdr-app#1987).
use std::collections::BTreeSet;
use yebisu_parity::Result;
use yebisu_parity::inbox::{
    AgentKey, Batch, Effect, Group, Herdr, Inbox, News, ReadMarks, Report, Word,
};

const LAN: &str = "me@lan";
const WAN: &str = "me@wan";

fn key(host: &str, herdr: Herdr) -> AgentKey {
    AgentKey {
        host: host.into(),
        herdr,
        pane: "p1".into(),
    }
}

/// The daemon "boot" says over `host` that its one agent is `word`; the
/// banners this gives.
fn says(inbox: &mut Inbox, host: &str, herdr: Herdr, word: Word, seq: u64) -> Vec<News> {
    let mut report = Report::new(key(host, herdr), word);
    report.seq = seq;
    let batch = Batch {
        host: host.into(),
        herdr,
        epoch: "boot".into(),
        now_ms: seq,
        complete: true,
        reports: vec![report],
    };
    let effects = inbox.observe(batch, &BTreeSet::new());
    let news = effects.into_iter().filter_map(|effect| match effect {
        Effect::Banner(banner) => Some(banner.news),
        _ => None,
    });
    news.collect()
}

/// Every row as `host group`.
fn rows(inbox: &Inbox) -> Vec<(String, Group)> {
    let sections = inbox.sections(&|_| None, &|_| 0).into_iter();
    let rows = sections.flat_map(|(_, rows)| rows);
    rows.map(|row| (row.key.host, row.group)).collect()
}

#[test]
fn issue_1987_what_was_read_stays_read_over_the_other_address() -> Result<()> {
    for herdr in [Herdr::One, Herdr::Two] {
        let mut inbox = Inbox::default();
        says(&mut inbox, LAN, herdr, Word::Working, 1);
        says(&mut inbox, LAN, herdr, Word::Done, 2);
        assert_eq!(rows(&inbox), [(LAN.into(), Group::Done)]);
        inbox.mark_read(&key(LAN, herdr));
        inbox.disconnect(LAN, herdr);
        inbox.hand_over(LAN, WAN, herdr, "boot");
        assert!(says(&mut inbox, WAN, herdr, Word::Done, 2).is_empty());
        assert_eq!(rows(&inbox), [(WAN.into(), Group::Idle)], "{herdr:?}");
        // Marked unread there, it is unread once it is back.
        inbox.mark_unread(&key(WAN, herdr));
        inbox.disconnect(WAN, herdr);
        let effects = inbox.hand_over(WAN, LAN, herdr, "boot");
        assert_eq!(effects, [Effect::Save], "{herdr:?}");
        says(&mut inbox, LAN, herdr, Word::Done, 2);
        assert_eq!(rows(&inbox), [(LAN.into(), Group::Done)], "{herdr:?}");
        assert_eq!(inbox.marks().iter().count(), 1, "a mark for each address");
        // The file has it under the address it is read from.
        let mut next = Inbox::default();
        next.restore(ReadMarks::decode(&inbox.marks().encode()?)?);
        next.hand_over(LAN, WAN, herdr, "boot");
        says(&mut next, WAN, herdr, Word::Done, 2);
        assert_eq!(rows(&next), [(WAN.into(), Group::Done)], "{herdr:?}");
    }
    Ok(())
}

#[test]
fn issue_1987_news_during_the_change_of_address_is_told_once() {
    let mut inbox = Inbox::default();
    says(&mut inbox, LAN, Herdr::Two, Word::Working, 0);
    inbox.disconnect(LAN, Herdr::Two);
    inbox.hand_over(LAN, WAN, Herdr::Two, "boot");
    let news = says(&mut inbox, WAN, Herdr::Two, Word::Blocked, 0);
    assert_eq!(news, [News::NeedsYou]);
    inbox.disconnect(WAN, Herdr::Two);
    inbox.hand_over(WAN, LAN, Herdr::Two, "boot");
    assert!(says(&mut inbox, LAN, Herdr::Two, Word::Blocked, 0).is_empty());
}

#[test]
fn issue_1987_another_daemon_or_a_connected_list_takes_nothing() {
    let mut inbox = Inbox::default();
    says(&mut inbox, LAN, Herdr::One, Word::Done, 2);
    inbox.mark_read(&key(LAN, Herdr::One));
    for (epoch, herdr) in [
        ("other", Herdr::One),
        ("", Herdr::One),
        ("boot", Herdr::Two),
    ] {
        assert!(inbox.hand_over(LAN, WAN, herdr, epoch).is_empty());
    }
    assert_eq!(rows(&inbox), [(LAN.into(), Group::Idle)]);
    // Both were listed before they were known to be one: the list that is
    // connected knows its agents, and lacks only what was read.
    says(&mut inbox, WAN, Herdr::One, Word::Blocked, 3);
    inbox.hand_over(LAN, WAN, Herdr::One, "boot");
    assert_eq!(rows(&inbox), [(WAN.into(), Group::NeedsYou)]);
    says(&mut inbox, WAN, Herdr::One, Word::Done, 4);
    assert_eq!(rows(&inbox), [(WAN.into(), Group::Done)], "a later finish");
}

/// The iPad restarts and the other address answers first, so its list is not
/// known to be the machine whose marks are in the file.
#[test]
fn issue_1987_a_mark_of_the_last_run_outlives_a_list_that_came_first() -> Result<()> {
    for (herdr, word, read) in [
        (Herdr::One, Word::Done, Group::Idle),
        (Herdr::Two, Word::Idle, Group::Done),
    ] {
        let mut last = Inbox::default();
        says(&mut last, LAN, herdr, word, 2);
        // Herdr 1 calls it done, so it is read; Herdr 2 says nothing of it.
        if herdr == Herdr::One {
            last.mark_read(&key(LAN, herdr));
        } else {
            last.mark_unread(&key(LAN, herdr));
        }
        let file = last.marks().encode()?;
        // Whichever of the two leads once both are connected.
        for (from, to, both) in [(WAN, LAN, false), (LAN, WAN, false), (LAN, WAN, true)] {
            let mut inbox = Inbox::default();
            inbox.restore(ReadMarks::decode(&file)?);
            says(&mut inbox, WAN, herdr, word, 2);
            if both {
                says(&mut inbox, LAN, herdr, word, 2);
            }
            inbox.hand_over(from, to, herdr, "boot");
            says(&mut inbox, to, herdr, word, 2);
            let label = format!("{herdr:?} {from} {to} {both}");
            assert_eq!(rows(&inbox), [(to.into(), read)], "{label}");
            assert_eq!(inbox.marks().iter().count(), 1, "{label}");
        }
    }
    Ok(())
}

/// An agent that starts while the address changes was never listed before.
#[test]
fn issue_1987_a_new_agent_during_the_change_of_address_is_news() {
    let mut inbox = Inbox::default();
    says(&mut inbox, LAN, Herdr::One, Word::Working, 1);
    inbox.disconnect(LAN, Herdr::One);
    inbox.hand_over(LAN, WAN, Herdr::One, "boot");
    let mut new = Report::new(key(WAN, Herdr::One), Word::Blocked);
    new.key.pane = "p2".into();
    new.seq = 2;
    let batch = Batch {
        host: WAN.into(),
        herdr: Herdr::One,
        epoch: "boot".into(),
        now_ms: 2,
        complete: true,
        reports: vec![new],
    };
    let effects = inbox.observe(batch, &BTreeSet::new());
    let told = |effect: &Effect| matches!(effect, Effect::Banner(b) if b.news == News::NeedsYou);
    assert_eq!(effects.iter().filter(|effect| told(effect)).count(), 1);
}
