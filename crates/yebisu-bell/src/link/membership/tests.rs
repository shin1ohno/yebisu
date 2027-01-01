use super::*;
use crate::{devices::Endorsement, testing::private_dir};
use p256::ecdsa::SigningKey;
use serde_json::{Value, json};
use yebisu_bell_core::{
    endorse::endorse_bytes,
    trust::{PublicKey, sign},
};

const HUB: [u8; 32] = [0xab; 32];

fn key(seed: u8) -> SigningKey {
    SigningKey::from_slice(&[seed; 32]).unwrap()
}

fn public(seed: u8) -> PublicKey {
    PublicKey::from_point(key(seed).verifying_key().to_sec1_point(false).as_bytes()).unwrap()
}

fn phone(seed: u8) -> Listed {
    Listed {
        device: DeviceId::from_bytes([seed; 16]),
        name: format!("phone {seed}"),
        kind: DeviceKind::Phone,
        keys: DeviceKeys {
            everyday: public(seed),
            presence: Some(public(seed + 100)),
        },
        seal: public(seed + 200),
        enrolled_by: None,
        voucher: None,
        endorsements: Vec::new(),
    }
}

fn endorsed(mut new: Listed, by: u8) -> Listed {
    let hub = HostId::from_bytes(HUB);
    let signed = endorse_bytes(&hub, &new.device, &new.keys, &new.seal);
    new.endorsements.push(Endorsement {
        by: phone(by).device,
        signature: sign(&key(by + 100), &signed),
    });
    new
}

/// A satellite whose `link.json` says that it trusts phone 1, and `more`.
fn loaded(more: Value) -> (tempfile::TempDir, Membership) {
    let folder = private_dir();
    let state = StateDir::open(folder.path()).unwrap();
    let one = phone(1);
    let mut file = json!({
        "v": 1, "hub": HostId::from_bytes(HUB), "hub_name": "hub", "fingerprint": vec![0; 32],
        "addresses": [], "first": [], "joined_ms": 1, "lines_sent": 0, "awaits_first": false,
        "trusted": [{ "device": one.device, "keys": one.keys }], "gone": [],
    });
    let more = more.as_object().unwrap().clone();
    file.as_object_mut().unwrap().extend(more);
    state
        .write_private(FILE, file.to_string().as_bytes())
        .unwrap();
    let membership = Membership::load(&state, "mini").unwrap();
    (folder, membership)
}

fn says(membership: &Membership, devices: Vec<Listed>) -> News {
    membership.known(Known {
        name: "hub".to_owned(),
        called: None,
        addresses: Vec::new(),
        devices,
        number: None,
        removed: Vec::new(),
    })
}

#[test]
fn a_file_of_the_build_before_this_one_can_be_read() {
    let (_folder, membership) = loaded(json!({ "vouched": ["AAAA"] }));
    let news = says(&membership, vec![phone(1), endorsed(phone(2), 1)]);
    assert_eq!(news.accepted.len(), 1);
    assert_eq!(news.accepted[0].by, Some(phone(1).device));
    assert_eq!(membership.roster().borrow().len(), 2);
    // Nothing is new the second time.
    let again = says(&membership, vec![phone(1), endorsed(phone(2), 1)]);
    assert_eq!(again, News::default());
}

/// A host that was away never trusted the device, so it has nothing of its own to
/// remember. The hub tells it, and is not believed any more when it takes that
/// back, as it does after a backup.
#[test]
fn a_removed_device_stays_out_where_it_never_counted() {
    let hub = |devices: Vec<Listed>, removed: Vec<DeviceId>| Known {
        name: "hub".to_owned(),
        called: None,
        addresses: Vec::new(),
        devices,
        number: Some(1),
        removed,
    };
    let (folder, membership) = loaded(json!({}));
    let lost = endorsed(phone(2), 1);
    let _ = membership.known(hub(vec![phone(1)], vec![lost.device]));
    let news = membership.known(hub(vec![phone(1), lost.clone()], Vec::new()));
    assert_eq!(news.accepted, []);
    assert!(!membership.roster().borrow().contains_key(&lost.device));

    // Not even the first device of a hub that had none.
    let (_other, empty) = loaded(json!({ "trusted": [], "awaits_first": true }));
    let news = empty.known(hub(vec![lost.clone()], vec![lost.device]));
    assert_eq!(news.accepted, []);
    assert!(empty.roster().borrow().is_empty());
    // One that the hub lists and calls removed at once has lost its right.
    let _ = membership.known(hub(vec![phone(1)], vec![phone(1).device]));
    assert!(membership.roster().borrow().is_empty());

    // It is on disk, and only the owner at this host changes it.
    membership.save().unwrap();
    let state = StateDir::open(folder.path()).unwrap();
    let membership = Membership::load(&state, "mini").unwrap();
    let _ = membership.known(hub(vec![phone(1), lost.clone()], Vec::new()));
    assert!(membership.roster().borrow().is_empty());
    let check = digits(&HostId::from_bytes(HUB), &lost.keys, &lost.seal);
    membership.accept(&lost.device, &check).unwrap();
    assert!(membership.roster().borrow().contains_key(&lost.device));
}

/// When it can no longer remember everybody who was revoked, it believes no
/// signature at all, however many the hub shows.
#[test]
fn a_full_memory_lets_nobody_in() {
    let revoked = |count: usize| {
        let one = |at: usize| {
            let mut device = [0xee; 16];
            device[..2].copy_from_slice(&u16::try_from(at).unwrap().to_be_bytes());
            json!({ "device": DeviceId::from_bytes(device), "keys": phone(9).keys })
        };
        json!({ "revoked": (0..count).map(one).collect::<Vec<_>>() })
    };
    let list = || vec![phone(1), endorsed(phone(2), 1)];
    let (_folder, membership) = loaded(revoked(MAX_GONE - 1));
    assert_eq!(says(&membership, list()).accepted.len(), 1);
    // It is revoked, and that was the last place.
    assert!(says(&membership, vec![phone(1)]).accepted.is_empty());
    assert!(says(&membership, list()).accepted.is_empty());
    let late = vec![phone(1), endorsed(phone(3), 1)];
    assert!(says(&membership, late).accepted.is_empty());
    assert_eq!(membership.roster().borrow().len(), 1);
    // The owner's own word counts all the same.
    let check = membership.devices()[1].check.clone();
    membership.accept(&phone(3).device, &check).unwrap();
    assert_eq!(membership.roster().borrow().len(), 2);
}

/// The owner lets one of them in again, which makes room in the list but brings
/// back no word of those that had found none.
#[test]
fn room_in_the_list_of_the_revoked_brings_nobody_back() {
    let one = |at: usize| {
        let mut device = [0xee; 16];
        device[..2].copy_from_slice(&u16::try_from(at).unwrap().to_be_bytes());
        json!({ "device": DeviceId::from_bytes(device), "keys": phone(9).keys })
    };
    let trusted = |at: u8| json!({ "device": phone(at).device, "keys": phone(at).keys });
    let mut revoked: Vec<_> = (1..MAX_GONE).map(one).collect();
    revoked.push(trusted(5));
    let (folder, membership) = loaded(json!({
        "revoked": revoked, "trusted": [trusted(1), trusted(2)],
    }));
    let counts = |membership: &Membership| {
        let roster = membership.roster();
        roster.borrow().contains_key(&phone(2).device)
    };
    let list = || vec![phone(1), endorsed(phone(2), 1), phone(5)];
    assert!(says(&membership, list()).accepted.is_empty() && counts(&membership));
    // The hub's owner revokes it, and there is no place for it any more.
    let _ = says(&membership, vec![phone(1), phone(5)]);
    let _ = says(&membership, list());
    assert!(!counts(&membership));
    let check = digits(&HostId::from_bytes(HUB), &phone(5).keys, &phone(5).seal);
    let accepted = membership.accept(&phone(5).device, &check).unwrap();
    assert_eq!(accepted.len(), 1);
    assert!(says(&membership, list()).accepted.is_empty() && !counts(&membership));
    // Also after a restart.
    membership.save().unwrap();
    let state = StateDir::open(folder.path()).unwrap();
    let again = Membership::load(&state, "mini").unwrap();
    assert!(says(&again, list()).accepted.is_empty() && !counts(&again));
}

/// The same for devices that the hub called removed and that never counted here.
#[test]
fn a_removed_device_that_was_forgotten_is_not_let_in_by_a_signature() {
    let barred = (0..MAX_BARRED).map(|at| {
        let mut device = [0xee; 16];
        device[..2].copy_from_slice(&u16::try_from(at).unwrap().to_be_bytes());
        device
    });
    let mut barred: Vec<_> = barred.map(DeviceId::from_bytes).collect();
    barred[0] = phone(2).device;
    let (_folder, membership) = loaded(json!({ "barred": barred }));
    let list = || vec![phone(1), endorsed(phone(2), 1)];
    assert!(says(&membership, list()).accepted.is_empty());
    let _ = membership.known(Known {
        name: "hub".to_owned(),
        called: None,
        addresses: Vec::new(),
        devices: vec![phone(1)],
        number: Some(1),
        removed: vec![phone(7).device],
    });
    assert!(says(&membership, list()).accepted.is_empty());
}

/// The hub may say nothing for weeks, so whoever stands behind a device that the
/// owner accepts here must not have to wait for its next word.
#[test]
fn accepting_a_device_lets_in_at_once_whom_it_vouched_for() {
    let (_folder, membership) = loaded(json!({}));
    let (third, fourth) = (phone(3), endorsed(phone(4), 3));
    let news = says(&membership, vec![phone(1), third.clone(), fourth.clone()]);
    assert_eq!(news.accepted.len(), 0);
    assert_eq!(membership.roster().borrow().len(), 1);
    let check = digits(&HostId::from_bytes(HUB), &third.keys, &third.seal);
    let accepted = membership.accept(&third.device, &check).unwrap();
    let who: Vec<_> = accepted.iter().map(|one| (one.device, one.by)).collect();
    assert_eq!(
        who,
        [(third.device, None), (fourth.device, Some(third.device))]
    );
    assert_eq!(membership.roster().borrow().len(), 3);
}
