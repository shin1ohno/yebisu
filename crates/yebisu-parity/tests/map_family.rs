//! Helpers listed under the agent that started them.
use yebisu_parity::family::{
    KnownMachine, MAX_DEPTH, Member, Parents, Row, ancestors, arrange, normalise_parent, root,
    urgency,
};
use yebisu_parity::map::Mark;

fn member(address: &str, parent: Option<&str>, mark: Mark) -> Member {
    Member {
        scope: 0,
        address: address.to_owned(),
        parent: parent.map(str::to_owned),
        mark,
    }
}

fn no(_: usize) -> bool {
    false
}

/// `(address, depth)` of each row.
fn drawn<'a>(rows: &[Row], members: &'a [Member]) -> Vec<(&'a str, usize)> {
    rows.iter()
        .map(|row| (members[row.index].address.as_str(), row.depth))
        .collect()
}

fn plain(members: &[Member]) -> Vec<(&str, usize)> {
    let order: Vec<usize> = (0..members.len()).collect();
    drawn(&arrange(&order, members, &no, &no), members)
}

#[test]
fn agents_without_helpers_keep_the_given_order() {
    let members = [
        member("a", None, Mark::Idle),
        member("b", None, Mark::NeedsYou),
        member("c", None, Mark::Working),
    ];
    let rows = arrange(&[2, 0, 1], &members, &no, &no);
    assert_eq!(drawn(&rows, &members), [("c", 0), ("a", 0), ("b", 0)]);
    assert!(rows.iter().all(|row| row.helpers == 0 && !row.folded));
    assert_eq!(rows[0].group, Mark::Working);
}

#[test]
fn a_helper_that_needs_you_takes_its_parent_to_that_group() {
    // The sidebar's own order: Needs you, Working, Idle.
    let members = [
        member("asks", None, Mark::NeedsYou),
        member("helper", Some("lead"), Mark::NeedsYou),
        member("busy", None, Mark::Working),
        member("lead", None, Mark::Idle),
        member("rest", None, Mark::Idle),
    ];
    let rows = arrange(&[0, 1, 2, 3, 4], &members, &no, &no);
    assert_eq!(
        drawn(&rows, &members),
        [
            ("asks", 0),
            ("lead", 0),
            ("helper", 1),
            ("busy", 0),
            ("rest", 0)
        ]
    );
    assert_eq!((rows[1].group, rows[1].helpers), (Mark::NeedsYou, 1));
    assert_eq!(rows[1].helper_mark, Some(Mark::NeedsYou));
    assert_eq!(rows[2].helper_mark, None);
}

#[test]
fn a_helper_that_is_done_does_not_move_its_parent() {
    let members = [
        member("busy", None, Mark::Working),
        member("done", None, Mark::Done),
        member("helper", Some("lead"), Mark::Done),
        member("first", None, Mark::Idle),
        member("lead", None, Mark::Idle),
    ];
    let order = [0, 1, 2, 3, 4];
    let rows = arrange(&order, &members, &no, &no);
    assert_eq!(
        drawn(&rows, &members),
        [
            ("busy", 0),
            ("done", 0),
            ("first", 0),
            ("lead", 0),
            ("helper", 1)
        ]
    );
    assert_eq!(rows[3].group, Mark::Idle);
    assert_eq!(rows[3].helper_mark, Some(Mark::Done));
}

#[test]
fn urgency_counts_a_helpers_done_as_idle() {
    assert_eq!(urgency(Mark::Idle, &[Mark::Done]), Mark::Idle);
    assert_eq!(urgency(Mark::Unknown, &[Mark::Done]), Mark::Idle);
    assert_eq!(urgency(Mark::Done, &[Mark::Done, Mark::Idle]), Mark::Done);
    assert_eq!(urgency(Mark::Done, &[Mark::Working]), Mark::Working);
    assert_eq!(
        urgency(Mark::Working, &[Mark::Idle, Mark::Error]),
        Mark::Error
    );
    assert_eq!(urgency(Mark::NeedsYou, &[]), Mark::NeedsYou);
}

#[test]
fn a_lifted_parent_goes_before_the_next_group_and_pins_keep_their_place() {
    let members = [
        member("asks", None, Mark::NeedsYou),
        member("pin", None, Mark::Idle),
        member("busy", None, Mark::Working),
        member("done", None, Mark::Done),
        member("lead", None, Mark::Idle),
        member("h1", Some("lead"), Mark::Working),
        member("h2", Some("pin"), Mark::Working),
    ];
    let pinned = |index: usize| index == 1;
    let rows = arrange(&[0, 1, 2, 5, 6, 3, 4], &members, &pinned, &no);
    assert_eq!(
        drawn(&rows, &members),
        [
            ("asks", 0),
            ("pin", 0),
            ("h2", 1),
            ("busy", 0),
            ("lead", 0),
            ("h1", 1),
            ("done", 0)
        ]
    );
}

#[test]
fn rows_that_are_not_lifted_keep_an_order_that_is_not_by_group() {
    // A person's own order: nothing here may be sorted again.
    let members = [
        member("idle", None, Mark::Idle),
        member("asks", None, Mark::NeedsYou),
        member("lead", None, Mark::Idle),
        member("busy", None, Mark::Working),
        member("h", Some("lead"), Mark::Idle),
    ];
    assert_eq!(
        plain(&members),
        [("idle", 0), ("asks", 0), ("lead", 0), ("h", 1), ("busy", 0)]
    );
}

#[test]
fn a_cycle_loses_no_row() {
    let members = [
        member("a", Some("b"), Mark::Idle),
        member("b", Some("c"), Mark::Idle),
        member("c", Some("a"), Mark::Idle),
        member("self", Some("self"), Mark::Idle),
        member("under", Some("a"), Mark::Idle),
    ];
    assert_eq!(
        plain(&members),
        [("a", 0), ("under", 1), ("b", 0), ("c", 0), ("self", 0)]
    );
}

#[test]
fn a_parent_that_is_gone_or_on_another_host_leaves_a_normal_row() {
    let mut members = vec![
        member("t1", None, Mark::Idle),
        member("t2", Some("t1"), Mark::Idle),
        member("t3", Some("gone"), Mark::Idle),
        member("t4", Some(""), Mark::Idle),
        // A record without an address is nobody's parent.
        member("", None, Mark::Idle),
    ];
    members[1].scope = 7;
    assert_eq!(
        plain(&members),
        [("t1", 0), ("t2", 0), ("t3", 0), ("t4", 0), ("", 0)]
    );
}

#[test]
fn two_hosts_with_the_same_addresses_keep_their_own_families() {
    let mut members = vec![
        member("t1", None, Mark::Idle),
        member("t2", Some("t1"), Mark::Idle),
        member("t1", None, Mark::Working),
        member("t2", Some("t1"), Mark::NeedsYou),
    ];
    members[2].scope = 1;
    members[3].scope = 1;
    let rows = arrange(&[3, 2, 0, 1], &members, &no, &no);
    let indexes: Vec<usize> = rows.iter().map(|row| row.index).collect();
    assert_eq!(indexes, [2, 3, 0, 1]);
    assert_eq!((rows[0].group, rows[2].group), (Mark::NeedsYou, Mark::Idle));
}

#[test]
fn a_plain_shell_is_listed_only_below_an_agent() {
    let members = [
        member("agent", None, Mark::Working),
        member("shell", Some("agent"), Mark::NoStatus),
        member("deep", Some("shell"), Mark::Idle),
        member("alone", None, Mark::NoStatus),
        member("started", Some("alone"), Mark::Idle),
    ];
    // `shell` and `alone` have no row in the sidebar's order.
    let rows = arrange(&[0, 2, 4], &members, &no, &no);
    assert_eq!(
        drawn(&rows, &members),
        [("agent", 0), ("shell", 1), ("deep", 2), ("started", 0)]
    );
    assert_eq!(rows[0].helpers, 2);
}

#[test]
fn a_pinned_helper_has_its_own_row_once_with_its_own_helpers() {
    let members = [
        member("lead", None, Mark::Idle),
        member("kept", Some("lead"), Mark::Working),
        member("deep", Some("kept"), Mark::Idle),
    ];
    let rows = arrange(&[1, 0, 2], &members, &|index| index == 1, &no);
    assert_eq!(
        drawn(&rows, &members),
        [("kept", 0), ("deep", 1), ("lead", 0)]
    );
    assert_eq!((rows[2].helpers, rows[2].group), (0, Mark::Idle));
}

#[test]
fn a_folded_family_shows_its_count_and_its_most_urgent_mark() {
    let members = [
        member("lead", None, Mark::Idle),
        member("h1", Some("lead"), Mark::NeedsYou),
        member("h2", Some("h1"), Mark::Working),
        member("other", None, Mark::Idle),
    ];
    // `other` has nothing to fold.
    let rows = arrange(&[0, 1, 2, 3], &members, &no, &|index| index != 1);
    assert_eq!(drawn(&rows, &members), [("lead", 0), ("other", 0)]);
    assert!(rows[0].folded && !rows[1].folded);
    assert_eq!(rows[0].helpers, 2);
    assert_eq!(rows[0].helper_mark, Some(Mark::NeedsYou));
    assert_eq!(rows[0].group, Mark::NeedsYou);
}

#[test]
fn the_tree_lines_say_which_branch_is_the_last() {
    let members = [
        member("lead", None, Mark::Idle),
        member("h1", Some("lead"), Mark::Idle),
        member("h1a", Some("h1"), Mark::Idle),
        member("h2", Some("lead"), Mark::Idle),
        member("h2a", Some("h2"), Mark::Idle),
    ];
    let rows = arrange(&[0, 1, 2, 3, 4], &members, &no, &no);
    let lines: Vec<&[bool]> = rows.iter().map(|row| row.last.as_slice()).collect();
    assert_eq!(
        lines,
        [&[][..], &[false], &[false, true], &[true], &[true, true]]
    );
}

#[test]
fn bad_and_repeated_positions_are_skipped_and_repeated_addresses_kept() {
    let members = [
        member("a", None, Mark::Idle),
        member("a", None, Mark::Idle),
        member("h", Some("a"), Mark::Idle),
    ];
    let rows = arrange(&[1, 9, 1, usize::MAX, 0, 2], &members, &no, &no);
    let indexes: Vec<usize> = rows.iter().map(|row| row.index).collect();
    assert_eq!(indexes, [1, 0, 2]);
    assert!(arrange(&[], &members, &no, &no).is_empty());
    assert!(arrange(&[0], &[], &no, &no).is_empty());
}

#[test]
fn a_very_long_chain_keeps_every_row_at_a_bounded_depth() {
    let members: Vec<Member> = (0..20_000)
        .map(|n| {
            let parent = (n > 0).then(|| format!("t{}", n - 1));
            member(&format!("t{n}"), parent.as_deref(), Mark::Idle)
        })
        .collect();
    let order: Vec<usize> = (0..members.len()).rev().collect();
    let rows = arrange(&order, &members, &no, &no);
    assert_eq!(rows.len(), members.len());
    assert_eq!(rows[0].helpers, members.len() - 1);
    // The official app follows 32 parents too.
    assert_eq!(MAX_DEPTH, 32);
    assert_eq!(rows.iter().map(|row| row.depth).max(), Some(MAX_DEPTH));
    assert!(rows.iter().all(|row| row.last.len() == row.depth));
}

#[test]
fn every_listed_row_appears_exactly_once_whatever_the_parents_say() {
    let mut seed = 20_261_224_u32;
    let mut next = |bound: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % bound
    };
    for _ in 0..300 {
        let count = 1 + next(12);
        let members: Vec<Member> = (0..count)
            .map(|n| {
                let parent = format!("t{}", next(count + 2));
                let mark = Mark::ALL[next(7)];
                member(
                    &format!("t{n}"),
                    (next(4) > 0).then_some(parent.as_str()),
                    mark,
                )
            })
            .collect();
        let order: Vec<usize> = (0..count).filter(|_| next(5) > 0).collect();
        let pin = next(count);
        let rows = arrange(&order, &members, &|index| index == pin, &no);
        let mut seen: Vec<usize> = rows.iter().map(|row| row.index).collect();
        seen.sort_unstable();
        let unique = seen.len();
        seen.dedup();
        assert_eq!(seen.len(), unique, "{members:?}");
        assert!(
            order.iter().all(|index| seen.contains(index)),
            "{members:?}"
        );
    }
}

#[test]
fn the_root_of_a_helper_is_the_agent_that_started_it_all() {
    let members = [
        member("lead", Some("gone"), Mark::Idle),
        member("mid", Some("lead"), Mark::Idle),
        member("leaf", Some("mid"), Mark::Idle),
        member("x", Some("y"), Mark::Idle),
        member("y", Some("x"), Mark::Idle),
    ];
    assert_eq!(ancestors(&members, 2), [1, 0]);
    assert_eq!(root(&members, 2), 0);
    assert_eq!(root(&members, 0), 0);
    // A cycle has no root: each is its own.
    assert_eq!((root(&members, 3), root(&members, 4)), (3, 4));
    assert!(ancestors(&members, 99).is_empty());
    let chain: Vec<Member> = (0..100)
        .map(|n| member(&format!("t{n}"), Some(&format!("t{}", n + 1)), Mark::Idle))
        .collect();
    assert_eq!(ancestors(&chain, 0).len(), MAX_DEPTH);
}

#[test]
fn a_parent_named_by_its_host_becomes_the_listed_address() {
    let machine = |id, name, host| KnownMachine { id, name, host };
    let machines = [
        machine("m1", "vps", "vps.example"),
        machine("m2", "mini", "home.example"),
        machine("m3", "studio", "home.example"),
    ];
    let own = ("core-1", "laptop");
    let clean = |parent: &str| normalise_parent(parent, own, &machines);
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(clean("t4"), some("t4"));
    assert_eq!(clean("core-1/t4"), some("t4"));
    assert_eq!(clean("laptop/t4"), some("t4"));
    assert_eq!(clean("m1/t4"), some("vps/t4"));
    assert_eq!(clean("vps.example/t4"), some("vps/t4"));
    assert_eq!(clean("vps/t4"), some("vps/t4"));
    // Two machines share this host name: it is left alone.
    assert_eq!(clean("home.example/t4"), some("home.example/t4"));
    assert_eq!(clean("elsewhere/t4"), some("elsewhere/t4"));
    let longest = "x".repeat(512);
    assert_eq!(clean(&longest), some(&longest));
    let long = "x".repeat(513);
    for bad in ["", "  ", "/t4", "vps/", "t\n4", long.as_str()] {
        assert_eq!(clean(bad), None, "{bad:?}");
    }
    // A core that sent no id or name does not claim every address.
    assert_eq!(normalise_parent("vps/t4", ("", ""), &[]), some("vps/t4"));
}

#[test]
fn a_name_that_addresses_use_wins_over_another_machines_id() {
    let machine = |id, name, host| KnownMachine { id, name, host };
    // `vps/t4` is already an address of the second machine.
    let machines = [
        machine("vps", "home", "a.example"),
        machine("m2", "vps", "b.example"),
    ];
    let clean = |parent: &str| normalise_parent(parent, ("", ""), &machines);
    assert_eq!(clean("vps/t4").as_deref(), Some("vps/t4"));
    assert_eq!(clean("m2/t4").as_deref(), Some("vps/t4"));
}

#[test]
fn the_parents_of_a_large_list_are_found_in_one_pass() {
    // Asking `root` for each of these would read the list 20,000 times.
    let members: Vec<Member> = (0..20_000)
        .map(|n| {
            let parent = (n % 4 > 0).then(|| format!("t{}", n - 1));
            member(&format!("t{n}"), parent.as_deref(), Mark::Idle)
        })
        .collect();
    let parents = Parents::of(&members);
    assert!((0..members.len()).all(|n| parents.root(n) == n - n % 4));
    assert_eq!(parents.above(7).collect::<Vec<_>>(), [6, 5, 4]);
    assert_eq!(parents.above(usize::MAX).count(), 0);
    assert_eq!(parents.root(usize::MAX), usize::MAX);
}
