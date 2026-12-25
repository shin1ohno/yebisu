use yebisu_scene_wire::{Button, ClientControl, ClientMessage, Mods, Phase, ResyncReason};

use super::{Item, MAX_PIECES, MAX_TEXT_JSON, MAX_WAITING_INPUT, Outbox, Uplink, pieces};
use crate::{Error, Fault, Result};

fn moved(x: f32) -> ClientControl {
    ClientControl::Move {
        win: 1,
        x,
        y: 2.0,
        button: None,
        mods: Mods::default(),
    }
}

fn scroll(dy: f32, phase: Phase) -> ClientControl {
    ClientControl::Scroll {
        win: 1,
        x: dy,
        y: 5.0,
        dx: 0.5,
        dy,
        phase,
        mods: Mods::default(),
    }
}

fn press(x: f32) -> ClientControl {
    ClientControl::Press {
        win: 1,
        x,
        y: 2.0,
        button: Button::Left,
        clicks: 1,
        mods: Mods::default(),
    }
}

/// What the writer gets, without waiting for more.
fn drain(outbox: &Outbox) -> Vec<Item> {
    std::iter::from_fn(|| outbox.lock().pop()).collect()
}

fn controls(items: Vec<Item>) -> Vec<ClientControl> {
    let control = |item| match item {
        Item::Control(control) => Some(control),
        _ => None,
    };
    items.into_iter().filter_map(control).collect()
}

fn push_all(outbox: &Outbox, all: impl IntoIterator<Item = ClientControl>) -> Result<()> {
    all.into_iter()
        .try_for_each(|control| outbox.push([control]))
}

#[test]
fn moves_merge_only_with_the_move_right_before() -> Result<()> {
    let outbox = Outbox::default();
    push_all(
        &outbox,
        [moved(1.0), moved(2.0), press(2.0), moved(3.0), moved(4.0)],
    )?;
    let held = ClientControl::Move {
        win: 1,
        x: 5.0,
        y: 2.0,
        button: Some(Button::Left),
        mods: Mods::default(),
    };
    let elsewhere = ClientControl::Move {
        win: 2,
        x: 6.0,
        y: 2.0,
        button: None,
        mods: Mods::default(),
    };
    push_all(&outbox, [held.clone(), elsewhere.clone()])?;
    let expected = [moved(2.0), press(2.0), moved(4.0), held, elsewhere];
    assert_eq!(controls(drain(&outbox)), expected);
    // Nothing is left to merge with.
    push_all(&outbox, [moved(7.0)])?;
    assert_eq!(controls(drain(&outbox)), [moved(7.0)]);
    Ok(())
}

#[test]
fn scroll_steps_add_up_within_their_phase() -> Result<()> {
    let outbox = Outbox::default();
    push_all(
        &outbox,
        [
            scroll(1.0, Phase::Began),
            scroll(2.0, Phase::Moved),
            scroll(4.0, Phase::Moved),
            scroll(8.0, Phase::Moved),
            scroll(16.0, Phase::Momentum),
            scroll(32.0, Phase::Momentum),
            scroll(0.0, Phase::Ended),
            scroll(0.0, Phase::Ended),
        ],
    )?;
    let steps: Vec<_> = controls(drain(&outbox))
        .into_iter()
        .filter_map(|control| match control {
            ClientControl::Scroll {
                x, dx, dy, phase, ..
            } => Some((x, dx, dy, phase)),
            _ => None,
        })
        .collect();
    let expected = [
        (1.0, 0.5, 1.0, Phase::Began),
        // Three steps, at the place of the last one.
        (8.0, 1.5, 14.0, Phase::Moved),
        (32.0, 1.0, 48.0, Phase::Momentum),
        (0.0, 0.5, 0.0, Phase::Ended),
        (0.0, 0.5, 0.0, Phase::Ended),
    ];
    assert_eq!(steps, expected);
    Ok(())
}

#[test]
fn a_sum_that_no_message_may_carry_stays_apart() -> Result<()> {
    let outbox = Outbox::default();
    let far = || scroll(40_000.0, Phase::Moved);
    push_all(&outbox, [far(), far()])?;
    let sent = controls(drain(&outbox));
    assert_eq!(sent, [far(), far()]);
    for control in sent {
        ClientMessage::Control(control).to_bytes(1)?;
    }
    Ok(())
}

#[test]
fn only_the_newest_resize_is_wanted() -> Result<()> {
    let size = |width| ClientControl::Resize {
        width,
        height: 80,
        scale: 2.0,
    };
    let outbox = Outbox::default();
    push_all(&outbox, [size(1), size(2), press(1.0), size(3)])?;
    assert_eq!(
        controls(drain(&outbox)),
        [size(2), press(1.0), size(3)],
        "a press keeps its place between two sizes"
    );
    Ok(())
}

#[test]
fn a_full_queue_ends_the_connection_and_says_so() -> Result<()> {
    let outbox = Outbox::default();
    push_all(&outbox, (0..MAX_WAITING_INPUT).map(|at| press(at as f32)))?;
    assert_eq!(outbox.over(), None);
    // Moves would merge with each other, but not with a press.
    assert!(matches!(outbox.push([moved(1.0)]), Err(Error::Full(_))));
    assert_eq!(outbox.over(), Some(Fault::Stuck));
    assert!(matches!(outbox.push([press(1.0)]), Err(Error::Offline)));
    assert_eq!(outbox.next(), None, "nothing is sent out of order");
    Ok(())
}

#[test]
fn a_flood_of_moves_takes_one_place() -> Result<()> {
    let outbox = Outbox::default();
    push_all(&outbox, (0..100_000).map(|at| moved((at % 1000) as f32)))?;
    assert_eq!(controls(drain(&outbox)), [moved(999.0)]);
    Ok(())
}

#[test]
fn acknowledgements_and_pings_pass_input_and_keep_the_newest() -> Result<()> {
    let outbox = Outbox::default();
    push_all(&outbox, [press(1.0)])?;
    outbox.ping(1);
    outbox.ping(2);
    outbox.acknowledge(1, 5);
    outbox.acknowledge(1, 4);
    outbox.acknowledge(1, 6);
    outbox.resync(2, ResyncReason::BadMessage);
    let expected = [
        Item::Resync {
            epoch: 2,
            reason: ResyncReason::BadMessage,
        },
        Item::Ack { epoch: 1, frame: 6 },
        Item::Ping(2),
        Item::Control(press(1.0)),
    ];
    assert_eq!(drain(&outbox), expected);
    // An older epoch comes too late; the same frame twice is said once.
    outbox.acknowledge(2, 1);
    outbox.acknowledge(1, 9);
    outbox.acknowledge(2, 1);
    assert_eq!(drain(&outbox), [Item::Ack { epoch: 2, frame: 1 }]);
    outbox.acknowledge(2, 1);
    assert_eq!(drain(&outbox), []);
    Ok(())
}

#[test]
fn the_first_reason_stays() {
    let outbox = Outbox::default();
    outbox.end(Fault::Silent);
    outbox.end(Fault::Lost);
    assert_eq!(outbox.over(), Some(Fault::Silent));
}

#[test]
fn what_the_wire_refuses_never_waits() {
    let uplink = Uplink::new(Default::default(), 1);
    assert!(matches!(
        uplink.send(moved(f32::NAN)),
        Err(Error::Wire(yebisu_scene_wire::Error::Range(_)))
    ));
    assert!(matches!(
        uplink.send(ClientControl::Ping { n: 1 }),
        Err(Error::Reserved)
    ));
    assert!(uplink.is_open());
    assert_eq!(drain(&uplink.outbox), []);
}

#[test]
fn a_long_text_goes_in_whole_in_pieces_or_not_at_all() -> Result<()> {
    // Every character here takes another number of bytes in JSON.
    let text = "a\"\u{1}\u{3042}\u{1f600}\n\\".repeat(20_000);
    let uplink = Uplink::new(Default::default(), 1);
    uplink.commit(3, &text)?;
    let mut joined = String::new();
    let mut count = 0;
    for control in controls(drain(&uplink.outbox)) {
        control.verify()?;
        let ClientControl::Commit { win: 3, text } = control else {
            panic!("not a commit");
        };
        joined += &text;
        count += 1;
    }
    assert!(count > 1);
    assert_eq!(joined, text);

    let most = "a".repeat(MAX_TEXT_JSON * MAX_PIECES);
    uplink.commit(3, &most)?;
    assert_eq!(drain(&uplink.outbox).len(), MAX_PIECES);
    let more = most + "a";
    assert!(matches!(uplink.commit(3, &more), Err(Error::TooLong(_))));
    assert_eq!(drain(&uplink.outbox), []);
    assert!(uplink.is_open(), "a paste does not end the connection");
    uplink.commit(3, "")?;
    assert_eq!(drain(&uplink.outbox), []);

    uplink.paste(3, &text)?;
    let parts = controls(drain(&uplink.outbox)).into_iter();
    let parts = parts.filter_map(|control| match control {
        ClientControl::Paste { win: 3, text } => Some(text),
        _ => None,
    });
    assert_eq!(parts.collect::<String>(), text);
    Ok(())
}

#[test]
fn pieces_fit_exactly() {
    let cut = |text: &'static str, max| pieces(text, max).collect::<Vec<_>>();
    assert_eq!(cut("abcdef", 3), ["abc", "def"]);
    assert_eq!(cut("abcdefg", 3), ["abc", "def", "g"]);
    assert_eq!(cut("\u{3042}\u{3042}", 5), ["\u{3042}", "\u{3042}"]);
    assert_eq!(cut("\n\n\n", 4), ["\n\n", "\n"]);
    assert_eq!(cut("\u{1}a", 6), ["\u{1}", "a"]);
}
