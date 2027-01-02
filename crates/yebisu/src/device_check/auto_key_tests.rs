use super::*;
use crate::{
    device_check::bench_tests::{Bench, scratch, turn},
    settings::key_ops::Failure,
};
use gpui::TestAppContext;
use p256::ecdsa::SigningKey;
use yebisu_check::{catalog::Catalog, event::Stamped};

/// A software key, which is all a test can have.
fn point(seed: u8) -> Vec<u8> {
    let key = SigningKey::from_slice(&[seed; 32]).unwrap_or_else(|error| panic!("{error}"));
    key.verifying_key().to_sec1_point(false).as_bytes().to_vec()
}

fn field(bytes: &[u8]) -> Vec<u8> {
    let length = u32::try_from(bytes.len()).unwrap_or_default();
    [&length.to_be_bytes(), bytes].concat()
}

fn blob(point: &[u8]) -> Vec<u8> {
    [field(KIND.as_bytes()), field(b"nistp256"), field(point)].concat()
}

pub(in crate::device_check) fn key_line(seed: u8, comment: &str) -> String {
    format!("{KIND} {} {comment}", STANDARD.encode(blob(&point(seed))))
}

/// What a right iPad gives.
fn right() -> Reading {
    Reading {
        line: Ok(format!("restrict {}", key_line(1, "yebisu-Work-iPad.2"))),
        injected: false,
        item: Ok(Some(KeyItem {
            enclave: true,
            exportable: false,
            public: point(1),
            group: "com.shin1ohno.yebisu".into(),
        })),
    }
}

fn with(change: impl FnOnce(&mut Reading)) -> Reading {
    let mut reading = right();
    change(&mut reading);
    reading
}

fn item(reading: &mut Reading) -> &mut KeyItem {
    match &mut reading.item {
        Ok(Some(item)) => item,
        _ => panic!("no item"),
    }
}

#[track_caller]
fn bad(found: &Finding, says: &str) {
    assert!(
        matches!(found, Finding::Bad(why) if why.contains(says)),
        "{found:?}, not {says}"
    );
}
#[track_caller]
fn open(found: &Finding, says: &str) {
    assert!(
        matches!(found, Finding::Open(why) if why.contains(says)),
        "{found:?}, not {says}"
    );
}

#[test]
fn the_shown_line_is_this_installations_key() {
    for name in ["key_line", "key_comment", "key_enclave", "key_group"] {
        let found = about(name, &right(), None);
        assert!(found.is_good(), "{name}: {found:?}");
        // Neither the key nor the iPad's name.
        let encoded = STANDARD.encode(blob(&point(1)));
        assert!(!found.text().contains(&encoded[40..60]), "{found:?}");
        assert!(!found.text().contains("Work-iPad"), "{found:?}");
        bad(
            &about(name, &with(|r| r.injected = true), None),
            "from a test",
        );
        bad(
            &about(name, &with(|r| r.line = Err("Locked".into())), None),
            "Locked",
        );
        bad(
            &about(name, &with(|r| r.item = Ok(None)), None),
            "no such key",
        );
    }
    bad(
        &line(&with(|r| item(r).public = point(2)), "s"),
        "another key",
    );
    bad(
        &line(&with(|r| r.line = Ok(key_line(1, "yebisu"))), "s"),
        "not restricted",
    );
    let rsa = with(|r| r.line = Ok("restrict ssh-rsa AAAA yebisu".into()));
    bad(&line(&rsa, "s"), "another type");
}

#[test]
fn a_line_is_read_strictly() {
    assert!(parse(&key_line(1, "old app")).is_ok());
    assert!(
        parse(&format!("{}\n", key_line(1, "c"))).is_ok(),
        "as a file ends"
    );
    let off = {
        let mut point = point(1);
        point[64] ^= 1;
        format!("{KIND} {} c", STANDARD.encode(blob(&point)))
    };
    let other = [field(b"ssh-ed25519"), field(b"nistp256"), field(&point(1))].concat();
    for (line, says) in [
        (
            format!("{}\n{}", key_line(1, "a"), key_line(2, "b")),
            "more than one",
        ),
        ("hello".into(), "no public key"),
        ("ssh-ed25519 AAAA c".into(), "another type"),
        (format!("{KIND} !!! c"), "not base64"),
        (
            format!("{KIND} {} c", STANDARD.encode(other)),
            "another type",
        ),
        (
            format!("{KIND} {} c", STANDARD.encode(&blob(&point(1))[..60])),
            "another type",
        ),
        (off, "no point"),
    ] {
        let error = parse(&line).err().map(|error| error.to_string());
        assert!(
            error.as_ref().is_some_and(|error| error.contains(says)),
            "{line}: {error:?}"
        );
    }
}

#[test]
fn the_comment_names_yebisu() {
    let of = |text: &str| {
        comment(&with(|r| {
            r.line = Ok(format!("restrict {}", key_line(1, text)))
        }))
    };
    assert_eq!(of("yebisu"), Finding::Good("the comment is yebisu".into()));
    // The name is the owner's, and so is its length.
    assert_eq!(of("yebisu-ab"), of("yebisu-Work-iPad.2"));
    assert!(of("yebisu-ab").is_good());
    for wrong in [
        "herdr-ipad",
        "yebisu-",
        "yebisus",
        "yebisu-a b",
        "yebisu-\u{3042}",
    ] {
        bad(&of(wrong), "another one");
    }
}

/// The Simulator has a software key, which is this check's own control.
#[test]
fn only_a_secure_enclave_key_counts() {
    bad(&enclave(&with(|r| item(r).enclave = false)), "software key");
    bad(&enclave(&with(|r| item(r).exportable = true)), "handed out");
    bad(
        &enclave(&with(|r| item(r).public = point(2))),
        "another key",
    );
    bad(
        &group(&with(|r| item(r).group = "com.example.shared".into())),
        "another group",
    );
    let found = group(&with(|r| item(r).group = "com.example.shared".into()));
    assert!(!found.text().contains("example"), "{found:?}");
}

#[test]
fn the_pasteboard_has_the_whole_line() {
    let whole = right().line.unwrap_or_default();
    assert!(round_trip(&right(), &whole, Some(&whole)).is_good());
    bad(
        &round_trip(&right(), &whole, Some(&whole[..40])),
        "another text",
    );
    // What is there may be a text of the owner's.
    let short = round_trip(&right(), &whole, Some("ab"));
    assert_eq!(short, round_trip(&right(), &whole, Some("abcdef")));
    let named = |name: &str| {
        let reading = with(|r| r.line = Ok(format!("restrict {}", key_line(1, name))));
        let line = reading.line.clone().unwrap_or_default();
        round_trip(&reading, &line, Some(&line))
    };
    assert_eq!(named("yebisu-a"), named("yebisu-Work-iPad.2"));
    bad(&round_trip(&right(), &whole, None), "no text");
    let other = format!("restrict {}", key_line(2, "yebisu"));
    bad(&round_trip(&right(), &other, Some(&other)), "another key");
    bad(
        &round_trip(&with(|r| r.injected = true), &whole, Some(&whole)),
        "from a test",
    );
}

#[test]
fn the_old_key_is_taken_once_and_is_another_one() {
    let dir = scratch("auto-old-key");
    std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("{error}"));
    let old = key_line(2, "old app");
    let found = take_old_key(&right(), Some(&old), &dir);
    // ssh-keygen -lf prints the same.
    assert!(
        found.text().starts_with("SHA256:") && found.text().len() == 50,
        "{found:?}"
    );
    let kept = std::fs::read_to_string(dir.join(OLD_KEY)).unwrap_or_default();
    assert_eq!(kept.trim(), old);
    assert!(apart(&right(), &kept).is_good());
    bad(&apart(&right(), &key_line(1, "old app")), "the same key");
    bad(&apart(&right(), "hello"), "the old key");
    // Nothing is written for what is no old key; the card asks again.
    let _ = std::fs::remove_file(dir.join(OLD_KEY));
    let own = right().line.unwrap_or_default();
    open(&take_old_key(&right(), Some(&own), &dir), "yebisu's own");
    open(
        &take_old_key(&right(), Some("hello"), &dir),
        "no key of the old app",
    );
    open(&take_old_key(&right(), None, &dir), "no text");
    assert!(!dir.join(OLD_KEY).exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_key_outlives_the_process() {
    let events = |parts: &[Event]| -> Vec<Stamped> {
        let parts = parts.iter().enumerate();
        parts
            .map(|(seq, event)| Stamped {
                ms: 0,
                seq: seq as u64 + 1,
                event: event.clone(),
            })
            .collect()
    };
    let read = |seed: u8| Event::Auto {
        name: "key_line".into(),
        ok: true,
        detail: match line(
            &with(|r| {
                r.line = Ok(format!("restrict {}", key_line(seed, "yebisu")));
                item(r).public = point(seed);
            }),
            "s",
        ) {
            Finding::Good(detail) => detail,
            other => panic!("{other:?}"),
        },
        open: false,
    };
    let launch = |pid: u32| Event::Launch { pid };
    let of = |parts: &[Event]| same(&right(), "s", &events(parts));
    assert!(of(&[launch(1), read(1), launch(2)]).is_good());
    open(&of(&[launch(1), read(1)]), "not started again");
    open(&of(&[launch(1), launch(2)]), "not read before");
    bad(&of(&[launch(1), read(2), launch(2)]), "another one");
    // The mark says nothing outside its session.
    assert_ne!(mark("s", b"k"), mark("t", b"k"));
}

/// A key that was replaced meanwhile is found, also where no Keychain is asked; without
/// a first reading nothing is said.
#[test]
fn a_replaced_key_is_noticed() {
    let of = |seed: u8| with(|r| r.line = Ok(format!("restrict {}", key_line(seed, "yebisu"))));
    let before = marked(&of(1), "s").unwrap_or_else(|why| panic!("{why:?}"));
    assert!(kept(&of(1), "s", Some(&before)).is_good());
    bad(&kept(&of(2), "s", Some(&before)), "another one");
    bad(
        &kept(&with(|r| r.line = Err("Locked".into())), "s", Some(&before)),
        "could not be read",
    );
    open(&kept(&of(1), "s", None), "not read before");
}

/// The gesture is over before the key is read. A copy after that would take away
/// what the next one put on the pasteboard.
#[gpui::test]
fn a_copy_ends_with_its_gesture(cx: &mut TestAppContext) {
    struct Ready;
    impl Provider for Ready {
        fn injected(&self) -> bool {
            true
        }
        fn supported(&self) -> bool {
            true
        }
        fn read_or_initialize(&self) -> std::result::Result<String, Failure> {
            Ok(format!("restrict {}", key_line(1, "herdr-ipad")))
        }
        fn replace(&self) -> std::result::Result<String, Failure> {
            Err(Failure::Unsupported)
        }
    }
    let _bench = Bench::new("auto-key-copy");
    let root = scratch("auto-key-copy-settings");
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (turn, alive) = turn();
    let (record, _records) = std::sync::mpsc::sync_channel(256);
    view.update(cx, |this, cx| {
        let host = crate::settings::SettingsHost::open(root.clone());
        let mut host = host.unwrap_or_else(|error| panic!("{error}"));
        host.keys = crate::settings::key_ops::Owner::new(Arc::new(Ready));
        this.settings = Some(host);
        this.observation = crate::observation::Observation::injected(record);
        crate::device_check::auto::start(this, "key_copied", &turn, cx)
            .unwrap_or_else(|error| panic!("{error}"));
    });
    cx.run_until_parked();
    drop(alive);
    view.update(cx, |this, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("the next gesture's".into()));
        this.read_device_key(cx);
    });
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings
            .as_ref()
            .is_none_or(|host| host.keys.line().is_none())
    }) {
        assert!(std::time::Instant::now() < end, "the key was never read");
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    }
    let left = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(left.as_deref(), Some("the next gesture's"));
    let _ = std::fs::remove_dir_all(root);
}

/// A provider that refuses is no key, and no host test has a Keychain.
#[test]
fn a_key_that_cannot_be_read_is_a_failure() {
    struct Locked;
    impl Provider for Locked {
        fn supported(&self) -> bool {
            true
        }
        fn read_or_initialize(&self) -> std::result::Result<String, Failure> {
            Err(Failure::Locked)
        }
        fn replace(&self) -> std::result::Result<String, Failure> {
            Err(Failure::Unsupported)
        }
    }
    let found = about("key_enclave", &reading(&Locked), None);
    bad(&found, "Locked");
}

/// The host takes the file as it is, and no line that is not this installation's own
/// gets there.
#[test]
fn the_own_key_is_written_for_the_host() {
    let dir = scratch("key-file");
    std::fs::create_dir_all(&dir).unwrap_or_else(|error| panic!("{error}"));
    let catalog = Catalog::shipped().unwrap_or_else(|error| panic!("{error}"));
    let gesture = catalog.gestures[0].clone();
    let place = files::Place::new(dir.clone(), Arc::new(catalog), &gesture, 0, 0);
    let read = || std::fs::read_to_string(dir.join(OWN_KEY));
    open(&file(&right(), None), "no session");
    bad(
        &file(
            &with(|reading| reading.line = Err("Locked".into())),
            Some(&place),
        ),
        "Locked",
    );
    let foreign = with(|reading| item(reading).public = point(2));
    bad(&file(&foreign, Some(&place)), "another key");
    let loose = with(|reading| reading.line = Ok(key_line(1, "yebisu")));
    bad(&file(&loose, Some(&place)), "not restricted");
    assert!(read().is_err(), "a foreign key was written");
    let found = file(&right(), Some(&place));
    assert!(found.is_good(), "{found:?}");
    let line = format!("restrict {}\n", key_line(1, "yebisu-Work-iPad.2"));
    assert_eq!(read().unwrap_or_default(), line);
    let _ = std::fs::remove_dir_all(dir);
}
