//! Several hosts stay connected at once (owner, 2026-12-06): each keeps its
//! own key copy, a dial binds only its own, and nothing of one host changes
//! another's read.
use super::*;
use crate::host_settings::test_support::{
    HOST, PATH, key_seed, leaked_owner, ready_owner, retained, selection, software_key,
};
use std::sync::mpsc;

const OTHER: &str = "other@127.0.0.1:2223";

/// A read of the selected file under the connection of `generation`.
fn accept(owner: &Owner, generation: u64) -> Result<ApprovedReadContext, Error> {
    let request = |host: &str, path| {
        Ok(Identity {
            host: HostId::new(host)?,
            connection_generation: generation,
            request_id: 1,
            path,
        })
    };
    owner.accept(generation, request, Instant::now())
}

/// The authorized_keys line of a key: which key a copy holds.
fn line(key: &ClientKey) -> String {
    key.authorized_keys_line("test")
}

fn bind_on_this_thread(owner: &Owner, host: &str, generation: u64) -> bool {
    owner.retain(retained(host, 0, 0));
    owner.bind(host, generation)
}

/// Runs `work` on a thread of its own, as a dial's worker runs.
fn on_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    thread::spawn(work)
        .join()
        .unwrap_or_else(|_| panic!("worker thread panicked"))
}

#[test]
fn another_hosts_dial_leaves_the_selected_copy_alone() {
    let owner = ready_owner();
    let stamp = owner.view_stamp();
    assert!(on_thread(move || bind_on_this_thread(owner, OTHER, 5)));
    let context = accept(owner, 5).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(line(context.authority.key()), line(&software_key(7)));
    assert_eq!(
        context.authority.target(),
        &Target::parse(HOST).unwrap_or_else(|e| panic!("{e}"))
    );
    assert!(owner.can_preview_read(HOST, 5));
    assert!(owner.can_preview_read(OTHER, 5));
    assert_eq!(owner.view_stamp(), stamp);
    // The same generation retired for the other host leaves this one.
    owner.retire(OTHER, 5);
    assert!(accept(owner, 5).is_ok());
    assert!(!owner.can_preview_read(OTHER, 5));
    assert_eq!(owner.view_stamp(), stamp);
    owner.retire(HOST, 5);
    assert_ne!(owner.view_stamp(), stamp);
    assert_eq!(accept(owner, 5).err(), Some(Error::CredentialUnavailable));
}

#[test]
fn concurrent_dials_each_bind_their_own_copy() {
    let owner = leaked_owner();
    let (retained_tx, retained_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let first = thread::spawn(move || {
        owner.retain(retained(HOST, 0, 0));
        retained_tx.send(()).unwrap_or_else(|e| panic!("{e}"));
        go_rx.recv().unwrap_or_else(|e| panic!("{e}"));
        owner.bind(HOST, 5)
    });
    retained_rx.recv().unwrap_or_else(|e| panic!("{e}"));
    // The second dial retains and binds while the first waits.
    assert!(on_thread(move || bind_on_this_thread(owner, OTHER, 7)));
    go_tx.send(()).unwrap_or_else(|e| panic!("{e}"));
    assert!(first.join().unwrap_or_else(|_| panic!("first dial")));
    for (host, generation) in [(HOST, 5), (OTHER, 7)] {
        owner
            .select(selection(host, Some(PATH), true))
            .unwrap_or_else(|e| panic!("{e:?}"));
        let context = accept(owner, generation).unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(
            line(context.authority.key()),
            line(&software_key(key_seed(host)))
        );
    }
}

#[test]
fn a_replaced_connection_cannot_take_back_its_hosts_copy() {
    let owner = leaked_owner();
    let (retained_tx, retained_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let old = thread::spawn(move || {
        owner.retain(Retained {
            key: software_key(31),
            ..retained(HOST, 0, 0)
        });
        retained_tx.send(()).unwrap_or_else(|e| panic!("{e}"));
        go_rx.recv().unwrap_or_else(|e| panic!("{e}"));
        let bound = owner.bind(HOST, 8);
        owner.retire(HOST, 8);
        bound
    });
    retained_rx.recv().unwrap_or_else(|e| panic!("{e}"));
    assert!(on_thread(move || {
        owner.retain(Retained {
            key: software_key(32),
            ..retained(HOST, 0, 0)
        });
        owner.bind(HOST, 9)
    }));
    go_tx.send(()).unwrap_or_else(|e| panic!("{e}"));
    assert!(!old.join().unwrap_or_else(|_| panic!("old dial")));
    owner
        .select(selection(HOST, Some(PATH), true))
        .unwrap_or_else(|e| panic!("{e:?}"));
    let context = accept(owner, 9).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(line(context.authority.key()), line(&software_key(32)));
}

#[test]
fn a_dial_binds_only_the_copy_its_own_thread_retained() {
    let owner = leaked_owner();
    owner.retain(retained(HOST, 0, 0));
    assert!(
        !on_thread(move || owner.bind(HOST, 5)),
        "bound another's copy"
    );
    // A copy retained and never bound goes when its thread retires.
    owner.retire(HOST, 5);
    assert!(!owner.bind(HOST, 5), "a retired dial's copy was still kept");
    assert!(!owner.can_preview_read(HOST, 5));
}

#[test]
fn only_a_change_of_the_selected_hosts_copy_stops_its_read() {
    let owner = ready_owner();
    let armed = || {
        let context = accept(owner, 5).unwrap_or_else(|e| panic!("{e:?}"));
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(owner.arm(&context, &cancel));
        cancel
    };
    let cancel = armed();
    assert!(on_thread(move || bind_on_this_thread(owner, OTHER, 6)));
    owner.retire(OTHER, 6);
    assert!(
        !cancel.load(Ordering::Acquire),
        "another host stopped the read"
    );
    // A newer connection of the selected host replaces its copy.
    assert!(on_thread(move || bind_on_this_thread(owner, HOST, 6)));
    assert!(cancel.load(Ordering::Acquire));
    // So do its retirement and a refused bind of a newer dial.
    let cancel = {
        let context = accept(owner, 6).unwrap_or_else(|e| panic!("{e:?}"));
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(owner.arm(&context, &cancel));
        cancel
    };
    owner.retire(HOST, 6);
    assert!(cancel.load(Ordering::Acquire));
    assert!(on_thread(move || bind_on_this_thread(owner, HOST, 7)));
    let cancel = {
        let context = accept(owner, 7).unwrap_or_else(|e| panic!("{e:?}"));
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(owner.arm(&context, &cancel));
        cancel
    };
    assert!(!on_thread(move || {
        owner.retain(retained(OTHER, 0, 0));
        owner.bind(HOST, 8)
    }));
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(accept(owner, 7).err(), Some(Error::CredentialUnavailable));
}

#[test]
fn a_credential_or_trust_change_drops_every_hosts_copy() {
    for bump in [Owner::bump_credential, Owner::bump_trust] {
        let owner = ready_owner();
        assert!(on_thread(move || bind_on_this_thread(owner, OTHER, 6)));
        owner.retain(retained(HOST, 0, 0));
        bump(owner);
        assert!(!owner.can_preview_read(HOST, 5));
        assert!(!owner.can_preview_read(OTHER, 6));
        assert!(!owner.bind(HOST, 9), "a copy retained before the change");
        owner
            .select(selection(OTHER, Some(PATH), true))
            .unwrap_or_else(|e| panic!("{e:?}"));
        assert_eq!(accept(owner, 6).err(), Some(Error::CredentialUnavailable));
    }
}

#[test]
fn a_worker_that_panics_still_retires_its_copy() {
    let owner = leaked_owner();
    let ended = thread::spawn(move || {
        let _retire = RetireOnDrop::with_owner(owner, HOST.into(), 5);
        assert!(bind_on_this_thread(owner, HOST, 5));
        assert!(owner.can_preview_read(HOST, 5));
        panic!("the worker panics");
    })
    .join();
    assert!(ended.is_err());
    assert!(!owner.can_preview_read(HOST, 5));
}

#[test]
fn no_two_connections_share_a_generation() {
    let mut first = crate::link::Link::default();
    let mut second = crate::link::Link::default();
    let a = first.reset_for_core();
    let b = second.reset_for_core();
    let c = first.reset();
    assert_ne!(a, b);
    assert!(a < b && b < c, "{a} {b} {c}");
}
