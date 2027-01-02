#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::{apns::DeviceToken, testing::private_dir};
use p256::ecdsa::SigningKey;
use std::{
    fs,
    os::unix::fs::{DirBuilderExt as _, PermissionsExt as _},
};

mod removal;

const T0: u64 = 1_700_000_000_000;
const YEAR_MS: u64 = 365 * 24 * 60 * 60 * 1_000;

fn public(seed: u8) -> PublicKey {
    let key = SigningKey::from_slice(&[seed; 32]).unwrap();
    PublicKey::from_point(key.verifying_key().to_sec1_point(false).as_bytes()).unwrap()
}

fn phone(seed: u8) -> NewDevice {
    NewDevice {
        name: format!("iPhone {seed}"),
        kind: DeviceKind::Phone,
        keys: DeviceKeys {
            everyday: public(seed),
            presence: Some(public(seed + 100)),
        },
        seal: public(seed + 50),
        enrolled_by: None,
        voucher: None,
    }
}

fn watch(seed: u8, by: DeviceId) -> NewDevice {
    let mut watch = phone(seed);
    watch.kind = DeviceKind::Watch;
    watch.keys.presence = None;
    watch.enrolled_by = Some(by);
    watch
}

fn tokens(alert: &str) -> PushTokens {
    PushTokens {
        environment: PushEnvironment::Development,
        alert: Some(DeviceToken::parse(alert).unwrap()),
        activity_start: None,
        activity: None,
    }
}

#[test]
fn a_store_reads_back_what_it_wrote_and_is_private() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    assert!(devices.list().is_empty());
    let first = devices.add(phone(1), T0).unwrap();
    let second = devices.add(watch(2, first), T0 + 1).unwrap();
    devices
        .set_push(&first, tokens(&"0a".repeat(32)), T0)
        .unwrap();
    devices.save().unwrap();
    let reloaded = Devices::load(state.path()).unwrap();
    assert_eq!(reloaded.list(), devices.list());
    assert_eq!(*reloaded.roster().borrow(), *devices.roster().borrow());
    assert_eq!(reloaded.push_devices().borrow()[0].device, first);
    assert!(reloaded.get(&second).is_some());
    let path = state.path().join("devices.json");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let files = fs::read_dir(state.path()).unwrap().count();
    assert_eq!(files, 1, "no temporary file is left");
}

/// Starting without the devices would look like a revocation of all of them.
#[test]
fn an_unreadable_store_is_an_error_not_an_empty_one() {
    let state = private_dir();
    let path = state.path().join("devices.json");
    for content in [
        "",
        "{",
        r#"{"v":2,"devices":[]}"#,
        r#"{"v":1,"devices":[{}]}"#,
    ] {
        fs::write(&path, content).unwrap();
        assert!(Devices::load(state.path()).is_err(), "{content}");
    }
    fs::write(&path, r#"{"v":1,"devices":[]}"#).unwrap();
    assert!(Devices::load(state.path()).is_ok());
}

/// A device that only receives pushes never calls. It stays, however long.
#[test]
fn a_quiet_device_is_never_forgotten() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let quiet = devices.add(phone(1), T0).unwrap();
    let busy = devices.add(phone(2), T0).unwrap();
    devices
        .set_push(&quiet, tokens(&"0a".repeat(32)), T0)
        .unwrap();
    for year in 1..=10 {
        assert!(devices.contact(&busy, T0 + year * YEAR_MS));
        devices.save().unwrap();
    }
    let reloaded = Devices::load(state.path()).unwrap();
    assert_eq!(reloaded.get(&quiet).unwrap().last_contact_ms, Some(T0));
    assert!(reloaded.roster().borrow().contains_key(&quiet));
    assert_eq!(reloaded.push_devices().borrow()[0].device, quiet);
}

#[test]
fn forgetting_is_complete_before_anything_is_written() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let phone_id = devices.add(phone(1), T0).unwrap();
    let watch_id = devices.add(watch(2, phone_id), T0).unwrap();
    let other = devices.add(phone(3), T0).unwrap();
    devices
        .set_push(&watch_id, tokens(&"0a".repeat(32)), T0)
        .unwrap();
    let (roster, push) = (devices.roster(), devices.push_devices());
    assert_eq!(devices.forget(&phone_id), [phone_id, watch_id]);
    assert_eq!(roster.borrow().keys().collect::<Vec<_>>(), [&other]);
    let told: Vec<_> = push.borrow().iter().map(|one| one.device).collect();
    assert_eq!(told, [other]);
    // What the device was just doing cannot bring it back.
    assert!(
        devices
            .set_push(&watch_id, tokens(&"0b".repeat(32)), T0)
            .is_err()
    );
    assert!(!devices.contact(&phone_id, T0 + YEAR_MS));
    assert!(devices.add(watch(2, phone_id), T0).is_err());
    devices.save().unwrap();
    assert_eq!(Devices::load(state.path()).unwrap().list().len(), 1);
    assert!(devices.forget(&phone_id).is_empty());
}

/// The disk is full: the device stays revoked here, and the next save that
/// works catches up.
#[test]
fn a_revocation_stands_when_it_cannot_be_written() {
    let state = private_dir();
    let dir = state.path().join("state");
    fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let devices = Devices::load(&dir).unwrap();
    let device = devices.add(phone(1), T0).unwrap();
    let away = state.path().join("away");
    fs::rename(&dir, &away).unwrap();
    assert_eq!(devices.forget(&device), [device]);
    assert!(devices.save().is_err());
    assert!(devices.roster().borrow().is_empty());
    assert!(devices.add(phone(2), T0).is_err(), "nor is one added");
    assert!(devices.list().is_empty());
    fs::rename(&away, &dir).unwrap();
    devices.save().unwrap();
    assert!(Devices::load(&dir).unwrap().list().is_empty());
}

#[test]
fn a_contact_is_written_once_a_minute() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let device = devices.add(phone(1), T0).unwrap();
    assert!(!devices.contact(&device, T0 + 59_999));
    assert!(devices.contact(&device, T0 + 60_000));
    assert!(!devices.contact(&device, T0 + 60_001));
    assert_eq!(
        devices.get(&device).unwrap().last_contact_ms,
        Some(T0 + 60_001)
    );
}

#[test]
fn a_device_pairing_again_keeps_its_identifier_and_its_watch() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let device = devices.add(phone(1), T0).unwrap();
    let watch_id = devices.add(watch(2, device), T0).unwrap();
    devices
        .set_push(&device, tokens(&"0a".repeat(32)), T0)
        .unwrap();
    let renewed = NewDevice {
        name: "New name".to_owned(),
        seal: public(60),
        ..phone(1)
    };
    assert_eq!(devices.add(renewed, T0 + 5).unwrap(), device);
    let stored = devices.get(&device).unwrap();
    assert_eq!(
        (stored.name.as_str(), stored.paired_ms),
        ("New name", T0 + 5)
    );
    assert_eq!(stored.push, None, "nothing is sealed to the new key yet");
    assert!(devices.get(&watch_id).is_some());
    assert_eq!(devices.list().len(), 2);
}

/// The push side restarts an activity before iOS ends it, so it must know how
/// old the running one is, whatever else the app registers meanwhile.
#[test]
fn an_activity_keeps_its_age_until_its_token_changes() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let device = devices.add(phone(1), T0).unwrap();
    let register = |activity: Option<&str>, now_ms| {
        let mut tokens = tokens(&"0a".repeat(32));
        tokens.activity = activity.map(|token| DeviceToken::parse(&token.repeat(32)).unwrap());
        devices.set_push(&device, tokens, now_ms).unwrap();
        let targets = devices.push_devices().borrow().clone();
        (
            targets[0].activity.as_ref().map(|running| running.since_ms),
            targets[0].registered_ms,
        )
    };
    assert_eq!(register(Some("01"), T0 + 1), (Some(T0 + 1), T0 + 1));
    assert_eq!(register(Some("01"), T0 + 2), (Some(T0 + 1), T0 + 2));
    assert_eq!(register(Some("02"), T0 + 3), (Some(T0 + 3), T0 + 3));
    assert_eq!(register(None, T0 + 4), (None, T0 + 4));
}

#[test]
fn there_is_room_for_a_fixed_number_of_devices() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    for seed in 1..=32 {
        devices.add(phone(seed), T0).unwrap();
    }
    assert!(devices.add(phone(33), T0).is_err());
    devices.add(phone(32), T0).unwrap();
    assert_eq!(devices.list().len(), MAX_DEVICES);
}

#[test]
fn a_token_never_shows_in_debug_output() {
    let token = "0a".repeat(32);
    assert!(!format!("{:?}", tokens(&token)).contains(&token));
}

/// The new pairing of a phone could not be recorded. It is as it was before,
/// with its keys, its notices and its watch.
#[test]
fn a_pairing_that_is_taken_back_leaves_the_earlier_one() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let first = devices.add(phone(1), T0).unwrap();
    devices.add(watch(2, first), T0).unwrap();
    let alert = "0a".repeat(32);
    devices.set_push(&first, tokens(&alert), T0).unwrap();
    let before = devices.list();
    let mut again = phone(1);
    again.name = "iPhone, scanned again".to_owned();
    again.keys.presence = Some(public(90));

    let (device, old) = devices.enter(again.clone(), T0 + 5).unwrap();
    assert_eq!(device, first);
    assert_ne!(devices.list(), before);
    devices.take_back(&device, old);
    assert_eq!(devices.list(), before);
    assert_eq!(devices.push_devices().borrow().len(), 1);

    // What the phone registered in between is newer than the old pairing.
    let (device, old) = devices.enter(again.clone(), T0 + 6).unwrap();
    let newer = "0b".repeat(32);
    devices.set_push(&device, tokens(&newer), T0 + 7).unwrap();
    devices.take_back(&device, old);
    let push = devices.get(&first).unwrap().push.unwrap();
    assert_eq!(push.tokens, tokens(&newer));

    // Revoked in between: taking the pairing back does not bring it back.
    let (device, old) = devices.enter(again, T0 + 8).unwrap();
    assert_eq!(devices.forget(&device).len(), 2);
    devices.take_back(&device, old);
    assert!(devices.list().is_empty() && devices.roster().borrow().is_empty());

    let (device, old) = devices.enter(phone(3), T0 + 9).unwrap();
    assert_eq!(old, None);
    devices.take_back(&device, old);
    assert!(devices.list().is_empty() && devices.roster().borrow().is_empty());
}
