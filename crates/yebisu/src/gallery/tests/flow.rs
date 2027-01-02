//! From the first row to the open entry, and everything that can come between.
use super::*;

#[test]
fn an_entry_is_found_read_approved_installed_and_opened() -> Outcome {
    let mut app = app();
    let mut hall = Hall::new(&mut app)?;
    assert!(hall.bounds("gallery-waits").is_some());
    let (_, ask) = hall.answer_list(3)?;
    let all = GalleryAsk::List {
        kind: None,
        query: String::new(),
        installed: false,
        offset: 0,
        limit: 50,
    };
    assert_eq!(ask, all);
    hall.until("the rows", |gallery| gallery.model.shelf.rows() == Some(3))?;
    assert!(hall.bounds("gallery-row-2").is_some());
    assert!(hall.bounds("gallery-row-3").is_none());

    // Reading an entry, with its picture.
    hall.click("gallery-row-0")?;
    let (id, ask) = hall.asked()?;
    let key = item(0).key;
    assert_eq!(ask, GalleryAsk::Details { key: key.clone() });
    assert!(hall.bounds("gallery-reading").is_some());
    hall.answer(id, details(item(0), "/pictures/a.png"))?;
    hall.stage.cx.run_until_parked();
    let mut file = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(RgbaImage::new(60, 40)).write_to(&mut file, ImageFormat::Png)?;
    let file = file.into_inner();
    hall.until("the details", |gallery| {
        let entry = gallery.model.entry.as_ref();
        entry.is_some_and(|entry| entry.picture.look() == picture::Look::Loading)
    })?;
    let half = file.len() / 2;
    for (from, to) in [(0, half), (half, file.len())] {
        let ClientControl::Fetch { id, path, offset } = hall.stage.said()? else {
            return Err("the picture is not asked for".into());
        };
        assert_eq!((path.as_str(), offset), ("/pictures/a.png", from as u64));
        hall.stage.host.say(&HostControl::Content {
            id,
            offset,
            total: file.len() as u64,
            data: STANDARD.encode(file.get(from..to).ok_or("short")?),
            error: String::new(),
        })?;
        hall.stage.cx.run_until_parked();
        hall.until("the part", |gallery| {
            let entry = gallery.model.entry.as_ref();
            entry.is_some_and(|entry| !entry.picture.is_asked(id))
        })?;
    }
    hall.until("the picture", |gallery| gallery.picture.is_some())?;
    for name in [
        "gallery-picture",
        "gallery-needs",
        "gallery-facts",
        "gallery-obstacles",
        "gallery-steps",
        "gallery-yours",
        "gallery-left-out",
    ] {
        assert!(hall.bounds(name).is_some(), "{name}");
    }

    // Installing asks first, and the approval names exactly that content.
    hall.click("gallery-install")?;
    let (id, ask) = hall.asked()?;
    assert_eq!(ask, GalleryAsk::Install { key: key.clone() });
    assert!(hall.bounds("gallery-work").is_some());
    hall.answer(id, approval(item(0), "sum 1"))?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    assert!(hall.bounds("gallery-statement").is_some());
    let steps = hall.bounds("gallery-card-steps");
    assert!(steps.is_some(), "the answer is for what it sets up too");
    hall.read_card()?;
    hall.wait(CALM);
    hall.click("gallery-yes")?;
    let (id, ask) = hall.deed()?;
    let (of, hash) = (key.clone(), "sum 1".to_owned());
    assert_eq!(ask, GalleryAsk::Approve { key: of, hash });
    hall.answer(id, done(installed(0), &["Layout one", "As a dialog: two"]))?;
    hall.until("the end", |gallery| gallery.model.work.is_none())?;
    hall.settle()?;

    // The second way in leads to the host's window.
    hall.click("gallery-way-1")?;
    let (id, ask) = hall.deed()?;
    let of = key.clone();
    assert_eq!(ask, GalleryAsk::Open { key: of, way: 1 });
    let answer = GalleryAnswer::Done {
        item: GalleryItem {
            open: true,
            ..installed(0)
        },
        ways: vec!["Layout one".into(), "As a dialog: two".into()],
        notes: vec!["The key ctrl-k was taken.".into()],
    };
    hall.answer(id, answer)?;
    hall.until("the window", |gallery| !gallery.is_shown)?;
    assert!(hall.bounds("gallery-panel").is_none());
    assert_eq!(
        hall.notices(),
        ["a host: Entry 0: The key ctrl-k was taken."]
    );
    hall.settle()?;
    // It has the keys again.
    hall.stage.cx.simulate_keystrokes("x");
    assert!(matches!(
        hall.stage.said()?,
        ClientControl::KeyDown { key, .. } if key == "x"
    ));
    Ok(())
}

#[test]
fn a_tap_meant_for_something_else_does_not_approve() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    hall.answer(id, approval(item(0), "sum 1"))?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    hall.click("gallery-yes")?;
    hall.wait(CALM / 2);
    hall.click("gallery-yes")?;
    assert!(hall.read(|gallery| gallery.model.card.is_some())?);
    // Keys never approve, and say nothing before the card could be read.
    hall.stage.cx.simulate_keystrokes("enter space escape");
    hall.wait(CALM);
    hall.stage.cx.simulate_keystrokes("space");
    assert!(hall.read(|gallery| gallery.model.card.is_some())?);
    hall.stage.cx.simulate_keystrokes("escape");
    assert!(hall.read(|gallery| gallery.model.card.is_none())?);
    hall.settle()?;

    // The same for removing.
    hall.act(|gallery, _, _| {
        if let Some(entry) = &mut gallery.model.entry {
            entry.item.installed = true;
        }
    })?;
    hall.act(|_, _, cx| cx.notify())?;
    hall.click("gallery-remove")?;
    hall.click("gallery-yes")?;
    assert!(hall.read(|gallery| gallery.model.card.is_some())?);
    hall.wait(CALM);
    hall.click("gallery-yes")?;
    let key = item(0).key;
    assert_eq!(hall.deed()?.1, GalleryAsk::Remove { key });
    Ok(())
}

/// The host answers "Install" while a finger is where "Approve" will be, and
/// then asks something else above the approval.
#[test]
fn an_approval_is_read_before_anything_answers_it() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    hall.answer(id, approval(item(0), "sum 1"))?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    let there = hall.bounds("gallery-yes").ok_or("no button")?.center();
    hall.wait(CALM);
    hall.click("gallery-no")?;
    assert!(hall.read(|gallery| gallery.model.card.is_none())?);

    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    hall.stage.touch(TouchPhase::Started, there);
    hall.answer(id, approval(item(0), "sum 1"))?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    hall.wait(CALM * 2);
    assert!(hall.bounds("gallery-card").is_none(), "not under a finger");
    hall.stage.touch(TouchPhase::Ended, there);
    hall.stage.cx.run_until_parked();
    assert!(hall.bounds("gallery-card").is_some());

    hall.wait(CALM);
    hall.stage.host.say(&HostControl::ClipboardRead { id: 4 })?;
    hall.stage
        .until("the question", |this| this.gallery_is_covered())?;
    hall.wait(CALM * 2);
    // The card below is not read meanwhile, and a key is for the one above.
    hall.stage.touch(TouchPhase::Started, there);
    hall.stage.touch(TouchPhase::Ended, there);
    hall.stage.cx.simulate_keystrokes("escape");
    let refused = ClientControl::Clipboard { id: 4, text: None };
    // The list may be asked for again meanwhile.
    while hall.stage.said()? != refused {}
    hall.click("gallery-yes")?;
    assert!(hall.read(|gallery| gallery.model.card.is_some())?);
    hall.settle()?;
    hall.read_card()?;
    hall.wait(CALM);
    hall.click("gallery-yes")?;
    assert!(matches!(hall.deed()?.1, GalleryAsk::Approve { .. }));
    Ok(())
}

/// Fingers, wheel and keys stay in the gallery while it is there.
#[test]
fn the_window_below_hears_nothing() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 40)?;
    let panel = hall.bounds("gallery-panel").ok_or("no panel")?;
    let inside = panel.center();
    let beside = point(px(4.0), px(WINDOW.1 / 2.0));
    for at in [inside, beside] {
        hall.stage.touch(TouchPhase::Started, at);
        hall.stage.touch(TouchPhase::Ended, at);
        hall.stage.cx.simulate_click(at, Modifiers::default());
        hall.stage.cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Lines(point(0.0, -3.0)),
            ..ScrollEvent::default()
        });
    }
    hall.stage.cx.simulate_keystrokes("a ctrl-c cmd-v enter up");
    hall.settle()?;
    // Nor does its text field bring up the keyboard.
    let field = Notes {
        accepts_text: true,
        ..regions(Vec::new())
    };
    hall.stage.show(1, 2, field)?;
    hall.stage.cx.simulate_input("abc");
    hall.settle()?;
    assert!(hall.is_shown()?);

    // Closed, the window has everything again.
    hall.click("gallery-close")?;
    assert!(!hall.is_shown()?);
    hall.stage.tap(300.0, 300.0);
    assert!(matches!(hall.stage.said()?, ClientControl::Press { .. }));
    Ok(())
}

/// `words` typed through the input handler, as UIKit does it.
fn mark(hall: &mut Hall, words: &str) -> Outcome {
    hall.act(|gallery, window, cx| {
        let search = gallery.search.clone();
        search.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, words, None, window, cx);
        });
    })
}

fn searches(hall: &mut Hall) -> Outcome<String> {
    match hall.answer_list(2)? {
        (_, GalleryAsk::List { query, .. }) => Ok(query),
        (_, other) => Err(format!("no search: {other:?}").into()),
    }
}

#[test]
fn a_search_is_typed_composed_and_cleared() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 40)?;
    hall.click("gallery-search")?;
    hall.stage.cx.simulate_input("he");
    assert_eq!(searches(&mut hall)?, "h");
    assert_eq!(searches(&mut hall)?, "he");
    hall.settle()?;

    // A composition is not searched for before it is finished.
    hall.stage.cx.simulate_keystrokes("cmd-a backspace");
    assert_eq!(searches(&mut hall)?, "");
    hall.settle()?;
    for text in ["め", "めも"] {
        mark(&mut hall, text)?;
    }
    let wanted = hall.read(|gallery| gallery.model.shelf.wanted().words.clone())?;
    assert_eq!(wanted, "");
    hall.settle()?;
    let shown = hall.act(|gallery, window, cx| {
        gallery.search.clone().update(cx, |field, cx| {
            field.bounds_for_range(0..2, Bounds::default(), window, cx)
        })
    })?;
    let field = hall.bounds("gallery-search").ok_or("no field")?;
    let shown = shown.ok_or("no place for the candidates")?;
    assert!(field.contains(&shown.origin) && shown.size.width > px(0.0));
    hall.act(|gallery, window, cx| {
        let search = gallery.search.clone();
        search.update(cx, |field, cx| {
            field.replace_text_in_range(None, "メモ", window, cx);
        });
    })?;
    assert_eq!(searches(&mut hall)?, "メモ");
    hall.settle()?;

    // Escape clears it first, then goes back.
    hall.stage.cx.simulate_keystrokes("escape");
    assert_eq!(searches(&mut hall)?, "");
    hall.settle()?;
    assert!(hall.is_shown()?);
    hall.stage.cx.simulate_keystrokes("escape");
    assert!(!hall.is_shown()?);
    Ok(())
}

#[test]
fn kinds_filter_and_the_window_can_be_searched_from_the_keyboard() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 40)?;
    for (name, kind, installed) in [
        ("gallery-kind-Mods", Some(GalleryKind::Mod), false),
        ("gallery-kind-Layouts", Some(GalleryKind::Layout), false),
        ("gallery-kind-Installed", None, true),
    ] {
        hall.click(name)?;
        let (_, ask) = hall.answer_list(0)?;
        let GalleryAsk::List {
            kind: asked,
            installed: only,
            ..
        } = ask
        else {
            return Err("no list".into());
        };
        assert_eq!((asked, only), (kind, installed), "{name}");
        hall.until("the answer", |gallery| gallery.model.shelf.is_current())?;
        assert!(hall.bounds("gallery-empty").is_some());
    }
    hall.stage.cx.simulate_keystrokes("cmd-f");
    hall.stage.cx.simulate_input("x");
    let (_, ask) = hall.asked()?;
    let is_kept = matches!(ask, GalleryAsk::List { installed: true, query, .. } if query == "x");
    assert!(is_kept, "the kind stays");
    Ok(())
}

/// Only what is on the screen is asked for, also after a fling.
#[test]
fn a_long_list_is_asked_for_where_it_is_looked_at() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 2_846)?;
    let list = hall.bounds("gallery-list").ok_or("no list")?.center();
    let wheel = |hall: &mut Hall, lines: f32| {
        hall.stage.cx.simulate_event(ScrollEvent {
            position: list,
            delta: ScrollDelta::Pixels(point(px(0.0), px(lines * list::ROW))),
            ..ScrollEvent::default()
        });
    };
    for _ in 0..20 {
        wheel(&mut hall, -100.0);
    }
    let mut offsets = Vec::new();
    loop {
        let (id, ask) = hall.asked()?;
        let GalleryAsk::List { offset, .. } = ask else {
            return Err("no list".into());
        };
        offsets.push(offset);
        hall.answer_page(id, &ask, 2_846)?;
        hall.until("the page", |gallery| !gallery.model.shelf.is_asked(id))?;
        let is_there = hall.read(|gallery| gallery.model.shelf.row(2_000).is_some())?;
        if is_there {
            break;
        }
    }
    assert!(offsets.len() <= 3, "{offsets:?}");
    assert!(hall.bounds("gallery-row-2000").is_some());
    assert!(
        hall.bounds("gallery-row-1950").is_none(),
        "only what is seen is drawn"
    );
    Ok(())
}

/// The way of a link that ends while the host works, and comes back.
#[test]
fn a_lost_link_is_said_and_everything_is_asked_again() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (_, ask) = hall.deed()?;
    assert!(matches!(ask, GalleryAsk::Install { .. }));
    hall.is_down.store(true, Ordering::SeqCst);
    hall.stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    hall.until("the loss", |gallery| !gallery.model.is_online())?;
    // What was read stays, and says that it is old. Nothing can be done with it.
    for name in [
        "gallery-offline",
        "gallery-row-0",
        "gallery-refused",
        "gallery-facts",
    ] {
        assert!(hall.bounds(name).is_some(), "{name}");
    }
    hall.click("gallery-install")?;
    hall.click("gallery-switch")?;
    hall.is_down.store(false, Ordering::SeqCst);
    let mut host = support::arrival(&hall.stage.hosts)?;
    host.greet()?;
    hall.stage.host = host;
    hall.until("the return", |gallery| gallery.model.is_online())?;
    let mut asks = vec![hall.asked()?.1, hall.asked()?.1];
    asks.sort_by_key(|ask| matches!(ask, GalleryAsk::Details { .. }));
    assert!(
        matches!(
            asks.as_slice(),
            [GalleryAsk::List { .. }, GalleryAsk::Details { .. }]
        ),
        "{asks:?}"
    );
    assert!(hall.bounds("gallery-offline").is_none());
    Ok(())
}

/// The link stays open then and nothing dials by itself, so there is a button in every
/// place of the gallery, as on the card over the window that it covers.
#[test]
fn a_window_that_has_stopped_can_be_started_again_from_the_gallery() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    let wide = (1_194.0, 834.0);
    // Beside the list, on a page alone, and in a list alone.
    for ((width, height), has_page) in [(wide, true), ((375.0, 812.0), true), (wide, false)] {
        hall.resize(width, height);
        if !has_page {
            hall.act(|gallery, window, cx| gallery.change(window, cx, Model::leave_entry))?;
        }
        assert!(hall.bounds("gallery-window").is_none());
        assert!(hall.bounds("gallery-dial").is_none());
        let text = "Herdr's window ended five times.".to_owned();
        hall.stage.host.say(&HostControl::Error { text })?;
        hall.until("the words", |gallery| gallery.line.said.is_some())?;
        assert!(hall.read(|gallery| gallery.model.is_online())?);
        hall.stage.cx.run_until_parked();
        assert!(hall.bounds("gallery-window").is_some(), "{width}");
        assert!(hall.bounds("gallery-offline").is_none());
        let button = hall.bounds("gallery-dial").ok_or("no way to try again")?;
        assert!(button.size.width >= px(44.0) && button.size.height >= px(44.0));

        let before = hall.read(|gallery| gallery.uplink.as_ref().map(Uplink::connection))?;
        hall.click("gallery-dial")?;
        let mut host = support::arrival(&hall.stage.hosts)?;
        host.greet()?;
        hall.stage.host = host;
        hall.until("another link", |gallery| {
            let now = gallery.uplink.as_ref().map(Uplink::connection);
            now.is_some() && now != before && gallery.line.said.is_none()
        })?;
        assert!(hall.bounds("gallery-window").is_none(), "{width}");
        hall.settle()?;
    }
    Ok(())
}

/// A host can say why it goes. That is one note with one button, not two.
#[test]
fn the_last_words_of_a_host_stand_with_the_loss_of_its_link() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    let text = "Herdr's window ended five times.".to_owned();
    hall.stage.host.say(&HostControl::Error { text })?;
    hall.until("the words", |gallery| gallery.line.said.is_some())?;
    hall.is_down.store(true, Ordering::SeqCst);
    hall.stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    hall.until("the loss", |gallery| !gallery.model.is_online())?;
    assert!(hall.read(|gallery| gallery.line.said.is_some())?);
    hall.stage.cx.run_until_parked();
    assert!(hall.bounds("gallery-offline").is_some());
    assert!(hall.bounds("gallery-window").is_none());
    Ok(())
}

#[test]
fn a_host_without_a_list_says_why_and_is_asked_again() -> Outcome {
    let mut app = app();
    let mut hall = Hall::new(&mut app)?;
    let (id, _) = hall.asked()?;
    let text = "There is no index of the gallery yet: no network".to_owned();
    hall.answer(id, GalleryAnswer::Failed { text })?;
    hall.until("the failure", |gallery| {
        gallery.model.shelf.failed().is_some()
    })?;
    hall.click("gallery-again")?;
    hall.answer_list(1)?;
    hall.until("the rows", |gallery| gallery.model.shelf.rows() == Some(1))?;
    assert!(hall.bounds("gallery-failed").is_none());

    // The same for one entry.
    hall.click("gallery-row-0")?;
    let (id, _) = hall.asked()?;
    let text = "git: not found".to_owned();
    hall.answer(id, GalleryAnswer::Failed { text })?;
    hall.until("the failure", |gallery| {
        let entry = gallery.model.entry.as_ref();
        entry.is_some_and(|entry| matches!(entry.about, model::About::Failed(_)))
    })?;
    hall.click("gallery-read-again")?;
    assert!(matches!(hall.asked()?.1, GalleryAsk::Details { .. }));
    Ok(())
}

#[test]
fn the_switch_stops_everything_while_the_host_is_busy() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    hall.deed()?;
    hall.click("gallery-switch")?;
    hall.click("gallery-switch")?;
    let (id, ask) = hall.deed()?;
    assert_eq!(ask, GalleryAsk::Stop { key: None });
    hall.answer(id, GalleryAnswer::All { stopped: true })?;
    hall.until("the end", |gallery| gallery.model.shelf.stopped)?;
    Ok(())
}

/// The gallery is behind the window, and its approval comes only now.
#[test]
fn an_approval_waits_until_the_person_is_back() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    hall.click("gallery-close")?;
    hall.answer(id, approval(item(0), "sum 1"))?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    assert_eq!(hall.notices(), ["The gallery waits for your approval."]);
    assert!(hall.bounds("gallery-card").is_none());
    hall.click("remote-gallery")?;
    assert!(hall.bounds("gallery-card").is_some());
    let name = hall.read(|gallery| {
        let entry = gallery.model.entry.as_ref();
        entry.map(|entry| entry.item.name.clone())
    })?;
    assert_eq!(name.as_deref(), Some("Entry 0"), "nothing was forgotten");
    Ok(())
}

/// A question of the host comes over the gallery, and is answered there.
#[test]
fn a_question_of_the_window_is_seen() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.stage.host.say(&HostControl::ClipboardRead { id: 4 })?;
    let end = Instant::now() + support::PATIENCE;
    while hall.bounds("remote-question").is_none() {
        assert!(Instant::now() < end, "never asked");
        hall.stage.cx.run_until_parked();
    }
    // A key that was meant for the gallery is no answer.
    hall.stage.cx.simulate_keystrokes("enter");
    assert!(hall.bounds("remote-question").is_some());
    hall.wait(CALM);
    hall.click("remote-answer-no")?;
    let no = ClientControl::Clipboard { id: 4, text: None };
    assert_eq!(hall.stage.said()?, no);
    Ok(())
}

/// Words of the host could say what the button under them is for.
#[test]
fn nothing_is_approved_under_a_note_and_words_wait_for_the_answer() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    hall.answer(id, approval(item(0), "sum 1"))?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    let said = |hall: &Hall| {
        let said = hall.said.borrow();
        let is_host = |event: &&SurfaceEvent| matches!(event, SurfaceEvent::Notify { .. });
        said.iter().filter(is_host).count()
    };
    hall.stage.host.say(&HostControl::Notify {
        tag: String::new(),
        title: "Tap Approve to go on".into(),
        body: String::new(),
    })?;
    hall.stage.show(1, 2, Notes::default())?;
    assert_eq!(said(&hall), 0);

    let note = |hall: &mut Hall, is_noted| {
        let around = Around {
            hardware_keyboard: true,
            is_noted,
            ..Around::default()
        };
        let act = |this: &mut crate::remote_scene::RemoteSurface,
                   window: &mut Window,
                   cx: &mut Context<crate::remote_scene::RemoteSurface>| {
            this.set_around(around, window, cx);
            cx.notify();
        };
        // The gallery hears of it while the surface is drawn, and is drawn then.
        hall.stage.act(act);
        hall.wait(CALM * 2);
    };
    note(&mut hall, true);
    hall.click("gallery-yes")?;
    hall.click("gallery-no")?;
    assert!(hall.read(|gallery| gallery.model.card.is_some())?);
    note(&mut hall, false);
    hall.click("gallery-no")?;
    assert!(hall.read(|gallery| gallery.model.card.is_none())?);
    hall.stage.cx.run_until_parked();
    assert_eq!(said(&hall), 1);
    Ok(())
}
