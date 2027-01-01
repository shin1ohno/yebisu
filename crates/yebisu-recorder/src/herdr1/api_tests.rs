use super::*;
use crate::herdr1::fake_tests::{Fake, Pane};
use serde_json::{Value, json};

fn api() -> (Fake, Api) {
    let mut pane = Pane::new("w1:p1", "term_1");
    pane.print("hello");
    let fake = Fake::new(vec![pane]);
    let api = Api::new(fake.socket());
    (fake, api)
}

/// Asks everything the recorder can ask.
fn everything(api: &Api) {
    let id = "w1:p1";
    let all = || -> Result<()> {
        api.version()?;
        api.panes(api.ask_panes()?)?;
        api.agents(api.ask_agents()?)?;
        api.workspaces()?;
        api.view(id)?;
        api.program(id)?;
        api.revision(api.ask_revision(id, 0)?)?;
        api.text(api.ask_text(id, 0, 6, 40)?)?;
        api.has_column(id, 0, 3)?;
        api.screen(api.ask_screen(id, Source::Visible, 6)?, 6)?;
        api.screen(api.ask_screen(id, Source::Recent, 6)?, 6)?;
        Ok(())
    };
    all().unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn the_questions_only_read() {
    let (fake, api) = api();
    everything(&api);
    let world = fake.world();
    let mut methods: Vec<&str> = world
        .asked
        .iter()
        .filter_map(|question| question["method"].as_str())
        .collect();
    methods.sort_unstable();
    methods.dedup();
    assert_eq!(
        methods,
        [
            "agent.list",
            "pane.copy_motion",
            "pane.get",
            "pane.list",
            "pane.process_info",
            "pane.read",
            "pane.selection.read",
            "ping",
            "workspace.list",
        ]
    );
    // Plain text and more rows than the screen would type into an agent.
    let reads: Vec<&Value> = world
        .asked
        .iter()
        .filter(|question| question["method"] == "pane.read")
        .map(|question| &question["params"])
        .collect();
    assert_eq!(reads.len(), 2);
    for read in reads {
        assert_eq!(
            (&read["format"], &read["lines"]),
            (&json!("ansi"), &json!(6))
        );
    }
}

#[test]
fn questions_look_as_herdr_reads_them() {
    let (fake, api) = api();
    everything(&api);
    let world = fake.world();
    let find = |method: &str| {
        let question = world
            .asked
            .iter()
            .find(|question| question["method"] == method);
        question.cloned().unwrap_or(Value::Null)
    };
    assert_eq!(
        find("pane.selection.read"),
        json!({"id": "yebisu-recorder", "method": "pane.selection.read", "params": {
            "pane_id": "w1:p1", "anchor": {"row": 0, "col": 0}, "cursor": {"row": 5, "col": 39},
        }})
    );
    assert_eq!(
        find("pane.copy_motion")["params"],
        json!({"pane_id": "w1:p1", "cursor": {"row": 0, "col": 0}, "motion": "line_end"})
    );
    assert_eq!(find("pane.list")["params"], json!({}));
}

#[test]
fn refusals_have_their_meaning() {
    let (_fake, api) = api();
    assert!(matches!(api.view("w9:p9"), Err(Error::Gone)));
    assert!(matches!(api.has_column("w1:p1", 0, 40), Ok(false)));
    let far = api
        .ask_text("w1:p1", 0, 600, 40)
        .and_then(|reply| api.text(reply));
    assert!(matches!(far, Err(Error::OutOfRange)));
    assert!(matches!(api.program("w9:p9"), Err(Error::Gone)));
}

#[test]
fn an_impossible_size_is_refused() {
    let scroll = |rows, above| Scroll {
        offset_from_bottom: 0,
        max_offset_from_bottom: above,
        viewport_rows: rows,
    };
    assert!(View::try_from(scroll(0, 0)).is_err());
    assert!(View::try_from(scroll(100_000, 0)).is_err());
    assert!(View::try_from(scroll(40, u64::MAX)).is_err());
    assert!(View::try_from(scroll(40, 9_000)).is_ok());
}

#[test]
fn the_history_read_at_once_is_bounded() {
    assert_eq!(Api::reach(9_000, 119), 0);
    let rows = 1_000_000 - Api::reach(1_000_000, 119);
    assert_eq!(rows, MAX_ROWS);
    let rows = 1_000_000 - Api::reach(1_000_000, 4_000);
    assert!(rows * 4_000 * 4 <= MAX_TEXT as u64);
}

#[test]
fn waiting_counts_for_no_more_than_work() {
    let (fake, api) = api();
    fake.world().before = Some(Box::new(|_, _| {
        std::thread::sleep(Duration::from_millis(30))
    }));
    api.view("w1:p1").unwrap_or_else(|e| panic!("{e}"));
    let (asked, work) = api.cost();
    assert_eq!(asked, 1);
    assert!(work < Duration::from_millis(2), "{work:?}");
}
