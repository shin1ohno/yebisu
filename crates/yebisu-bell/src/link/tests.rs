//! A hub and a satellite in one process, each with a clock that the test sets.

use super::*;
use crate::{
    clock::{Clock, SharedClock},
    config::Identity,
    devices::{DeviceKind, Devices, NewDevice},
    http::{Limits, Options, Server},
    hub::{Hub, HubRecord, Written},
    origin::{OriginEvent, OriginHandle, OriginRequest},
    paths::StateDir,
    record::RecordHandle,
    testing::private_dir,
};
use p256::ecdsa::SigningKey;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU64, Ordering},
};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};
use yebisu_bell_core::{
    fleet::State,
    id::{Epoch, QuestionId},
    record::{Event, Line},
    trust::{DeviceKeys, PublicKey},
};

struct Hand {
    began: Instant,
    /// What the wall clock is ahead of the monotonic one.
    wall: AtomicU64,
}

impl Hand {
    fn at(wall: u64) -> Arc<Self> {
        Arc::new(Self {
            began: Instant::now(),
            wall: AtomicU64::new(wall),
        })
    }
}

impl Clock for Hand {
    fn wall_ms(&self) -> u64 {
        self.wall.load(Ordering::SeqCst) + self.mono_ms()
    }

    fn mono_ms(&self) -> u64 {
        u64::try_from(self.began.elapsed().as_millis()).unwrap()
    }
}

#[derive(Default)]
struct Lines(Mutex<Vec<Event>>);

impl HubRecord for Lines {
    fn write(&self, events: Vec<Event>) -> Written<'_> {
        Box::pin(async move {
            let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            lines.extend(events);
            Ok(())
        })
    }
}

fn public(seed: u8) -> PublicKey {
    let key = SigningKey::from_slice(&[seed; 32]).unwrap();
    let point = key.verifying_key().to_sec1_point(false);
    PublicKey::from_point(point.as_bytes()).unwrap()
}

fn phone() -> NewDevice {
    NewDevice {
        name: "iPhone".to_owned(),
        kind: DeviceKind::Phone,
        keys: DeviceKeys {
            everyday: public(1),
            presence: Some(public(2)),
        },
        seal: public(3),
        enrolled_by: None,
        voucher: None,
    }
}

struct Bench {
    hub: Hub,
    server: Server,
    devices: Arc<Devices>,
    record: Arc<Lines>,
    clock: Arc<Hand>,
    membership: Arc<Membership>,
    copies: crate::record::Copies,
    _requests: mpsc::Receiver<OriginRequest>,
    _events: mpsc::Sender<OriginEvent>,
    status: watch::Receiver<HubLink>,
    _folders: [tempfile::TempDir; 2],
}

async fn bench(hub_wall: u64, wall: u64) -> Bench {
    let folders = [private_dir(), private_dir()];
    let [here, there] = [0, 1].map(|at| StateDir::open(folders[at].path()).unwrap());
    let clock: SharedClock = Hand::at(hub_wall);
    let record = Arc::new(Lines::default());
    let devices = Arc::new(Devices::load(here.path()).unwrap());
    devices.add(phone(), 1).unwrap();
    let host = Identity::load_or_create(&here).unwrap().host();
    let (hub, news) = Hub::new(host, devices.roster(), record.clone(), clock.clone());
    drop(news);
    let book = Arc::new(Book::load(&here, clock.clone()).unwrap());
    let door = Door::new(DoorParts {
        name: "hub".to_owned(),
        hub: hub.clone(),
        devices: devices.clone(),
        book: book.clone(),
        record: record.clone(),
        copied: Vec::new(),
        clock: clock.clone(),
    });
    let server = Server::start(Options {
        state_dir: here.path().to_owned(),
        listen: "127.0.0.1:0".parse().unwrap(),
        hub: hub.clone(),
        devices: devices.clone(),
        record: record.clone(),
        clock,
        limits: Limits::default(),
        extra: door.router(),
    })
    .await
    .unwrap();
    door.open(server.addresses());

    let clock = Hand::at(wall);
    let identity = Identity::load_or_create(&there).unwrap();
    let membership = Arc::new(Membership::load(&there, "mini").unwrap());
    let code = JoinCode {
        token: book.open().unwrap(),
        fingerprint: server.fingerprint(),
        addresses: server.addresses().borrow().to_vec(),
    };
    let code = code.encode();
    let joining = membership.join(&identity, &code, &*clock);
    let (_, trusted) = joining.await.unwrap();
    assert!(trusted[0].accepted);
    let (origin, requests) = OriginHandle::new(identity.host());
    let (events, receiver) = mpsc::channel(16);
    let (status, stands) = watch::channel(HubLink::default());
    let (own, _lines) = RecordHandle::new(Epoch::from_bytes([1; 16]));
    let copies = own.copies().clone();
    let link = Link {
        name: membership.name(),
        identity: identity.clone(),
        clock: clock.clone(),
        membership: membership.clone(),
        record: own,
        origin,
        events: receiver,
        typing: false,
        hub: Vec::new(),
        dial: None,
        status,
        local: watch::channel(Local::default()).0,
    };
    tokio::spawn(link.run());
    let first = OriginEvent::Snapshot {
        name: "mini".to_owned(),
        epoch: Epoch::from_bytes([1; 16]),
        cards: Vec::new(),
        agents: Vec::new(),
    };
    events.send(first).await.unwrap();
    let bench = Bench {
        hub,
        server,
        devices,
        record,
        clock,
        membership,
        copies,
        _requests: requests,
        _events: events,
        status: stands,
        _folders: folders,
    };
    bench.reachable().await;
    bench
}

impl Bench {
    async fn state(&self, wanted: impl Fn(&State) -> bool) {
        let mut state = self.hub.state();
        let waiting = state.wait_for(|state| wanted(state));
        let found = tokio::time::timeout(Duration::from_secs(20), waiting).await;
        found.expect("it never happened").unwrap();
    }

    async fn reachable(&self) {
        self.state(|state| state.hosts.iter().any(|host| host.reachable))
            .await;
    }

    /// The link has broken and stands for the `time`th time. Only the record keeps
    /// every time: a link that is back at once was never seen without.
    async fn stands_again(&self, time: usize) {
        let ups = || {
            let lines = self.record.0.lock().unwrap();
            let ups = lines
                .iter()
                .filter(|event| matches!(event, Event::LinkUp { .. }));
            ups.count()
        };
        let began = Instant::now();
        while ups() < time {
            assert!(began.elapsed() < Duration::from_secs(20), "{} links", ups());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.reachable().await;
    }
}

/// The satellite lives in 1970 and the hub in 2027, or the other way round, and
/// then one of the clocks is set while they talk.
#[tokio::test(flavor = "multi_thread")]
async fn clocks_may_disagree_and_be_set() {
    for (hub_wall, wall) in [(1_800_000_000_000, 5_000), (5_000, 1_800_000_000_000)] {
        let bench = bench(hub_wall, wall).await;
        let question = QuestionId::from_bytes([1; 16]);
        let (at_ms, mono_ms) = (bench.clock.wall_ms(), bench.clock.mono_ms());
        let line = |seq, event| Line {
            seq,
            at_ms,
            mono_ms,
            epoch: Epoch::from_bytes([1; 16]),
            event,
        };
        let host = bench.hub.state().borrow().hosts[0].host;
        let wait = Event::Wait {
            question,
            host,
            agent: "claude".to_owned(),
            source: "claude_hook".to_owned(),
            kind: "approval".to_owned(),
            answerable: true,
            seen_ms: at_ms,
            expires_ms: at_ms + 60_000,
            held_ms: 0,
        };
        bench.copies.begin(vec![line(1, wait)]);
        let seen = || {
            let lines = bench.record.0.lock().unwrap();
            lines.iter().find_map(|event| match event {
                Event::Wait { seen_ms, .. } => Some(*seen_ms),
                _ => None,
            })
        };
        while seen().is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let seen_ms = seen().unwrap();
        assert!(
            seen_ms.abs_diff(hub_wall) < 5_000,
            "{seen_ms} on the hub's clock"
        );
        // An hour ahead looks like a sleep. The link starts again by itself.
        bench.clock.wall.fetch_add(3_600_000, Ordering::SeqCst);
        bench.stands_again(2).await;
        // Setting it back changes nothing.
        bench.clock.wall.fetch_sub(3_000, Ordering::SeqCst);
        tokio::time::sleep(ALIVE + Duration::from_secs(1)).await;
        assert!(matches!(*bench.status.borrow(), HubLink::Connected { .. }));
        assert!(bench.hub.state().borrow().hosts[0].reachable);
    }
}

/// A revoked device loses its right on a linked host at once, and on one that
/// is away before that host is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_revoked_device_loses_its_right_everywhere() {
    let bench = bench(1_800_000_000_000, 1_800_000_000_000).await;
    let mut roster = bench.membership.roster();
    let phones = bench.devices.list();
    assert!(roster.borrow_and_update().contains_key(&phones[0].device));
    let began = Instant::now();
    bench.server.revoke(&phones[0].device).await.unwrap();
    roster.changed().await.unwrap();
    assert!(roster.borrow_and_update().is_empty());
    assert!(
        began.elapsed() < Duration::from_secs(1),
        "{:?}",
        began.elapsed()
    );

    // Another one, accepted by hand, and then the link breaks.
    let mut second = phone();
    second.keys.everyday = public(4);
    let second = bench.devices.add(second, 2).unwrap();
    let check = loop {
        let devices = bench.membership.devices();
        if let Some(listed) = devices.iter().find(|known| known.device == second) {
            break listed.check.clone();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    // The keys may be others than the owner has just seen.
    let changed = bench.membership.accept(&second, "0000 0000 0000 0000");
    assert!(matches!(changed, Err(crate::Error::Refused(_))));
    assert!(!roster.has_changed().unwrap());
    bench.membership.accept(&second, &check).unwrap();
    assert!(roster.borrow_and_update().contains_key(&second));
    bench.clock.wall.fetch_add(3_600_000, Ordering::SeqCst);
    roster.changed().await.unwrap();
    // Without a hub nobody counts.
    assert!(roster.borrow_and_update().is_empty());
    bench.server.revoke(&second).await.unwrap();
    bench.stands_again(2).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!roster.has_changed().unwrap(), "it never came back");
}
