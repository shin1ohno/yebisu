//! Receipts: signed as sent, bounded, and with an honest clock.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use support::{Device, Random, host, question};
use yebisu_bell_core::{
    Error,
    id::{HostId, PushId},
    receipt::{ClockSample, MAX_BATCH, MAX_RECEIPTS, Receipt, ReceiptBatch, batch, signed_bytes},
    record::{Event, Line, Seen},
};

const CLOCK: ClockSample = ClockSample {
    sent_ms: 1_000_000,
    hub_ms: 1_004_020,
    round_trip_ms: 41,
};

fn receipt(number: u8) -> Receipt {
    Receipt {
        push: PushId::from_bytes([number; 16]),
        question: Some(question(number)),
        event: Seen::Received,
        at_ms: 1_000_000 + u64::from(number),
        opened: true,
        surface: "phone".to_owned(),
    }
}

fn sent(receipts: &[Receipt]) -> (Device, Vec<u8>) {
    let phone = Device::new("phone", true);
    let json = batch(&host(), phone.id, receipts, CLOCK, &phone.everyday).unwrap();
    (phone, json)
}

#[test]
fn a_batch_becomes_lines_in_the_order_of_the_device() {
    let unopened = Receipt {
        question: None,
        opened: false,
        event: Seen::Cleared,
        ..receipt(2)
    };
    let (phone, json) = sent(&[receipt(3), unopened, receipt(1)]);
    let batch = ReceiptBatch::from_json(&json).unwrap();
    assert_eq!(batch.device, phone.id);
    let events = batch.accept(&host(), &phone.keys).unwrap();
    let line = |number: u8, question, seen, opened| Event::Receipt {
        push: PushId::from_bytes([number; 16]),
        question,
        device: phone.id,
        seen,
        device_ms: 1_000_000 + u64::from(number),
        // The hub answered 1,004,020 at about 1,000,020 of the device's clock.
        offset_ms: 4_000,
        error_ms: 21,
        opened,
        surface: "phone".to_owned(),
    };
    assert_eq!(
        events,
        [
            line(3, Some(question(3)), Seen::Received, true),
            line(2, None, Seen::Cleared, false),
            line(1, Some(question(1)), Seen::Received, true),
        ]
    );
}

#[test]
fn a_line_of_the_record_reads_back() {
    let (phone, json) = sent(&[receipt(1)]);
    let mut events = ReceiptBatch::from_json(&json)
        .unwrap()
        .accept(&host(), &phone.keys)
        .unwrap();
    let line = Line {
        seq: 1,
        at_ms: 2,
        mono_ms: 3,
        epoch: yebisu_bell_core::id::Epoch::from_bytes([1; 16]),
        event: events.remove(0),
    };
    let json = serde_json::to_string(&line).unwrap();
    assert!(json.contains(r#""event":"receipt""#) && json.contains(r#""offset_ms":4000"#));
    assert_eq!(serde_json::from_str::<Line>(&json).unwrap(), line);
}

#[test]
fn only_this_device_at_this_hub_with_these_bytes() {
    let (phone, json) = sent(&[receipt(1), receipt(2)]);
    let text = String::from_utf8(json).unwrap();
    let accept = |text: &str, hub: &HostId, device: &Device| {
        ReceiptBatch::from_json(text.as_bytes())?.accept(hub, &device.keys)
    };
    accept(&text, &host(), &phone).unwrap();
    let refused = Err(Error::Signature);
    assert_eq!(accept(&text, &HostId::from_bytes([1; 32]), &phone), refused);
    assert_eq!(
        accept(&text, &host(), &Device::new("tablet", true)),
        refused
    );

    let other = Device::new("tablet", true).id.to_string();
    for edited in [
        text.replace("1000001", "1000002"),
        text.replace("\"received\"", "\"shown\""),
        text.replace(&phone.id.to_string(), &other),
        // The same receipts, written with a space more.
        text.replacen("[{", "[ {", 1),
        text.replacen("},{", "}, {", 1),
    ] {
        assert_ne!(edited, text);
        assert_eq!(accept(&edited, &host(), &phone), refused, "{edited}");
    }
}

/// Swift may write its JSON with other spaces and another order of keys.
#[test]
fn the_bytes_as_sent_are_what_is_signed() {
    let phone = Device::new("phone", true);
    let push = PushId::from_bytes([1; 16]);
    let raw = format!(
        "[ {{\"surface\" : \"watch\",\n \"opened\":true, \"at_ms\":5,\"event\":\"pressed\",\"push\":\"{push}\", \"later\":[1]}} ]"
    );
    let content = yebisu_bell_core::framed::sha256(raw.as_bytes());
    let signature =
        yebisu_bell_core::trust::sign(&phone.everyday, &signed_bytes(&host(), &phone.id, &content));
    let json = format!(
        "{{\"signature\":\"{signature}\", \"receipts\" :  {raw} , \"clock\":{{\"sent_ms\":1,\"hub_ms\":1,\"round_trip_ms\":0}},\"device\":\"{}\",\"v\":1,\"more\":null}}",
        phone.id
    );
    let batch = ReceiptBatch::from_json(json.as_bytes()).unwrap();
    let events = batch.accept(&host(), &phone.keys).unwrap();
    assert!(matches!(
        &events[..],
        [Event::Receipt {
            question: None,
            seen: Seen::Pressed,
            device_ms: 5,
            offset_ms: 0,
            ..
        }]
    ));
}

#[test]
fn a_batch_has_its_limits() {
    let most: Vec<Receipt> = (0..=255).map(receipt).collect();
    let (phone, json) = sent(&most);
    assert_eq!(most.len(), MAX_RECEIPTS);
    assert!(json.len() < MAX_BATCH, "{} bytes", json.len());
    let batch = ReceiptBatch::from_json(&json).unwrap();
    assert_eq!(batch.accept(&host(), &phone.keys).unwrap().len(), 256);

    let more = [&most[..], &[receipt(0)]].concat();
    let refused = Err(Error::Size("receipts"));
    assert_eq!(ReceiptBatch::from_json(&sent(&more).1), refused);
    let mut spaces = json.clone();
    spaces.resize(MAX_BATCH + 1, b' ');
    assert_eq!(ReceiptBatch::from_json(&spaces), refused);
    spaces.truncate(MAX_BATCH);
    ReceiptBatch::from_json(&spaces).unwrap();
    // No receipts at all is a way to say hello, not an error.
    let (phone, json) = sent(&[]);
    let batch = ReceiptBatch::from_json(&json).unwrap();
    assert_eq!(batch.accept(&host(), &phone.keys), Ok(Vec::new()));
}

#[test]
fn malformed_batches_are_refused_before_the_signature_is_read() {
    let (_, json) = sent(&[receipt(1)]);
    let edit = |path: &[&str], value: Value| {
        let mut batch: Value = serde_json::from_slice(&json).unwrap();
        let mut place = &mut batch;
        for key in path {
            place = match key.parse::<usize>() {
                Ok(index) => &mut place[index],
                Err(_) => &mut place[*key],
            };
        }
        *place = value;
        ReceiptBatch::from_json(&serde_json::to_vec(&batch).unwrap())
    };
    assert_eq!(edit(&["v"], json!(2)), Err(Error::Version));
    assert_eq!(edit(&["receipts"], json!({})), Err(Error::Json));
    assert_eq!(edit(&["receipts"], json!([1])), Err(Error::Json));
    assert_eq!(edit(&["device"], json!("00")), Err(Error::Json));
    assert_eq!(
        edit(&["receipts", "0", "push"], json!("00")),
        Err(Error::Json)
    );
    assert_eq!(
        edit(&["receipts", "0", "event"], json!("read")),
        Err(Error::Json)
    );
    assert_eq!(
        edit(&["receipts", "0", "at_ms"], json!(-1)),
        Err(Error::Json)
    );
    // The surface goes to the record, so it can only be a word.
    for text in ["", "Bash: rm -rf ~", "phone\n", &"a".repeat(17)] {
        assert_eq!(
            edit(&["receipts", "0", "surface"], json!(text)),
            Err(Error::Shape("surface"))
        );
    }
    assert_eq!(
        edit(&["clock", "hub_ms"], json!(u64::MAX)),
        Err(Error::Size("clock"))
    );
    assert_eq!(ReceiptBatch::from_json(b""), Err(Error::Json));
    // Two arrays under one name: one could be signed and the other read.
    let text = String::from_utf8(json).unwrap();
    let double = text.replacen('{', r#"{"receipts":[],"#, 1);
    assert_eq!(ReceiptBatch::from_json(double.as_bytes()), Err(Error::Json));
}

#[test]
fn a_clock_ahead_gives_a_negative_offset() {
    let sample = |sent_ms, hub_ms, round_trip_ms| ClockSample {
        sent_ms,
        hub_ms,
        round_trip_ms,
    };
    assert_eq!(sample(5_000, 1_000, 0).offset_ms(), Ok(-4_000));
    assert_eq!(sample(0, 0, 0).offset_ms(), Ok(0));
    assert_eq!(
        sample(u64::MAX, 0, 0).offset_ms(),
        Err(Error::Size("clock"))
    );
    assert_eq!(
        sample(0, u64::MAX, u64::MAX).offset_ms(),
        Err(Error::Size("clock"))
    );
    assert_eq!(sample(0, 0, 3).error_ms(), 2);
    assert_eq!(sample(0, 0, u64::MAX).error_ms(), 1 << 63);
}

/// Whatever the network does within one round trip, the true time is within
/// the error of the converted one.
#[test]
fn the_error_covers_the_true_offset() {
    let mut random = Random::new(17);
    for _ in 0..10_000 {
        let truth = random.below(200_000) as i64 - 100_000;
        let sent_ms = 10_000_000 + random.below(1_000_000) as u64;
        let there = random.below(5_000) as u64;
        let back = random.below(5_000) as u64;
        let hub_ms = (sent_ms + there).checked_add_signed(truth).unwrap();
        let sample = ClockSample {
            sent_ms,
            hub_ms,
            round_trip_ms: there + back,
        };
        let wrong = sample.offset_ms().unwrap().abs_diff(truth);
        assert!(wrong <= sample.error_ms(), "{sample:?} {truth}");
    }
}
