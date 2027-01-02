//! The browser demo as the page drives it: events in, the view out.
use serde_json::{Value, json};
use yebisu_parity_web::Play;

struct Screen {
    play: Play,
    now: u64,
}

impl Screen {
    fn new() -> Self {
        Self {
            play: Play::new(1_000),
            now: 1_000,
        }
    }

    fn send(&mut self, event: Value) -> Value {
        self.now += 16;
        self.play.event(&event, self.now);
        self.play.view()
    }

    fn tap(&mut self, id: &str) -> Value {
        self.send(json!({"e": "tap", "id": id}))
    }

    fn swipe(&mut self, on: &str, dx: f64) -> Value {
        let at = |phase: &str, x: f64| json!({"e": "pointer", "on": on, "phase": phase, "x": x, "y": 20, "width": 300});
        self.send(at("start", 150.));
        for step in 1..=10 {
            self.send(at("move", 150. + dx * f64::from(step) / 10.));
        }
        self.send(at("end", 150. + dx))
    }

    fn wait(&mut self, ms: u64) -> Value {
        for _ in 0..ms / 50 {
            self.now += 50;
            self.play.tick(self.now);
        }
        self.play.view()
    }
}

fn row(view: &Value, id: &str) -> Value {
    let sections = view["sections"].as_array().cloned().unwrap_or_default();
    let mut rows = sections
        .iter()
        .flat_map(|s| s["rows"].as_array().cloned().unwrap_or_default());
    rows.find(|row| row["id"] == id).unwrap_or_default()
}

fn wire(view: &Value) -> Vec<String> {
    let all = view["wire"].as_array().cloned().unwrap_or_default();
    all.iter()
        .map(|line| format!("{} {}", line["to"], line["shown"]).replace('"', ""))
        .collect()
}

fn focused(view: &Value) -> String {
    let panes = view["panes"].as_array().cloned().unwrap_or_default();
    let pane = panes.iter().find(|pane| pane["focused"] == true);
    pane.and_then(|pane| pane["id"].as_str())
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn the_inbox_opens_with_needs_you_first_and_one_unread_agent() {
    let view = Screen::new().play.view();
    assert_eq!(view["tab"], "inbox");
    assert_eq!(view["sections"][0]["title"], "Needs you");
    assert_eq!(view["unread"], 1);
    assert_eq!(row(&view, "lab/t1")["unread"], true);
    assert_eq!(
        row(&view, "lab/t3")["depth"],
        1,
        "a helper is below its agent"
    );
}

#[test]
fn a_right_swipe_reads_and_the_next_one_pins() {
    let mut screen = Screen::new();
    let view = screen.swipe("row:lab/t1", 230.);
    assert_eq!(row(&view, "lab/t1")["unread"], false);
    assert_eq!(row(&view, "lab/t1")["pinned"], false);
    let view = screen.swipe("row:lab/t1", 230.);
    assert_eq!(row(&view, "lab/t1")["pinned"], true);
    let view = screen.swipe("row:lab/t1", 230.);
    assert_eq!(row(&view, "lab/t1")["pinned"], false);
    assert!(wire(&view).is_empty(), "nothing was sent to a terminal");
}

#[test]
fn a_left_swipe_sends_one_esc_to_that_agent_and_keeps_the_focus() {
    let mut screen = Screen::new();
    let view = screen.swipe("row:t3", -230.);
    assert_eq!(wire(&view), ["t3 ESC "]);
    assert_eq!(focused(&view), "t1");
    assert_eq!(row(&view, "t3")["esc"], "sent");
}

#[test]
fn a_short_swipe_shows_the_button_and_a_tap_runs_it() {
    let mut screen = Screen::new();
    let view = screen.swipe("row:t3", -60.);
    assert_eq!(row(&view, "t3")["open"], "trailing");
    assert!(wire(&view).is_empty());
    let at = |phase: &str| json!({"e": "pointer", "on": "row:t3", "phase": phase, "x": 280, "y": 20, "width": 300});
    screen.send(at("start"));
    let view = screen.send(at("end"));
    assert_eq!(wire(&view), ["t3 ESC "]);
}

#[test]
fn compose_is_one_paste_and_then_return() {
    let mut screen = Screen::new();
    screen.tap("compose:open");
    screen.send(json!({"e": "compose_text", "text": "税込みで\n確認"}));
    screen.send(json!({"e": "compose_text", "text": "税込みの\n確認"}));
    screen.tap("compose:photo");
    let view =
        screen.send(json!({"e": "attach", "name": "a b.jpg", "bytes": 10, "screenshot": false}));
    assert_eq!(view["compose"]["text"], "税込みの\n確認");
    assert_eq!(view["compose"]["can_send"], true);
    screen.tap("compose:send");
    let view = screen.wait(400);
    assert_eq!(view["compose"], Value::Null);
    let wire = wire(&view);
    let pastes: Vec<&String> = wire.iter().filter(|line| line.contains("[200~")).collect();
    assert_eq!(pastes.len(), 1, "{wire:?}");
    assert!(
        pastes[0].contains("税込みの⏎確認") && pastes[0].contains("[201~"),
        "{wire:?}"
    );
    assert!(
        wire.last().is_some_and(|line| line.ends_with(" CR")),
        "{wire:?}"
    );
}

#[test]
fn a_closed_draft_comes_back() {
    let mut screen = Screen::new();
    screen.tap("compose:open");
    screen.send(json!({"e": "compose_text", "text": "draft"}));
    screen.tap("compose:close");
    let view = screen.tap("compose:open");
    assert_eq!(view["compose"]["text"], "draft");
}

#[test]
fn the_header_swipe_and_the_map_change_the_pane() {
    let mut screen = Screen::new();
    let view = screen.swipe("header", -80.);
    assert_eq!(focused(&view), "t2");
    let view = screen.swipe("header", 80.);
    assert_eq!(focused(&view), "t1");
    assert_eq!(screen.tap("map")["map_open"], true);
    let view = screen.tap("pane:t2");
    assert_eq!(
        (focused(&view).as_str(), &view["map_open"]),
        ("t2", &json!(false))
    );
}

#[test]
fn search_finds_every_terminal_and_opens_it() {
    let mut screen = Screen::new();
    screen.tap("search:open");
    let view = screen.send(json!({"e": "query", "text": "csv"}));
    assert_eq!(view["search"]["hits"][0]["key"], "lab/t3");
    let view = screen.send(json!({"e": "query", "text": "zsh"}));
    assert!(
        view["search"]["hits"]
            .as_array()
            .is_some_and(|hits| !hits.is_empty()),
        "plain shells too"
    );
    assert_eq!(focused(&screen.tap("hit:lab/t3")), "lab/t3");
}

#[test]
fn the_key_bar_changes_and_resets() {
    let mut screen = Screen::new();
    let ids = |view: &Value| view["key_editor"]["keys"].as_array().map_or(0, Vec::len);
    let before = ids(&screen.tap("keys:edit"));
    let view = screen.tap("keys:remove:4");
    assert_eq!(ids(&view), before - 1);
    let view = screen.tap("keys:add:100");
    assert_eq!(ids(&view), before);
    assert_eq!(ids(&screen.tap("keys:reset")), before);
    screen.tap("keys:done");
    screen.tap("key:0");
    let view = screen.send(json!({"e": "type", "text": "c"}));
    assert_eq!(wire(&view), ["t1 ^C"]);
}

#[test]
fn a_new_terminal_is_a_tab_of_the_same_space() {
    let mut screen = Screen::new();
    let view = screen.tap("new-terminal");
    assert_eq!(view["header"]["tabs"].as_array().map(Vec::len), Some(2));
    assert_ne!(focused(&view), "t1");
}

#[test]
fn unknown_and_broken_events_change_nothing() {
    let mut screen = Screen::new();
    let before = screen.play.view();
    for event in [
        json!(null),
        json!({}),
        json!({"e": "tap"}),
        json!({"e": "tap", "id": "row:nobody"}),
        json!({"e": "pointer", "on": "row:t1", "phase": "move", "x": "NaN"}),
        json!({"e": "attach"}),
        json!({"e": "compose_text", "text": "x"}),
    ] {
        screen.send(event);
    }
    assert_eq!(screen.play.view(), before);
}

#[test]
fn codex_gets_a_key_between_the_paste_and_return() {
    let mut screen = Screen::new();
    screen.tap("row:t3");
    screen.tap("compose:open");
    screen.send(json!({"e": "compose_text", "text": "go on"}));
    screen.tap("compose:send");
    let sent = wire(&screen.wait(600));
    assert_eq!(sent, ["t3 ESC [200~go onESC [201~", "t3 ESC [C", "t3  CR"]);
}

#[test]
fn one_letter_answers_a_question_as_a_key() {
    let mut screen = Screen::new();
    screen.tap("compose:open");
    screen.send(json!({"e": "compose_text", "text": "2"}));
    screen.tap("compose:send");
    let sent = wire(&screen.wait(600));
    assert_eq!(sent.first().map(String::as_str), Some("t1 2"), "{sent:?}");
    assert!(!sent.iter().any(|line| line.contains("[200~")), "{sent:?}");
}
