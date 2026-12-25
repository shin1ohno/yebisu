//! The stand-in on the complete app. Ignored like every lab run: it needs the
//! virtual clock and the lab's fonts (`scripts/ux-lab/lab.py`).
use crate::ux_lab::{
    fleet::FleetSpec,
    screen::{Control, Device, Screen},
};
use gpui::{Keystroke, Modifiers};
use std::time::Duration;

fn fleet() -> FleetSpec {
    let agent = |title: &str| {
        serde_json::json!([{"app": "claude", "title": title,
            "plan": [{"do": "work", "secs": 900.0}]}])
    };
    let host = |name: &str, titles: [&str; 2]| {
        serde_json::json!({"name": name, "spaces": [
            {"name": name, "folder": "/src", "tabs": titles.map(agent)}]})
    };
    let hosts = [
        host("studio", ["fix flaky checkout", "認証まわりの整理"]),
        host("mini", ["log rotation", "speed up cold start"]),
    ];
    serde_json::from_value(serde_json::json!({ "hosts": hosts }))
        .unwrap_or_else(|error| panic!("fleet: {error}"))
}

fn control(screen: &mut Screen, name: &str) -> Option<Control> {
    let look = screen.look().unwrap_or_else(|error| panic!("{error}"));
    look.controls.into_iter().find(|c| c.name == name)
}

fn tap(screen: &mut Screen, name: &str) {
    let found = control(screen, name).unwrap_or_else(|| panic!("{name} is not on the screen"));
    screen
        .hands
        .tap(found.at.center(), Duration::from_millis(80));
    screen.hands.wait(Duration::from_millis(600));
}

fn reads(screen: &mut Screen, words: &str) -> bool {
    let look = screen.look().unwrap_or_else(|error| panic!("{error}"));
    look.texts.iter().any(|run| run.text.contains(words))
}

fn rows(screen: &mut Screen) -> usize {
    let look = screen.look().unwrap_or_else(|error| panic!("{error}"));
    let rows = look.controls.iter();
    rows.filter(|c| c.name.starts_with("search-result-"))
        .count()
}

/// What reached the agents, as (host, agent, event).
fn reached(screen: &Screen) -> Vec<(String, String, String)> {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let log = screen.world.log();
    let entries = log.iter().filter_map(|e| serde_json::to_value(e).ok());
    entries
        .map(|e| (text(&e["host"]), text(&e["agent"]), text(&e["event"])))
        .filter(|(_, _, event)| event != "phase")
        .collect()
}

fn escape() -> Keystroke {
    Keystroke {
        modifiers: Modifiers::default(),
        key: "escape".into(),
        key_char: None,
    }
}

#[test]
#[ignore = "UX lab"]
fn an_agent_is_found_by_name_and_opened() {
    let device = Device::default();
    let mut screen = Screen::boot(&fleet(), device).unwrap_or_else(|error| panic!("boot: {error}"));
    screen.hands.wait(Duration::from_secs(5));
    let keyboard = screen.hands.keyboard.is_up();
    let before = reached(&screen).len();

    tap(&mut screen, "sidebar-search");
    assert!(reads(&mut screen, "Search spaces and agents"));
    assert!(screen.hands.keyboard.is_up(), "the field has no keyboard");
    // A terminal that takes the focus meanwhile does not take the keys.
    screen
        .app(|this, window, cx| this.terminal_focus.clone().focus(window, cx))
        .unwrap_or_else(|error| panic!("{error}"));
    screen.hands.wait(Duration::from_millis(100));
    let all = rows(&mut screen);
    assert!(screen.hands.insert("cold"));
    screen.hands.wait(Duration::from_millis(100));
    assert!(rows(&mut screen) < all.max(2));
    if let Ok(folder) = std::env::var("YEBISU_UX_OUT") {
        let picture = screen.picture().unwrap_or_else(|error| panic!("{error}"));
        let path = format!("{folder}/search.png");
        picture.save(path).unwrap_or_else(|error| panic!("{error}"));
    }
    tap(&mut screen, "search-result-0");
    screen.hands.wait(Duration::from_secs(2));
    assert!(control(&mut screen, "search-field").is_none());
    let shown = screen.world.shown().pop().unwrap_or_default();
    assert_eq!(
        (shown.host, shown.terminals),
        ("mini".into(), vec!["t2".into()])
    );
    assert_eq!(screen.hands.keyboard.is_up(), keyboard);

    // Japanese: the query follows the committed text, not the composition.
    tap(&mut screen, "sidebar-search");
    tap(&mut screen, "search-clear-text");
    assert!(screen.hands.mark("認証"));
    screen.hands.wait(Duration::from_millis(100));
    assert!(!reads(&mut screen, "0 spaces"));
    assert!(screen.hands.insert("認証"));
    screen.hands.wait(Duration::from_millis(100));
    assert!(reads(&mut screen, "1 agent"));
    screen.hands.press(escape(), false);
    screen.hands.wait(Duration::from_millis(600));
    assert!(control(&mut screen, "search-field").is_none());

    // Nothing typed into the search reached an agent.
    assert_eq!(reached(&screen).len(), before);
}
