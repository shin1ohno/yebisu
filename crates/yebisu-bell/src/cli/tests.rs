#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Moment, local, print, remote, removal};
use crate::{
    control::{Checked, Halfway, Revoked},
    devices::{DeviceKind, Unfinished},
    serve::{
        Answered, DeviceStatus, PushKey, Reach, Refused, Status, Told, Trace, UnreadableServer,
    },
};
use yebisu_bell_core::{
    fleet::Counts,
    id::{DeviceId, HostId, QuestionId},
    record::PushStatus,
};

fn moment(year: u16, month: u8, day: u8, hour: u8, minute: u8) -> Moment {
    Moment {
        year,
        month,
        day,
        hour,
        minute,
    }
}

#[test]
fn a_moment_is_read_on_this_hosts_clock() {
    const DAY: u64 = 86_400_000;
    for (at, east, expected) in [
        (moment(1970, 1, 1, 0, 0), 0, 0),
        (moment(1970, 1, 2, 9, 0), 540, DAY),
        // The day after a leap day, and the last day of a leap year.
        (moment(2024, 3, 1, 0, 0), 0, 1_709_251_200_000),
        (moment(2024, 12, 31, 23, 59), 0, 1_735_689_540_000),
        (moment(2026, 12, 25, 9, 0), 540, 1_798_156_800_000),
        (moment(2026, 12, 24, 19, 0), -300, 1_798_156_800_000),
        // Before 1970 there is nothing to report.
        (moment(1970, 1, 1, 0, 0), 540, 0),
    ] {
        assert_eq!(local::wall_ms(at, east), expected, "{at:?} {east}");
    }
}

#[test]
fn the_offset_that_date_prints_is_understood() {
    for (text, expected) in [
        ("+0000", Some(0)),
        ("+0900", Some(540)),
        ("-0330", Some(-210)),
        ("+0545", Some(345)),
        ("0900", None),
        ("+9", None),
        ("+09xx", None),
        ("+09000", None),
        ("", None),
    ] {
        assert_eq!(local::offset(text), expected, "{text}");
    }
}

fn device(number: u8, name: &str, push: Reach) -> DeviceStatus {
    DeviceStatus {
        device: DeviceId::from_bytes([number; 16]),
        name: name.to_owned(),
        kind: DeviceKind::Phone,
        paired_ms: 1,
        last_contact_ms: None,
        push,
    }
}

#[test]
fn a_device_is_found_only_when_there_is_no_doubt() {
    let devices = [
        device(0xaa, "iPhone", Reach::Ok),
        device(0xbb, "iPhone", Reach::Ok),
        device(0xcc, "iPad", Reach::Ok),
    ];
    let names = || devices.iter().map(|known| (known.device, &*known.name));
    let find = |wanted: &str| remote::find(names(), wanted).ok();
    assert_eq!(find("iPad"), Some(devices[2].device));
    assert_eq!(find(&"bb".repeat(16)), Some(devices[1].device));
    assert_eq!(find(&"BB".repeat(16)), Some(devices[1].device));
    // Two have the name; and neither a part nor a stranger's number counts.
    for wanted in ["iPhone", "iPa", "bbbb", &"dd".repeat(16), ""] {
        assert_eq!(find(wanted), None, "{wanted}");
    }
}

fn status() -> Status {
    Status {
        v: 1,
        running: true,
        version: "0.1.1".to_owned(),
        name: "pro-dev".to_owned(),
        host: HostId::from_bytes([7; 32]),
        trial: false,
        started_ms: 0,
        now_ms: 3 * 3_600_000,
        addresses: vec!["https://10.0.0.1:7444".to_owned()],
        without_effect: Vec::new(),
        record_failing: false,
        disk_low: false,
        without_room: 0,
        unreadable: Vec::new(),
        push_key: PushKey::Loaded {
            topic: "com.example.phone".to_owned(),
            environment: "production".to_owned(),
        },
        push_refused: None,
        devices: vec![device(1, "iPhone", Reach::Ok)],
        unfinished: Vec::new(),
        left_out: Vec::new(),
        open: 1,
        agents: Counts::default(),
        links: Vec::new(),
        hub: None,
        unaccepted: Vec::new(),
        to_check: Vec::new(),
    }
}

/// A removal that only memory knows is the worst that `status` can hide.
#[test]
fn a_removal_that_is_not_on_disk_is_named() {
    let unfinished = |lasts| Unfinished {
        device: DeviceId::from_bytes([1; 16]),
        name: "iPhone 1".to_owned(),
        lasts,
    };
    let mut status = status();
    status.unfinished = vec![unfinished(false)];
    assert!(!status.healthy());
    let text = print::status(&status, None);
    assert!(text.contains("iPhone 1") && text.contains("UNTIL THE NEXT RESTART ONLY"));
    status.unfinished = vec![unfinished(true)];
    assert!(!status.healthy());
    assert!(!print::status(&status, None).contains("UNTIL THE NEXT"));
    status.unfinished.clear();
    status.left_out = vec!["iPad".to_owned()];
    assert!(status.healthy());
    assert!(print::status(&status, None).contains("LEFT OUT       iPad"));
}

/// What was sent is not undone, and the command must not sound as if it were.
#[test]
fn the_words_of_a_removal_promise_what_is_true() {
    let phone = DeviceId::from_bytes([1; 16]);
    let mut done = Revoked {
        devices: vec![phone],
        ..Revoked::default()
    };
    let said = removal::revoked(&done, Some(DeviceKind::Phone));
    assert!(said.contains("What it already received stays on it"));
    assert!(!said.contains("Watch app") && !said.contains("read anything"));
    let said = removal::revoked(&done, Some(DeviceKind::Watch));
    assert!(said.contains("unpair the watch in Apple's Watch app"));
    done.devices.push(DeviceId::from_bytes([2; 16]));
    for (lasts, loud) in [(true, false), (false, true)] {
        done.unfinished = Some(Halfway {
            lasts,
            why: "No space left on device".to_owned(),
        });
        let said = removal::revoked(&done, Some(DeviceKind::Phone));
        assert_eq!(said.contains("UNTIL THE NEXT RESTART ONLY"), loud, "{said}");
        assert!(said.contains("No space left") && said.contains("1 watch(es)"));
    }
    assert!(!removal::revoked(&done, None).contains("NOT OVER"));
    done.busy = true;
    let said = removal::revoked(&done, None);
    assert!(said.contains("NOT OVER on this host") && said.contains("look at the agents"));
    done.restarted = true;
    let said = removal::revoked(&done, None);
    assert!(said.contains("NOT OVER on this host") && said.contains("was started less than"));
}

/// What keeps a question from the owner stands out, whatever else is fine.
#[test]
fn the_status_says_loudly_what_keeps_questions_away() {
    let well = status();
    assert!(well.healthy());
    let text = print::status(&well, None);
    assert!(text.contains("started 3 h ago") && text.contains("https://10.0.0.1:7444"));
    assert!(!text.contains("NO") && !text.contains("CANNOT") && !text.contains("TRIAL"));

    let mut ill = status();
    ill.record_failing = true;
    assert!(!ill.healthy());
    assert!(print::status(&ill, None).contains("CANNOT BE WRITTEN"));
    let mut low = status();
    (low.disk_low, low.without_room) = (true, 3);
    let text = print::status(&low, None);
    assert!(text.contains("DISK IS FULL") && text.contains("NOT SHOWN      3"));
    let mut ill = status();
    ill.unreadable = vec![UnreadableServer {
        session: "default".to_owned(),
        since_ms: 3_600_000,
        why: "the terminal server refused: invalid_request".to_owned(),
    }];
    assert!(!ill.healthy());
    let text = print::status(&ill, None);
    assert!(text.contains("CANNOT READ the server \"default\" since 2 h ago"));
    let mut ill = status();
    ill.push_key = PushKey::Missing;
    assert!(!ill.healthy());
    assert!(print::status(&ill, None).contains("a closed app hears nothing"));
    let mut ill = status();
    ill.push_refused = Some(Refused {
        reason: Some("InvalidProviderToken".to_owned()),
        at_ms: 3 * 3_600_000 - 90_000,
    });
    assert!(print::status(&ill, None).contains("REFUSED a push 90 s ago: InvalidProviderToken"));
    let mut ill = status();
    ill.without_effect = vec!["screen_channel".to_owned()];
    for text in [print::status(&ill, None), print::started(&ill)] {
        assert!(text.contains("screen_channel HAS NO EFFECT"), "{text}");
    }
    let mut trial = status();
    trial.trial = true;
    assert!(print::status(&trial, None).starts_with("TRIAL RUN"));
    assert!(print::started(&trial).contains("TRIAL RUN"));
    for reach in [Reach::NoToken, Reach::TokenGone, Reach::WrongEnvironment] {
        assert!(print::devices(&[device(1, "x", reach)]).contains("NO NOTICES"));
    }
}

#[test]
fn the_test_question_ends_with_the_times_of_every_device() {
    let trace = |device: &str| Trace {
        device: device.to_owned(),
        ..Trace::default()
    };
    let told = Told {
        hub: None,
        question: QuestionId::from_bytes([1; 16]),
        answered: Some(Answered {
            device: DeviceId::from_bytes([1; 16]),
            choice: "allow".to_owned(),
            after_ms: 6_340,
        }),
        devices: vec![
            Trace {
                apple: Some(PushStatus::Accepted),
                apple_after_ms: Some(210),
                arrived_after_ms: Some(1_120),
                ..trace("iPhone")
            },
            Trace {
                apple: Some(PushStatus::Gone),
                reason: Some("no_token".to_owned()),
                apple_after_ms: Some(3),
                ..trace("iPad")
            },
        ],
    };
    assert_eq!(
        print::told(&told),
        "Answered \"allow\" after 6.3 s.\n\
         iPhone: Apple took it after 0.2 s; arrived after 1.1 s\n\
         iPad: not sent (no_token); no word from the device yet that it arrived\n"
    );
    let nobody = Told {
        answered: None,
        devices: Vec::new(),
        ..told
    };
    let text = print::told(&nobody);
    assert!(text.contains("Nobody answered") && text.contains("none is paired"));
}

#[test]
fn a_refused_key_names_apples_word() {
    let checked = |accepted, reason: &str| Checked {
        accepted,
        status: PushStatus::Rejected,
        reason: Some(reason.to_owned()),
        topic: "com.example.phone".to_owned(),
        environment: "production".to_owned(),
    };
    let good = print::checked(&checked(true, "BadDeviceToken"));
    assert!(good.starts_with("Apple accepts") && !good.contains("BadDeviceToken"));
    let bad = print::checked(&checked(false, "InvalidProviderToken"));
    assert!(bad.contains("did not accept") && bad.contains("InvalidProviderToken"));
}
