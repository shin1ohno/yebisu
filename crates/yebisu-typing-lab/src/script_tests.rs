use super::*;

fn plan(steps: &str) -> Result<Vec<Action>> {
    let script: Script = serde_json::from_str(&format!(
        r#"{{"name":"n","program":"p","ready":"x","steps":{steps}}}"#
    ))?;
    Ok(script.plan(Path::new("/nowhere"))?.0)
}

#[test]
fn steps_become_keys_and_waits() {
    let actions = plan(
        r#"[{"type":"hi","every_ms":100},
            {"keys":["ctrl+a","x"],"every_ms":50},
            {"commit":["日本語の","文章"],"every_ms":900},
            {"paste":"a\nb","every_ms":0},
            {"wait_screen":"^\\$"},{"wait_quiet_ms":5},{"pause_ms":7},{"host_send":"note"}]"#,
    )
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        actions,
        [
            Action::Press(vec![(100_000, keys::text("h")), (100_000, keys::text("i"))]),
            Action::Press(vec![
                (
                    50_000,
                    keys::parse("ctrl+a").unwrap_or_else(|error| panic!("{error}"))
                ),
                (50_000, keys::text("x"))
            ]),
            Action::Press(vec![
                (900_000, keys::text("日本語の")),
                (900_000, keys::text("文章"))
            ]),
            Action::Press(vec![(0, ClientPaneInputEvent::Paste("a\nb".to_owned()))]),
            Action::WaitScreen("^\\$".to_owned()),
            Action::WaitQuiet(5),
            Action::Pause(7),
            Action::HostSend("note".to_owned()),
        ]
    );
}

#[test]
fn a_step_must_be_one_thing_and_have_a_rhythm() {
    for bad in [
        r#"[{}]"#,
        r#"[{"type":"a","keys":["b"],"every_ms":1}]"#,
        r#"[{"type":"a"}]"#,
        r#"[{"type":"a","every":1}]"#,
        r#"[{"sentence":1}]"#,
    ] {
        assert!(plan(bad).is_err(), "{bad}");
    }
}

#[test]
fn what_is_input_can_be_said_or_guessed() {
    let step = Step::default();
    let key = |name| keys::parse(name).unwrap_or_else(|error| panic!("{error}"));
    assert!(step.is_input(&key("up")) && !step.is_input(&key("enter")));
    let vim = Step {
        input: Some(true),
        ..Step::default()
    };
    assert!(vim.is_input(&key("enter")));
}
