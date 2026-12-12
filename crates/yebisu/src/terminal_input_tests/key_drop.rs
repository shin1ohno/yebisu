//! F1 of the ctrl-keys report: a control key that cannot reach the
//! terminal leaves why, as a static reason and diagnostics code.
use super::*;

fn key_drop_records(input: &TerminalInput, dropped: KeyDrop) -> Vec<String> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(8);
    let observation = crate::observation::Observation::injected(sender);
    input.report_key_drop(dropped, &observation);
    input.report_key_drop(dropped, &observation);
    receiver
        .try_iter()
        .map(|value| {
            format!(
                "{}:{}",
                value["kind"].as_str().unwrap_or("?"),
                value["reason"].as_str().unwrap_or("?")
            )
        })
        .collect()
}

/// D1, D2, D8: a fresh control key `key_down` cannot send records why. A
/// repeat, a key without Control and a key that leaves record nothing.
#[test]
fn a_control_key_that_cannot_reach_the_terminal_records_why() {
    let mut composing = marked();
    let enter = key("ctrl-enter", false);
    let sent = composing.key_down(&enter, false).is_some();
    assert_eq!(composing.key_drop(&enter, sent), Some(KeyDrop::Composing));
    assert_eq!(
        key_drop_records(&composing, KeyDrop::Composing),
        ["input-dropped:composing"]
    );
    assert_eq!(composing.key_drop(&key("ctrl-enter", true), false), None);
    assert_eq!(composing.key_drop(&key("a", false), false), None);

    let mut disconnected = live();
    disconnected.connected = false;
    let mut offline = TerminalInput::default();
    offline.sync(&disconnected, 1, None);
    let ctrl_d = key("ctrl-d", false);
    let sent = offline.key_down(&ctrl_d, false).is_some();
    assert_eq!(
        offline.key_drop(&ctrl_d, sent),
        Some(KeyDrop::NoDestination)
    );
    assert_eq!(
        key_drop_records(&offline, KeyDrop::NoDestination),
        ["input-dropped:not-connected"]
    );

    let ctrl_c = key("ctrl-c", false);
    let mut tapped = ready();
    tapped.hold_until_tap("This space was closed.");
    let sent = tapped.key_down(&ctrl_c, false).is_some();
    assert_eq!(tapped.key_drop(&ctrl_c, sent), Some(KeyDrop::HeldForTap));

    let mut small = ready();
    small.hold_for_size(true);
    let sent = small.key_down(&ctrl_c, false);
    assert_eq!(
        small.key_drop(&ctrl_c, sent.is_some()),
        Some(KeyDrop::SizeHold)
    );
    assert!(sent.is_some_and(|sent| !small.queue(sent)), "queued");

    let mut open = ready();
    let sent = open.key_down(&ctrl_c, false).is_some();
    assert_eq!(open.key_drop(&ctrl_c, sent), None);
}
