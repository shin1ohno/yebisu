use super::*;

const NOW: Unix = 1_800_000_000;

fn link(kind: HerdrKind) -> Link {
    ("studio".into(), kind)
}

fn id(kind: HerdrKind, pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: "studio".into(),
        kind,
        pane: pane.into(),
    }
}

fn sight(pane: &str, status: SidebarStatus, said: &str) -> Sight {
    Sight {
        pane: pane.into(),
        name: format!("agent {pane}"),
        space: Some("yebisu".into()),
        app: "claude".into(),
        status,
        boot: String::new(),
        seq: 0,
        said: print(said),
    }
}

const H2: HerdrKind = HerdrKind::Herdr2;

#[test]
fn an_agent_is_news_until_it_was_on_the_screen() {
    let mut ledger = Ledger::default();
    let done = || vec![sight("t1", SidebarStatus::Done, "All tests pass")];
    ledger.observe(&link(H2), done(), NOW, false);
    assert!(ledger.is_new(&id(H2, "t1")));
    // It was so before this iPad connected: no time is claimed.
    assert_eq!(ledger.entries[&id(H2, "t1")].since, None);
    assert!(ledger.see(&id(H2, "t1")));
    assert!(!ledger.see(&id(H2, "t1")));
    ledger.observe(&link(H2), done(), NOW + 5, true);
    assert!(!ledger.is_new(&id(H2, "t1")));
    // It finished again with other words.
    let again = vec![sight("t1", SidebarStatus::Done, "Docs written")];
    ledger.observe(&link(H2), again, NOW + 9, true);
    assert!(ledger.is_new(&id(H2, "t1")));
    assert_eq!(ledger.entries[&id(H2, "t1")].since, Some(NOW + 9));
}

#[test]
fn working_is_no_news_and_its_words_may_change() {
    let mut ledger = Ledger::default();
    for (step, words) in ["Reading", "Editing"].into_iter().enumerate() {
        let list = vec![sight("t1", SidebarStatus::Working, words)];
        ledger.observe(&link(H2), list, NOW + step as u64, true);
    }
    let entry = &ledger.entries[&id(H2, "t1")];
    assert_eq!((entry.news, entry.seen), (None, true));
    assert_eq!(entry.since, Some(NOW));
}

#[test]
fn a_herdr2_program_that_is_idle_again_has_finished() {
    let mut ledger = Ledger::default();
    let mut step = |status, at| {
        ledger.observe(&link(H2), vec![sight("t1", status, "")], NOW + at, true);
        ledger.is_new(&id(H2, "t1"))
    };
    assert!(!step(SidebarStatus::Working, 0));
    assert!(step(SidebarStatus::Idle, 10));
    assert!(!step(SidebarStatus::Working, 20));
    assert!(step(SidebarStatus::Done, 30));
    // Ready for the next prompt, but nobody looked at the result.
    assert!(step(SidebarStatus::Idle, 40));
    assert_eq!(ledger.entries[&id(H2, "t1")].since, Some(NOW + 30));
}

#[test]
fn herdr1_says_idle_once_another_client_showed_the_result() {
    let h1 = HerdrKind::Herdr1;
    let mut ledger = Ledger::default();
    let mut step = |status, boot: &str, seq| {
        let seen = Sight {
            boot: boot.into(),
            seq,
            ..sight("p1", status, "")
        };
        ledger.observe(&link(h1), vec![seen], NOW, true);
        ledger.is_new(&id(h1, "p1"))
    };
    assert!(step(SidebarStatus::Done, "a", 4));
    assert!(!step(SidebarStatus::Idle, "a", 5));
    // The sequence tells a second result from the first.
    assert!(step(SidebarStatus::Done, "a", 7));
    assert!(step(SidebarStatus::Done, "a", 9));
    // Finished while a client showed it: nothing to catch up on.
    assert!(!step(SidebarStatus::Working, "a", 10));
    assert!(!step(SidebarStatus::Idle, "a", 11));
}

#[test]
fn a_daemon_that_restarted_brings_no_old_news() {
    let h1 = HerdrKind::Herdr1;
    let mut ledger = Ledger::default();
    let report = |boot: &str, seq| Sight {
        boot: boot.into(),
        seq,
        ..sight("p1", SidebarStatus::Done, "")
    };
    ledger.observe(&link(h1), vec![report("a", 40)], NOW, true);
    ledger.see(&id(h1, "p1"));
    ledger.observe(&link(h1), vec![report("b", 1)], NOW + 60, false);
    assert!(!ledger.is_new(&id(h1, "p1")));
    // From here on the new boot's sequence counts.
    ledger.observe(&link(h1), vec![report("b", 3)], NOW + 90, true);
    assert!(ledger.is_new(&id(h1, "p1")));
}

#[test]
fn a_question_is_never_marked_new_and_survives_see_all() {
    let mut ledger = Ledger::default();
    let list = vec![
        sight("t1", SidebarStatus::NeedsYou, "Run it?"),
        sight("t2", SidebarStatus::Error, "E0308"),
    ];
    ledger.observe(&link(H2), list, NOW, true);
    assert!(!ledger.is_new(&id(H2, "t1")));
    assert!(ledger.is_new(&id(H2, "t2")));
    ledger.see_all();
    assert!(!ledger.is_new(&id(H2, "t2")));
    assert_eq!(ledger.entries[&id(H2, "t1")].news, Some(News::Waits));
}

#[test]
fn an_agent_missing_from_one_list_is_not_forgotten() {
    let mut ledger = Ledger::default();
    let list = || vec![sight("t1", SidebarStatus::Done, "ok")];
    ledger.observe(&link(H2), list(), NOW, true);
    ledger.see(&id(H2, "t1"));
    ledger.observe(&link(H2), Vec::new(), NOW + 1, false);
    ledger.observe(&link(H2), list(), NOW + 3, true);
    assert!(!ledger.is_new(&id(H2, "t1")));
    ledger.observe(&link(H2), Vec::new(), NOW + 10, true);
    ledger.observe(&link(H2), Vec::new(), NOW + 10 + GONE_AFTER, true);
    assert!(ledger.get(&id(H2, "t1")).is_none());
}

#[test]
fn another_host_and_the_other_herdr_keep_their_agents() {
    let mut ledger = Ledger::default();
    let list = || vec![sight("t1", SidebarStatus::Error, "x")];
    ledger.observe(&link(H2), list(), NOW, true);
    ledger.observe(&("mini".into(), H2), list(), NOW, true);
    ledger.observe(&link(HerdrKind::Herdr1), Vec::new(), NOW + 500, true);
    assert!(ledger.is_new(&id(H2, "t1")));
    ledger.forget_host("studio");
    assert!(ledger.get(&id(H2, "t1")).is_none());
    assert_eq!(ledger.entries.len(), 1);
    assert_eq!(ledger.live.len(), 1);
}

#[test]
fn away_counts_from_the_last_touch() {
    let mut ledger = Ledger::default();
    assert!(ledger.away(NOW, 30));
    ledger.look(NOW);
    assert!(!ledger.away(NOW + 29 * 60, 30));
    assert!(ledger.away(NOW + 30 * 60, 30));
    // Every touch counts, but not each is worth a write.
    let revision = ledger.revision;
    ledger.look(NOW + 10);
    assert_eq!((ledger.looked, ledger.revision), (Some(NOW + 10), revision));
}

#[test]
fn the_file_brings_everything_back() -> crate::Result<()> {
    let root = std::env::temp_dir().join(format!("yebisu-seen-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(Ledger::load(&root)?, Ledger::default());
    let mut ledger = Ledger::default();
    let list = vec![
        sight("t1", SidebarStatus::Done, "ok"),
        sight("other\0t2", SidebarStatus::Error, "名前がありません"),
        sight("t3", SidebarStatus::Working, ""),
    ];
    ledger.observe(&link(H2), list, NOW, true);
    ledger.see(&id(H2, "t1"));
    ledger.look(NOW + 4);
    ledger.save(&root)?;
    let mut back = Ledger::load(&root)?;
    back.revision = ledger.revision;
    assert_eq!(back, ledger);
    // The words of an agent are not in the file.
    let text = std::fs::read_to_string(root.join("yebisu-seen.json"))?;
    assert!(text.contains("agent t3") && !text.contains("名前"));
    std::fs::write(root.join("yebisu-seen.json"), "{}")?;
    assert!(Ledger::load(&root).is_err());
    std::fs::remove_dir_all(&root)?;
    Ok(())
}
