use super::*;
use crate::shell::digest::groups::checks::member;

fn lost(pane: &str, name: &str) -> Member {
    Member {
        lost: Some(1),
        ..member(pane, name, SidebarStatus::NeedsYou)
    }
}

fn names(shown: &[Shown]) -> Vec<String> {
    let name = |shown: &Shown| match shown {
        Shown::Live(line) => line.shown.clone(),
        Shown::Lost(member) => format!("({})", member.line.shown),
    };
    shown.iter().map(name).collect()
}

#[test]
fn lost_agents_keep_their_place_between_live_ones() {
    let live = |pane, name| member(pane, name, SidebarStatus::Working);
    let members = [
        lost("t1", "api"),
        live("t2", "docs"),
        lost("t3", "web"),
        live("t4", "tests"),
    ];
    let lines = vec![members[1].line.clone(), members[3].line.clone()];
    let shown = merge(lines, &members, "");
    assert_eq!(names(&shown), ["(api)", "docs", "(web)", "tests"]);
    // A filter leaves the lost ones it names, and drops the others.
    assert_eq!(names(&merge(Vec::new(), &members, "web")), ["(web)"]);
}

#[test]
fn a_live_line_the_roster_lacks_is_still_drawn() {
    let line = member("t9", "new", SidebarStatus::Working).line;
    assert_eq!(
        names(&merge(vec![line], &[lost("t1", "api")], "")),
        ["(api)", "new"]
    );
}

#[test]
fn the_notice_goes_where_the_screen_is_empty() {
    // Cells of a screen four columns wide.
    let ends = |rows: &[&str]| {
        let cells: Vec<String> = rows.concat().chars().map(String::from).collect();
        ends_early(4, cells.iter().map(String::as_str))
    };
    assert!(ends(&["done", ">   ", "    ", "    ", "    "]));
    // The last line but one still says something.
    assert!(!ends(&["done", ">   ", "    ", " ok ", "    "]));
    assert!(ends(&[]));
}

#[test]
fn a_lost_state_is_told_in_the_past() {
    assert_eq!(past(SidebarStatus::NeedsYou), "was Needs you");
}
