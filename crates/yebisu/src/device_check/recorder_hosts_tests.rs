//! Dials are counted without an address, a practice host's greeting is recorded
//! once for each link, and an attempt's header says what was really there.
use super::{
    rig::{Rig, h1},
    *,
};
use crate::device_check::{auto, practice};
use gpui::TestAppContext;
use std::time::{Duration, Instant};
use yebisu_check::event::Kind;

const OWNERS: &str = "me@private-host.example";

fn count(events: &[Event], key: &str) -> Option<u64> {
    let mut found = events.iter().rev();
    found.find_map(|event| match event {
        Event::Screen { key: named, value } if named == key => value.as_u64(),
        _ => None,
    })
}

#[gpui::test]
fn a_dial_is_counted_and_never_named(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    dialed(&practice::address("h1b"));
    dialed(OWNERS);
    dialed(OWNERS);
    let events = rig.events();
    assert_eq!(count(&events, "dialed.practice"), Some(1), "{events:?}");
    assert_eq!(count(&events, "dialed.other"), Some(2));
    assert!(
        !format!("{events:?}").contains("private-host"),
        "{events:?}"
    );
    // A session that begins does not count what was dialed before it.
    afresh();
    rig.frame();
    let events = rig.events();
    assert_eq!(count(&events, "dialed.other"), Some(0), "{events:?}");
}

/// Both Herdrs dial through the app's own way, practice host or not. A link that
/// still ends is waited for: the app dials once it is gone.
#[gpui::test]
fn every_way_to_a_host_is_counted(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    for (host, key) in [(h1(), "dialed.practice"), (OWNERS.into(), "dialed.other")] {
        rig.ui(|app, _, cx| app.start_herdr1_connection(host.clone(), cx));
        let first = dials(&mut rig, key, 0);
        rig.ui(|app, _, cx| {
            let _ = app.connect_named_core(host, "default".into(), None, cx);
        });
        dials(&mut rig, key, first);
    }
}

/// Waits until more than `known` dials were recorded, and says how many.
#[track_caller]
fn dials(rig: &mut Rig<'_>, key: &str, known: u64) -> u64 {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(count) = count(&rig.events(), key)
            && count > known
        {
            return count;
        }
        assert!(Instant::now() < end, "{key} stays at {known}");
        rig.ui(|app, _, cx| app.poll_terminal(cx));
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn greet(version: &str) -> core::Greeting {
    core::Greeting {
        version: version.into(),
        generation: 3,
        codecs: vec!["zstd".into()],
        methods: vec!["pane.copy_search".into()],
    }
}

fn hellos(events: &[Event]) -> Vec<(&str, Kind, &str)> {
    let hello = events.iter().filter_map(|event| match event {
        Event::Hello {
            host,
            kind,
            version,
            ..
        } => Some((host.as_str(), *kind, version.as_str())),
        _ => None,
    });
    hello.collect()
}

#[gpui::test]
fn a_greeting_is_recorded_once_for_each_link(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let link = rig.ui(|app, _, _| app.terminal.link.generation);
    core::pretend(link, greet("0.9.0"));
    rig.frame();
    rig.frame();
    let events = rig.events();
    assert_eq!(hellos(&events), [("h1", Kind::Herdr1, "0.9.0")]);
    // Of the owner's own host nothing is said.
    rig.ui(|app, _, _| app.terminal.reconnect.target = OWNERS.into());
    afresh();
    rig.frame();
    let events = rig.events();
    assert_eq!(hellos(&events), []);
}

#[gpui::test]
fn a_header_says_what_was_there(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    let link = rig.ui(|app, _, _| app.terminal.link.generation);
    core::pretend(link, greet("0.9.0"));
    rig.frame();
    let built = auto::build();
    let found = rig.ui(|app, _, _| header(app, &built));
    assert_eq!(
        (found.host.as_str(), found.kind),
        ("h1", Some(Kind::Herdr1))
    );
    assert_eq!(found.version.as_deref(), Some("0.9.0"));
    assert_eq!(
        (found.sdk, found.commit),
        (built.sdk.clone(), built.commit.clone())
    );
    assert_eq!(found.highlight.as_deref(), Some("clear"));
    assert_eq!(found.report_all, Some(false));
    assert!(
        found
            .pane
            .is_some_and(|pane| pane.columns > 0 && pane.h > 0.)
    );
    assert!(
        found.filled.is_some_and(|rows| rows > 0),
        "the peer printed"
    );
    assert!(found.options.contains_key("return_policy"));
    assert_eq!((found.date.len(), &found.date[10..11]), (25, "T"));
    // The owner's own host: that it is one, and nothing of it.
    rig.ui(|app, _, _| app.terminal.reconnect.target = OWNERS.into());
    rig.frame();
    let found = rig.ui(|app, _, _| header(app, &built));
    assert_eq!(found.host, "saved");
    assert_eq!(
        (found.kind, found.version.as_ref(), found.prefix.as_ref()),
        (None, None, None)
    );
    assert_eq!((found.pane, found.filled), (None, None));
    assert!(
        !serde_json::json!(found)
            .to_string()
            .contains("private-host")
    );
    rig.ui(|app, _, _| app.terminal.open = false);
    assert_eq!(rig.ui(|app, _, _| header(app, &built)).host, "none");
}

/// A key that the session sends is nobody's, whatever the SDK's ledger says.
#[gpui::test]
fn a_key_of_the_session_is_synthetic(cx: &mut TestAppContext) {
    use gpui::Keystroke;
    use yebisu_check::event::Origin;
    let mut rig = Rig::new(cx, &h1());
    rig.events();
    let key = || Keystroke::parse("up").unwrap_or_else(|error| panic!("{error}"));
    let origins = |events: Vec<Event>| -> Vec<Origin> {
        let keys = events.into_iter().filter_map(|event| match event {
            Event::Key { origin, .. } => Some(origin),
            _ => None,
        });
        keys.collect()
    };
    pretend::ipad(Some(1));
    rig.cx
        .update(|window, cx| window.dispatch_keystroke(key(), cx));
    assert_eq!(origins(rig.events()), [Origin::Hardware], "the ledger grew");
    pretend::ipad(Some(2));
    rig.cx.update(|window, cx| {
        by_the_app(|| {
            window.dispatch_keystroke(key(), cx);
        });
    });
    assert_eq!(origins(rig.events()), [Origin::Synthetic]);
    pretend::ipad(None);
}
