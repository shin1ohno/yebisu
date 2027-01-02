use super::*;
use crate::core::ask::parse_screen;

fn agent(pane: &str) -> AgentIdentity {
    AgentIdentity {
        host: "studio".into(),
        kind: HerdrKind::Herdr2,
        pane: pane.into(),
    }
}

fn ask(command: &str) -> Ask {
    let screen = format!("● Bash command\n  {command}\n❯ 1. Yes\n  2. No");
    let rows: Vec<String> = screen.lines().map(str::to_owned).collect();
    parse_screen(&rows, 80)
}

/// The names of the agents that begin to wait, `waiting` at `seconds`.
fn begins(
    alerts: &mut Alerts,
    (start, seconds): (Instant, f32),
    waiting: &[(&str, Option<&Ask>)],
) -> Vec<String> {
    let ids: Vec<_> = waiting.iter().map(|(pane, _)| agent(pane)).collect();
    let asking: Vec<_> = ids
        .iter()
        .zip(waiting)
        .map(|(id, (_, ask))| Asking { id, ask: *ask })
        .collect();
    let now = start + Duration::from_secs_f32(seconds);
    let fresh = alerts.begins(&asking, &["studio".into()], now);
    fresh.into_iter().map(|id| id.pane).collect()
}

#[test]
fn who_waits_at_the_start_does_not_call() {
    let (mut alerts, start) = (Alerts::default(), Instant::now());
    assert!(begins(&mut alerts, (start, 0.), &[("a", None)]).is_empty());
    let first = ask("cargo test");
    assert!(begins(&mut alerts, (start, 1.), &[("a", Some(&first))]).is_empty());
    let both = [("a", Some(&first)), ("b", None)];
    assert_eq!(begins(&mut alerts, (start, 2.), &both), ["b"]);
    assert!(begins(&mut alerts, (start, 3.), &both).is_empty());
}

#[test]
fn one_question_calls_once() {
    let (mut alerts, start) = (Alerts::default(), Instant::now());
    begins(&mut alerts, (start, 0.), &[]);
    let (first, second) = (ask("cargo test"), ask("cargo doc"));
    assert_eq!(begins(&mut alerts, (start, 1.), &[("a", None)]), ["a"]);
    assert!(begins(&mut alerts, (start, 1.2), &[("a", Some(&first))]).is_empty());
    // The status wavers: the same question comes back.
    assert!(begins(&mut alerts, (start, 2.), &[]).is_empty());
    assert!(begins(&mut alerts, (start, 3.), &[("a", None)]).is_empty());
    assert!(begins(&mut alerts, (start, 3.2), &[("a", Some(&first))]).is_empty());
    // Another one, without a status between them.
    assert_eq!(
        begins(&mut alerts, (start, 4.), &[("a", Some(&second))]),
        ["a"]
    );
    // The same words after work are a new question.
    assert!(begins(&mut alerts, (start, 5.), &[]).is_empty());
    assert_eq!(begins(&mut alerts, (start, 9.), &[("a", None)]), ["a"]);
    assert!(begins(&mut alerts, (start, 9.2), &[("a", Some(&second))]).is_empty());
}

#[test]
fn a_host_that_comes_back_repeats_nothing() {
    let (mut alerts, start) = (Alerts::default(), Instant::now());
    begins(&mut alerts, (start, 0.), &[]);
    let first = ask("cargo test");
    assert_eq!(
        begins(&mut alerts, (start, 1.), &[("a", Some(&first))]),
        ["a"]
    );
    // The link is lost for a minute: nobody is listed, no host is live.
    assert!(
        alerts
            .begins(&[], &[], start + Duration::from_secs(5))
            .is_empty()
    );
    let later = [("a", Some(&first)), ("b", None)];
    assert_eq!(begins(&mut alerts, (start, 60.), &later), ["b"]);
}

#[test]
fn several_at_once_are_one_sound() {
    let (mut alerts, start) = (Alerts::default(), Instant::now());
    assert!(alerts.sounds(start));
    assert!(!alerts.sounds(start + Duration::from_secs(1)));
    assert!(alerts.sounds(start + TOGETHER));
}

#[test]
fn the_flash_is_soft_short_and_only_where_the_question_stands() {
    let (mut alerts, start) = (Alerts::default(), Instant::now());
    alerts.flashes(vec![agent("a")], start);
    let at = |id: Option<&str>, millis| {
        let id = id.map(agent);
        alerts.brightness(id.as_ref(), start + Duration::from_millis(millis))
    };
    assert!(at(Some("a"), 0).is_some_and(|bright| bright < 0.01));
    assert!(at(Some("a"), 300).is_some_and(|bright| bright > BRIGHTEST - 0.01));
    assert_eq!(at(Some("b"), 300), None);
    assert!(at(None, 300).is_some());
    assert_eq!(at(Some("a"), 1200), None);
}
