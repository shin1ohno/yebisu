//! The last layout seen of each Herdr 1 tab.
use yebisu_parity::Error;
use yebisu_parity::layout_memory::{LayoutMemory, TABS};
use yebisu_parity::rect::PaneRect;

type Test = Result<(), Error>;

fn pane(id: &str, x: u16, cols: u16) -> (String, PaneRect) {
    (
        id.to_owned(),
        PaneRect {
            x,
            y: 0,
            cols,
            rows: 24,
        },
    )
}

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|&name| name.to_owned()).collect()
}

#[test]
fn a_tab_seen_once_is_recalled_in_the_order_asked_for() -> Test {
    let mut memory = LayoutMemory::default();
    let seen = [pane("p1", 0, 40), pane("p2", 41, 39)];
    assert!(memory.remember("boot-a", "w1:t1", &seen, false)?);
    assert_eq!(
        memory.recall("boot-a", "w1:t1", &ids(&["p2", "p1"])),
        Some(vec![pane("p2", 41, 39), pane("p1", 0, 40)])
    );
    // The same layout again is no news.
    assert!(!memory.remember("boot-a", "w1:t1", &seen, false)?);
    Ok(())
}

#[test]
fn another_boot_tab_or_set_of_panes_is_never_mixed_in() -> Test {
    let mut memory = LayoutMemory::default();
    memory.remember(
        "boot-a",
        "t1",
        &[pane("p1", 0, 40), pane("p2", 41, 39)],
        false,
    )?;
    assert_eq!(memory.recall("boot-b", "t1", &ids(&["p1", "p2"])), None);
    assert_eq!(memory.recall("boot-a", "t2", &ids(&["p1", "p2"])), None);
    for other in [
        vec!["p1"],
        vec!["p1", "p3"],
        vec!["p1", "p2", "p3"],
        vec!["p1", "p1"],
        vec![],
    ] {
        assert_eq!(
            memory.recall("boot-a", "t1", &ids(&other)),
            None,
            "{other:?}"
        );
    }
    Ok(())
}

#[test]
fn the_latest_layout_replaces_the_one_before() -> Test {
    let mut memory = LayoutMemory::default();
    memory.remember("b", "t", &[pane("p1", 0, 40), pane("p2", 41, 39)], false)?;
    assert!(memory.remember("b", "t", &[pane("p1", 0, 20), pane("p2", 21, 59)], false)?);
    assert_eq!(
        memory.recall("b", "t", &ids(&["p1", "p2"])),
        Some(vec![pane("p1", 0, 20), pane("p2", 21, 59)])
    );
    assert_eq!(memory.len(), 1);
    Ok(())
}

#[test]
fn zooming_a_pane_does_not_forget_the_layout_behind_it() -> Test {
    let mut memory = LayoutMemory::default();
    memory.remember("b", "t", &[pane("p1", 0, 40), pane("p2", 41, 39)], false)?;
    assert!(!memory.remember("b", "t", &[pane("p1", 0, 80)], true)?);
    assert!(memory.recall("b", "t", &ids(&["p1", "p2"])).is_some());
    Ok(())
}

#[test]
fn only_the_last_tabs_seen_are_kept() -> Test {
    let mut memory = LayoutMemory::default();
    for n in 0..TABS {
        memory.remember("b", &format!("t{n}"), &[pane("p", 0, 80)], false)?;
    }
    // Seeing the oldest again makes it the newest.
    memory.remember("b", "t0", &[pane("p", 0, 80)], false)?;
    memory.remember("b", "new", &[pane("p", 0, 80)], false)?;
    assert_eq!(memory.len(), TABS);
    assert!(memory.recall("b", "t0", &ids(&["p"])).is_some());
    assert!(memory.recall("b", "t1", &ids(&["p"])).is_none());
    Ok(())
}

#[test]
fn a_layout_that_cannot_be_drawn_is_refused_and_the_last_good_one_stays() -> Test {
    let mut memory = LayoutMemory::default();
    let good = [pane("p1", 0, 40), pane("p2", 41, 39)];
    memory.remember("b", "t", &good, false)?;
    let overlap = [pane("p1", 0, 40), pane("p2", 20, 40)];
    let twice = [pane("p1", 0, 40), pane("p1", 41, 39)];
    let long = "x".repeat(513);
    for bad in [
        &overlap[..],
        &twice[..],
        &[],
        &[pane("", 0, 10)],
        &[pane(&long, 0, 10)],
    ] {
        assert_eq!(
            memory.remember("b", "t", bad, false),
            Err(Error::Invalid("pane layout"))
        );
    }
    let many: Vec<_> = (0..65).map(|n| pane(&format!("p{n}"), n * 2, 1)).collect();
    assert_eq!(
        memory.remember("b", "t", &many, false),
        Err(Error::TooLarge {
            what: "pane layout",
            limit: 64
        })
    );
    for (boot, tab) in [
        ("", "t"),
        ("b", ""),
        (long.as_str(), "t"),
        ("b", long.as_str()),
    ] {
        assert_eq!(
            memory.remember(boot, tab, &good, false),
            Err(Error::Invalid("tab id"))
        );
    }
    assert!(memory.recall("b", "t", &ids(&["p1", "p2"])).is_some());
    Ok(())
}

#[test]
fn a_boot_that_ended_is_forgotten() -> Test {
    let mut memory = LayoutMemory::default();
    memory.remember("old", "t", &[pane("p", 0, 80)], false)?;
    memory.remember("new", "t", &[pane("p", 0, 80)], false)?;
    memory.forget("old");
    assert!(memory.recall("old", "t", &ids(&["p"])).is_none());
    assert!(memory.recall("new", "t", &ids(&["p"])).is_some());
    assert!(!memory.is_empty());
    Ok(())
}

#[test]
fn the_longest_ids_allowed_are_kept() -> Test {
    let mut memory = LayoutMemory::default();
    let long = "x".repeat(512);
    memory.remember(&long, &long, &[pane(&long, 0, 80)], false)?;
    assert!(memory.recall(&long, &long, &ids(&[&long])).is_some());
    Ok(())
}
