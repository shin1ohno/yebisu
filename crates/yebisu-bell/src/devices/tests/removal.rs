//! Removals: what the disk remembers of them, whatever part of it failed.

use super::*;
use std::collections::HashMap;

fn standing(device: DeviceId, standing: Standing) -> HashMap<DeviceId, Standing> {
    HashMap::from([(device, standing)])
}

/// A directory in its place cannot be replaced by a file.
fn block(state: &Path) {
    fs::rename(state.join(FILE), state.join("aside")).unwrap();
    fs::create_dir_all(state.join(FILE).join("full")).unwrap();
}

fn free(state: &Path) {
    fs::remove_dir_all(state.join(FILE)).unwrap();
    fs::rename(state.join("aside"), state.join(FILE)).unwrap();
}

#[test]
fn a_removal_is_finished_when_the_store_and_the_record_have_it() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let phone_id = devices.add(phone(1), T0).unwrap();
    let watch_id = devices.add(watch(2, phone_id), T0).unwrap();
    assert!(devices.unfinished().is_empty());
    block(state.path());
    assert_eq!(devices.forget(&phone_id), [phone_id, watch_id]);
    assert!(devices.save().is_err());
    let open = devices.unfinished();
    assert_eq!(open.len(), 2);
    assert!(open.iter().all(|one| !one.lasts), "{open:?}");
    assert_eq!(open[0].name, "iPhone 1");

    // The record had room for its lines. That is enough for the next start.
    assert_eq!(devices.unnoted(), [phone_id, watch_id]);
    devices.noted(&[phone_id, watch_id]);
    assert!(devices.unfinished().iter().all(|one| one.lasts));
    assert!(devices.is_behind());
    free(state.path());
    devices.save().unwrap();
    assert!(devices.unfinished().is_empty() && !devices.is_behind());
}

/// The store could not be written, or it comes from a backup. The record knows
/// better, and what it knows for some weeks is kept for good.
#[test]
fn a_start_leaves_out_who_was_removed_by_the_word_of_the_record() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let lost = devices.add(phone(1), T0).unwrap();
    devices.add(watch(2, lost), T0).unwrap();
    let kept = devices.add(phone(3), T0).unwrap();
    let backup = fs::read(state.path().join(FILE)).unwrap();
    drop(devices);

    let record = standing(lost, Standing::Revoked);
    let devices = Devices::load_with(state.path(), &record).unwrap();
    let there: Vec<_> = devices.list().iter().map(|one| one.device).collect();
    assert_eq!(there, [kept], "the watch goes with its phone");
    assert_eq!(devices.roster().borrow().len(), 1);
    assert_eq!(devices.left_out(), ["iPhone 1", "iPhone 2"]);
    assert_eq!(devices.unfinished().len(), 2, "the file still lists them");
    assert!(devices.unnoted().is_empty());
    devices.save().unwrap();
    assert!(devices.unfinished().is_empty());
    assert!(devices.removed().contains(&lost));

    // The same backup again, months later: the record is not read that far back.
    fs::write(state.path().join(FILE), backup).unwrap();
    let devices = Devices::load(state.path()).unwrap();
    assert_eq!(devices.list().len(), 1);
    assert_eq!(devices.left_out().len(), 2);
}

/// The program was stopped between the store and the record.
#[test]
fn a_line_that_the_record_lacks_is_owed_by_the_next_run() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let device = devices.add(phone(1), T0).unwrap();
    assert_eq!(devices.forget(&device), [device]);
    devices.save().unwrap();
    drop(devices);
    let record = standing(device, Standing::Paired);
    let devices = Devices::load_with(state.path(), &record).unwrap();
    assert_eq!(devices.unnoted(), [device]);
    assert!(devices.unfinished()[0].lasts);
    devices.noted(&[device]);
    assert!(devices.unfinished().is_empty());
}

/// The phone enrols a watch at the moment at which it is removed.
#[test]
fn no_watch_of_a_removed_phone_stays_in_the_store() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    let phone_id = devices.add(phone(1), T0).unwrap();
    assert_eq!(devices.forget(&phone_id), [phone_id]);
    devices.save().unwrap();
    assert!(devices.add(watch(2, phone_id), T0).is_err());
    let stored = |devices: Vec<Device>| {
        let content = serde_json::to_vec(&Stored { v: 1, devices }).unwrap();
        fs::write(state.path().join(FILE), content).unwrap();
    };
    assert!(Devices::load(state.path()).unwrap().list().is_empty());

    // Whatever wrote one there, it is no device without its phone.
    let mut orphan = Vec::new();
    enter(&mut orphan, &watch(2, phone_id), identifier(9), T0);
    stored(orphan);
    let devices = Devices::load(state.path()).unwrap();
    assert!(devices.list().is_empty());
    assert_eq!(devices.left_out(), ["iPhone 2"]);
}

const fn identifier(seed: u8) -> DeviceId {
    DeviceId::from_bytes([seed; 16])
}

/// Many enrolments while the phone is removed, in every order of the two.
#[test]
fn enrolments_that_race_with_the_removal_leave_nothing() {
    let state = private_dir();
    let devices = Devices::load(state.path()).unwrap();
    for round in 0..40u64 {
        let phone_id = devices.add(phone(1), T0).unwrap();
        std::thread::scope(|scope| {
            for seed in 2..6 {
                let devices = &devices;
                scope.spawn(move || devices.add(watch(seed, phone_id), T0));
            }
            std::thread::sleep(std::time::Duration::from_micros(round * 150));
            assert!(!devices.forget(&phone_id).is_empty());
            devices.save().unwrap();
        });
        assert!(devices.list().is_empty());
        let stored: Stored =
            serde_json::from_slice(&fs::read(state.path().join(FILE)).unwrap()).unwrap();
        assert!(stored.devices.is_empty(), "round {round}");
    }
}
