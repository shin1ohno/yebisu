use super::*;
use crate::{
    core::ask::parse_screen,
    shell::{
        HerdrKind,
        sidebar::{AgentRow, agent_icon::AgentIcon, model::AgentLine},
        sidebar_status::SidebarStatus,
    },
};
use std::time::Duration;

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

fn at(folder: &str, host: &str) -> (Option<String>, String, String) {
    (Some(folder.into()), "space".into(), host.into())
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
    let unknown = (None, "shop".to_owned(), "mini".to_owned());
    let places = Places::of(&[at("/src/shop", "mini"), unknown]);
    assert_eq!(places.common.as_deref(), Some("mini"));
    assert_eq!(rest(&places), [("/src/shop", ""), ("shop", "")]);
}
