//! F03 on Herdr 2: pins hold for the core, not for the connection, and the
//! shared label counts until this iPad says otherwise.
use super::*;
use crate::shell::sidebar::pins::{CorePins, Pins};
use std::collections::BTreeMap;

fn cores(core_id: &str, terminals: &[(&str, bool)]) -> BTreeMap<(String, String), CorePins> {
    let terminals = terminals.iter().map(|(at, pin)| ((*at).to_owned(), *pin));
    let core = CorePins {
        core_id: core_id.into(),
        terminals: terminals.collect(),
    };
    [(("h".to_owned(), "default".to_owned()), core)].into()
}

/// A new connection draws the rows with another boot; the pin stays. The
/// session is away for a while; the pin stays. Another core: it goes.
#[test]
fn a_herdr2_pin_survives_a_reconnect_but_not_another_core() {
    let t1 = id("h", HerdrKind::Herdr2, "t1");
    let mut pins = Pins::default();
    pins.take_cores(cores("core-a", &[("t1", false)]));
    assert!(pins.toggle(t1.clone(), "core-3".into()));
    assert_eq!(pins.index(&t1, "core-3"), Some(0));
    assert_eq!(pins.index(&t1, "core-4"), Some(0), "reconnected");
    pins.take_cores(BTreeMap::new());
    assert_eq!(pins.index(&t1, "core-4"), None, "not listed now");
    pins.take_cores(cores("core-a", &[("t1", false)]));
    assert_eq!(pins.index(&t1, "core-5"), Some(0));
    pins.take_cores(cores("core-b", &[("t1", false)]));
    assert_eq!(pins.index(&t1, "core-5"), None);
    pins.take_cores(cores("core-a", &[("t1", false)]));
    assert_eq!(pins.index(&t1, "core-5"), None, "it was dropped");
}

/// A pin of another Herdr client shows; an unpin here wins over it, and is
/// forgotten once the label is gone.
#[test]
fn a_shared_pin_shows_until_it_is_unpinned_here() {
    let t1 = id("h", HerdrKind::Herdr2, "t1");
    let mut pins = Pins::default();
    pins.take_cores(cores("core-a", &[("t1", true)]));
    assert!(pins.index(&t1, "").is_some(), "the label pins");
    assert!(pins.toggle(t1.clone(), String::new()));
    assert_eq!(pins.index(&t1, ""), None, "unpinned here");
    assert!(pins.toggle(t1.clone(), String::new()));
    assert!(pins.index(&t1, "").is_some());
    assert!(pins.toggle(t1.clone(), String::new()));
    pins.take_cores(cores("core-a", &[("t1", false)]));
    pins.take_cores(cores("core-a", &[("t1", true)]));
    assert!(
        pins.index(&t1, "").is_some(),
        "a new shared pin counts again"
    );
}
