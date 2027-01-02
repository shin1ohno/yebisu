use super::*;
use yebisu_check::catalog::Act;

fn arranged(panes: u8) -> Docs {
    let act = Act::Arrange {
        host: "h2".to_owned(),
        spaces: 2,
        tabs: 2,
        panes,
        agents: 0,
        lines: 0,
        names: Default::default(),
    };
    let plan = Plan::of(&act).and_then(Result::ok);
    let mut docs = Docs::new(&["p1", "p2"], 1);
    docs.arrange(&plan.unwrap_or_else(|| panic!("{act:?}")));
    docs
}

#[test]
fn a_pane_lies_behind_its_neighbours_and_the_lines_between() {
    // 1 | 2 over 3 | 4, as the app lays out 50 x 21 cells.
    let sizes = |terminal: &str| match terminal {
        "p2" | "p3" => Some((16, 10)),
        "p1" | "p4" => Some((16, 21)),
        _ => None,
    };
    let docs = arranged(4);
    let places = ["p1", "p2", "p3", "p4", "p5", "p9"].map(|pane| docs.place(pane, &sizes));
    assert_eq!(
        places,
        [
            Some((0, 0)),
            Some((17, 0)),
            Some((17, 11)),
            Some((34, 0)),
            Some((0, 0)),
            None
        ]
    );
}

#[test]
fn a_pane_alone_on_the_screen_begins_at_the_first_cell() {
    let docs = arranged(3);
    let only = |terminal: &str| (terminal == "p3").then_some((80, 24));
    assert_eq!(docs.place("p3", &only), Some((0, 0)));
}
