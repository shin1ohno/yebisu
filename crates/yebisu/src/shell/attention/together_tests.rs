use super::{
    super::state::{AttentionState, Chosen},
    *,
};
use crate::{
    core::ask::parse_screen,
    shell::{
        HerdrKind,
        sidebar::{AgentRow, agent_icon::AgentIcon, model::AgentLine},
        sidebar_status::SidebarStatus,
    },
};
use std::time::{Duration, Instant};

fn id(pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: "studio".into(),
        kind: HerdrKind::Herdr2,
        pane: pane.into(),
    }
}

fn waiting(pane: &str, command: &str) -> Waiting {
    let screen = include_str!("../../core/ask/prompts/claude-rm.txt");
    let screen = screen.replace("rm -rf dist", command);
    let rows: Vec<String> = screen.lines().map(str::to_owned).collect();
    Waiting {
        line: AgentLine {
            row: AgentRow {
                identity: id(pane),
                name: pane.into(),
                tab: 1,
                status: SidebarStatus::NeedsYou,
                received: 0,
                icon: AgentIcon::Generic,
            },
            shown: pane.into(),
            space: None,
            space_id: None,
        },
        boot: String::new(),
        generation: 1,
        since: Duration::ZERO,
        ask: Some(parse_screen(&rows, 120)),
        report: String::new(),
        sent: None,
    }
}

#[test]
fn what_was_left_out_comes_back_in_with_another_question() {
    let mut sharing = Sharing::default();
    let (one, next) = (waiting("a", "cargo test"), waiting("a", "cargo doc"));
    sharing.turn(&one);
    assert!(holds(&sharing.out, &one) && !holds(&sharing.out, &next));
    sharing.turn(&one);
    assert!(!holds(&sharing.out, &one));
    sharing.turn(&one);
    sharing.part(&one);
    assert!(holds(&sharing.apart, &one) && !holds(&sharing.out, &one));
    sharing.retain(&[id("a")]);
    assert!(holds(&sharing.apart, &one));
    sharing.retain(&[id("b")]);
    assert!(!holds(&sharing.apart, &one), "it waits no more");
}

#[test]
fn a_refusal_tells_how_many_of_its_tap_were_answered() {
    let mut sharing = Sharing::default();
    let round = sharing.round(vec![id("a"), id("b"), id("c")]);
    let why = || "It changed".to_owned();
    let tells = |sharing: &Sharing| sharing.tells(&id("a"), why());
    assert!(sharing.is_busy(Some(round)) && !sharing.is_busy(None));
    let refused = || (id("a"), Sent::Refused(why()));
    sharing.hears(&[
        refused(),
        (id("b"), Sent::Sending),
        (id("c"), Sent::Sending),
    ]);
    assert_eq!(tells(&sharing), "It changed");
    assert!(sharing.is_busy(Some(round)));
    sharing.hears(&[
        refused(),
        (id("b"), Sent::Delivered),
        (id("c"), Sent::Sending),
    ]);
    assert_eq!(
        tells(&sharing),
        "1 other was answered, this one was not: It changed"
    );
    // c's host is gone: nobody knows whether it was answered, and b's answer
    // is known still when b waits no more.
    sharing.hears(&[refused()]);
    assert!(tells(&sharing).starts_with("1 other was"));
    assert!(!sharing.is_busy(Some(round)));
    sharing.hears(&[refused(), (id("c"), Sent::Delivered)]);
    assert_eq!(
        tells(&sharing),
        "2 others were answered, this one was not: It changed"
    );
    assert_eq!(sharing.tells(&id("z"), why()), "It changed");
    // Answered by itself since, it has nothing to do with the others.
    sharing.leaves_round(&id("a"));
    assert_eq!(tells(&sharing), "It changed");
}

/// The key of `b` was typed, and then its question was still there: of it
/// nobody can say that it was answered, least of all its own card.
#[test]
fn who_was_refused_after_all_is_not_counted_as_answered() {
    let mut sharing = Sharing::default();
    sharing.round(vec![id("a"), id("b")]);
    let why = || "It is still there".to_owned();
    let refused = |pane: &str| (id(pane), Sent::Refused(why()));
    sharing.hears(&[refused("a"), (id("b"), Sent::Delivered)]);
    assert!(sharing.tells(&id("a"), why()).starts_with("1 other was"));
    assert_eq!(sharing.tells(&id("b"), why()), why(), "it is no other");
    sharing.hears(&[refused("a"), refused("b")]);
    for pane in ["a", "b"] {
        assert_eq!(sharing.tells(&id(pane), why()), why(), "{pane}");
    }
}

fn at(folder: &str, host: &str) -> Place {
    (Some(folder.into()), "space".into(), HostName::new(host))
}

fn rest(places: &Places) -> Vec<(&str, &str)> {
    let rest = places.rest.iter();
    rest.map(|(folder, host)| (folder.as_str(), host.as_str()))
        .collect()
}

#[test]
fn what_all_have_in_common_is_told_once_and_the_rest_is_whole() {
    let same = Places::of(&[at("/src/shop", "studio"), at("/src/shop", "studio")]);
    assert_eq!(same.common.as_deref(), Some("in /src/shop · studio"));
    assert_eq!(rest(&same), [("", ""), ("", "")]);

    let trees = Places::of(&[
        at("/home/me/src/shop", "mini"),
        at("/home/me/src/shop-2", "studio"),
    ]);
    assert_eq!(trees.common.as_deref(), Some("under /home/me/src"));
    assert_eq!(rest(&trees), [("shop", "mini"), ("shop-2", "studio")]);

    // A difference further up is never hidden by the same last name.
    let deep = Places::of(&[at("/srv/prod/app", "mini"), at("/srv/test/app", "mini")]);
    assert_eq!(deep.common.as_deref(), Some("under /srv · mini"));
    assert_eq!(rest(&deep), [("prod/app", ""), ("test/app", "")]);

    let inside = Places::of(&[at("/src/app", "mini"), at("/src/app/web", "mini")]);
    assert_eq!(rest(&inside), [("app", ""), ("app/web", "")]);

    let apart = Places::of(&[at("/app", "mini"), at("/srv/app", "studio")]);
    assert_eq!(apart.common, None);
    assert_eq!(rest(&apart), [("/app", "mini"), ("/srv/app", "studio")]);
}

/// A host that does not tell a folder: then the space is what is known.
#[test]
fn an_unknown_folder_gives_the_space_and_leaves_the_others_whole() {
    let unknown = (None, "shop".to_owned(), HostName::new("mini"));
    let places = Places::of(&[at("/src/shop", "mini"), unknown]);
    assert_eq!(places.common.as_deref(), Some("mini"));
    assert_eq!(rest(&places), [("/src/shop", ""), ("shop", "")]);
}

/// A short name is the first label of an address or what the owner calls a
/// host: two can have the same.
#[test]
fn hosts_of_one_name_have_their_whole_address() {
    let (test, real) = ("me@db.staging.lan", "me@db.production.lan");
    let places = Places::of(&[
        at("/srv/app", test),
        at("/srv/app", real),
        at("/srv/app", "mini"),
    ]);
    assert_eq!(places.common.as_deref(), Some("in /srv/app"));
    assert_eq!(rest(&places), [("", test), ("", real), ("", "mini")]);
    // On one host its short name is enough, as on every other card.
    let one = Places::of(&[at("/srv/app", test), at("/srv/web", test)]);
    assert_eq!(one.common.as_deref(), Some("under /srv · db"));
    assert_eq!(rest(&one), [("app", ""), ("web", "")]);
    let named = |destination| HostName::with_saved(destination, Some("box"));
    let of = |destination| (Some("/app".to_owned()), String::new(), named(destination));
    let saved = Places::of(&[of("me@10.0.0.1"), of("me@10.0.0.2")]);
    assert_eq!(rest(&saved), [("", "me@10.0.0.1"), ("", "me@10.0.0.2")]);
}

fn card(folders: [&str; 2], hosts: [&str; 2]) -> CardOf {
    let member = |pane: &str| Member {
        to: waiting(pane, "make seed"),
        out: false,
    };
    CardOf {
        to: waiting("a", "make seed"),
        phase: Phase::Open,
        refused: None,
        with: ["a", "b"].map(member).into(),
        places: Places::of(&[at(folders[0], hosts[0]), at(folders[1], hosts[1])]),
    }
}

/// A tap was aimed at what the rows said: with other words in one of them the
/// card stands anew, and a long one is read anew.
#[test]
fn another_place_in_a_row_is_another_card() {
    let before = card(["/srv/staging", "/srv/testing"], ["mini", "mini"]);
    for now in [
        card(["/srv/staging", "/srv/production"], ["mini", "mini"]),
        card(["/srv/testing", "/srv/staging"], ["mini", "mini"]),
        card(["/srv/staging", "/srv/testing"], ["mini", "studio"]),
    ] {
        for expanded in [false, true] {
            assert_ne!(before.print(expanded), now.print(expanded), "{now:?}");
            assert_ne!(before.words(expanded), now.words(expanded), "{now:?}");
        }
    }
    let same = card(["/srv/staging", "/srv/testing"], ["mini", "mini"]);
    assert_eq!(before.print(false), same.print(false));
}

/// Whoever is answered again has to do with that tap alone.
#[test]
fn an_agent_is_part_of_its_last_tap_only() {
    let mut sharing = Sharing::default();
    let refused = |pane: &str| (id(pane), Sent::Refused("No".into()));
    let first = sharing.round(vec![id("a"), id("b"), id("c")]);
    sharing.hears(&[
        (id("a"), Sent::Delivered),
        (id("b"), Sent::Delivered),
        refused("c"),
    ]);
    let second = sharing.round(vec![id("a"), id("b")]);
    sharing.hears(&[refused("a"), (id("b"), Sent::Sending), refused("c")]);
    assert!(sharing.is_busy(Some(second)) && !sharing.is_busy(Some(first)));
    assert_eq!(sharing.tells(&id("a"), "No".into()), "No");
    assert!(
        sharing
            .tells(&id("c"), "No".into())
            .starts_with("2 others were")
    );
}

/// An answer stays on its card until the others have theirs, but not when its
/// agent asks the next question: that one takes a tap at once.
#[test]
fn who_asks_again_is_not_answered_by_the_last_tap() {
    let mut state = AttentionState::default();
    let now = Instant::now();
    state.arrive(&[id("a"), id("b")], now);
    let round = state.sharing.round(vec![id("a"), id("b")]);
    for pane in ["a", "b"] {
        state.choose(Chosen {
            key: "1".into(),
            to: waiting(pane, "make seed"),
            rank: 1,
            held: None,
            lingers: now,
            failed: None,
            round: Some(round),
        });
    }
    let on_its_way = |of: &AgentIdentity| *of == id("b");
    let sent = [(id("a"), Sent::Delivered), (id("b"), Sent::Sending)];
    state.sharing.hears(&sent);
    state.prune(now, on_its_way, |_| false);
    assert!(state.chosen(&id("a")).is_some(), "it waits for b");
    state.sharing.hears(&sent[1..]);
    state.prune(now, on_its_way, |of| *of == id("a"));
    assert!(state.chosen(&id("a")).is_none() && state.chosen(&id("b")).is_some());
}
