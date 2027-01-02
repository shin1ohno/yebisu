//! Which labelled terminals get a place, and when (issue 1814).
use super::{
    adopt::Adopter,
    herdr_doc::{Intent, View, parse_view},
};
use serde_json::{Value, json};
use sheprd_core_client::wire::Terminal;
use std::time::{Duration, Instant};

const SPACE: &str = "sp00000000000000000000000000000015";
const TAB: &str = "tb00000000000000000000000000000015";
const MOD_TAB: &str = "tb0000000000000000000000000000000f";
const GRACE: Duration = Duration::from_secs(5);

fn view(value: &Value) -> View {
    parse_view(value).unwrap_or_else(|e| panic!("{e}"))
}

fn two_spaces() -> Value {
    serde_json::from_str(include_str!("../../fixtures/herdr-app/two-spaces.json"))
        .unwrap_or_else(|e| panic!("{e}"))
}

fn terminal(address: &str, state: &str, space: &str, tab: &str) -> Terminal {
    let labels = json!({"herdr.space": space, "herdr.tab": tab});
    serde_json::from_value(json!({"address": address, "state": state, "labels": labels}))
        .unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn issue_1814_a_terminal_waits_one_read_for_the_app_that_started_it() {
    let (view, start) = (view(&two_spaces()), Instant::now());
    let listed = [terminal("t9", "live", SPACE, "tbaa")];
    let mut adopter = Adopter::default();
    assert!(adopter.observe(&view, &listed, start, GRACE).is_empty());
    let early = start + GRACE - Duration::from_millis(1);
    assert!(adopter.observe(&view, &listed, early, GRACE).is_empty());
    let intents = adopter.observe(&view, &listed, start + GRACE, GRACE);
    assert!(
        matches!(&intents[..], [Intent::NewTab { space, tab_id, terminal, .. }]
            if space == SPACE && tab_id == "tbaa" && terminal == "t9"),
        "{intents:?}"
    );
    // Gone from the list and back: it waits again.
    assert!(adopter.observe(&view, &[], start + GRACE, GRACE).is_empty());
    let back = adopter.observe(&view, &listed, start + 2 * GRACE, GRACE);
    assert!(back.is_empty());
}

#[test]
fn issue_1814_only_a_live_terminal_with_a_place_in_the_layout_moves() {
    let mut value = two_spaces();
    // A tab yebisu may not change: it holds a mod.
    let mod_tab = json!({"id": MOD_TAB, "root": {"id": MOD_TAB, "type": "row", "children": [
        {"id": "p1", "type": "block", "content": {"terminal": "t40"}},
        {"id": "p2", "type": "block", "content": {"mod": "files"}}]}});
    if let Some(tabs) = value["spaces"][0]["tabs"].as_array_mut() {
        tabs.push(mod_tab);
    }
    let view = view(&value);
    let other = view.spaces[1].id.clone();
    let start = Instant::now();
    let listed = [
        terminal("t1", "live", SPACE, "tbaa"),
        terminal("t9", "finished", SPACE, "tbaa"),
        terminal("box/t9", "live", SPACE, "tbaa"),
        terminal("t10", "live", "spff", "tbaa"),
        terminal("t11", "live", SPACE, ""),
        terminal("t12", "live", SPACE, "../tb"),
        terminal("t13", "live", &other, TAB),
        terminal("t14", "live", SPACE, MOD_TAB),
        terminal("t15", "live", SPACE, TAB),
    ];
    let mut adopter = Adopter::default();
    adopter.observe(&view, &listed, start, GRACE);
    let intents = adopter.observe(&view, &listed, start + GRACE, GRACE);
    assert!(
        matches!(&intents[..], [Intent::Split { terminal, new_terminal, .. }]
            if terminal == "t1" && new_terminal == "t15"),
        "{intents:?}"
    );
}
