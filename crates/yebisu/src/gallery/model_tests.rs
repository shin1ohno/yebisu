use super::*;
use crate::gallery::shelf::{Filter, Wanted};

type Outcome<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn item(key: &str) -> GalleryItem {
    GalleryItem {
        key: key.into(),
        name: format!("The {key}"),
        ..GalleryItem::default()
    }
}

fn installed(key: &str) -> GalleryItem {
    GalleryItem {
        installed: true,
        ..item(key)
    }
}

fn list(items: Vec<GalleryItem>) -> GalleryAnswer {
    GalleryAnswer::List {
        total: items.len() as u32,
        offset: 0,
        items,
        stopped: false,
        stale: String::new(),
    }
}

fn details(key: &str) -> GalleryAnswer {
    GalleryAnswer::Details {
        item: item(key),
        text: "What it is".into(),
        needs: vec!["Uses the network.".into()],
        facts: Box::new(GalleryFacts {
            hash: "h1".into(),
            ..GalleryFacts::default()
        }),
    }
}

fn approval(key: &str, hash: &str) -> GalleryAnswer {
    GalleryAnswer::Approval {
        item: item(key),
        statement: "It runs as you.".into(),
        needs: vec!["Starts git.".into()],
        facts: Box::new(GalleryFacts {
            hash: hash.into(),
            ..GalleryFacts::default()
        }),
    }
}

fn done(item: GalleryItem) -> GalleryAnswer {
    GalleryAnswer::Done {
        item,
        ways: vec!["Layout a".into()],
        notes: Vec::new(),
    }
}

/// Everything that has to be sent now, without the numbers of files.
fn asks(model: &mut Model) -> Vec<(u32, GalleryAsk)> {
    let gallery = |control| match control {
        ClientControl::Gallery { id, ask } => Some((id, ask)),
        _ => None,
    };
    model.questions().into_iter().filter_map(gallery).collect()
}

/// The one deed that has to be sent now.
fn deed(model: &mut Model) -> Outcome<(u32, GalleryAsk)> {
    let mut asks = asks(model);
    asks.retain(|(_, ask)| !matches!(ask, GalleryAsk::List { .. } | GalleryAsk::Details { .. }));
    match <[_; 1]>::try_from(asks) {
        Ok([one]) => Ok(one),
        Err(asks) => Err(format!("not one deed: {asks:?}").into()),
    }
}

fn answer_reading(model: &mut Model) {
    for (id, ask) in asks(model) {
        match ask {
            GalleryAsk::List { .. } => {
                model.hear(id, list(vec![item("a"), item("b")]));
            }
            GalleryAsk::Details { key } => {
                model.hear(id, details(&key));
            }
            _ => {}
        }
    }
}

/// Two entries are listed, and the first one is on the screen and read.
fn reading_a() -> Model {
    let mut model = Model::default();
    assert_eq!(model.connect(Some(1)), []);
    answer_reading(&mut model);
    model.select(item("a"));
    answer_reading(&mut model);
    model
}

fn failed(model: &Model) -> Option<&str> {
    model.entry.as_ref()?.failed.as_deref()
}

#[test]
fn nothing_is_asked_without_a_connection() {
    let mut model = Model::default();
    model.select(item("a"));
    model.begin(Deed::Install);
    model.switch(true);
    assert_eq!(model.questions(), []);
    assert!(model.work.is_none() && !model.is_free());
    model.connect(Some(1));
    let asks: Vec<_> = asks(&mut model).into_iter().map(|(_, ask)| ask).collect();
    assert!(
        matches!(asks.as_slice(), [GalleryAsk::List { .. }, GalleryAsk::Details { key }] if key == "a"),
        "{asks:?}"
    );
}

#[test]
fn entries_passed_over_are_not_read() {
    let mut model = Model::default();
    model.connect(Some(1));
    answer_reading(&mut model);
    model.select(item("a"));
    let first = asks(&mut model);
    let [(id, GalleryAsk::Details { .. })] = first.as_slice() else {
        panic!("{first:?}");
    };
    // The host fetches it for a while, and the person goes on.
    for key in ["b", "c", "d"] {
        model.select(item(key));
        assert_eq!(asks(&mut model), []);
    }
    let progress = GalleryAnswer::Progress {
        text: "Fetching".into(),
    };
    model.hear(*id, progress);
    assert!(matches!(
        &model.entry,
        Some(Entry { about: About::Reading(words), .. }) if words.is_empty()
    ));
    model.hear(*id, details("a"));
    let next = asks(&mut model);
    let [(id, GalleryAsk::Details { key })] = next.as_slice() else {
        panic!("{next:?}");
    };
    assert_eq!(key, "d");
    let progress = GalleryAnswer::Progress {
        text: "Fetching d".into(),
    };
    model.hear(*id, progress);
    assert!(matches!(
        &model.entry,
        Some(Entry { about: About::Reading(words), .. }) if words == "Fetching d"
    ));
    // Details of something else are no answer.
    model.hear(*id, details("a"));
    assert!(matches!(
        &model.entry,
        Some(Entry {
            about: About::Failed(_),
            ..
        })
    ));
    model.read_again();
    answer_reading(&mut model);
    assert!(matches!(
        &model.entry,
        Some(Entry {
            about: About::Known(_),
            ..
        })
    ));
}

#[test]
fn installing_goes_through_the_approval_of_exactly_that_content() -> Outcome {
    let mut model = reading_a();
    model.begin(Deed::Install);
    // One deed at a time.
    model.begin(Deed::Remove);
    let (id, ask) = deed(&mut model)?;
    assert_eq!(ask, GalleryAsk::Install { key: "a".into() });
    let progress = GalleryAnswer::Progress {
        text: "Fetching me/a".into(),
    };
    assert_eq!(model.hear(id, progress), []);
    assert_eq!(
        model.work.as_ref().map(|work| work.words.as_str()),
        Some("Fetching me/a")
    );
    assert_eq!(model.hear(id, approval("a", "h1")), [Effect::Asks]);
    assert!(model.work.is_none() && model.can_say_yes());
    model.answer_card(true);
    assert!(model.card.is_none());
    let (id, ask) = deed(&mut model)?;
    let (key, hash) = ("a".to_owned(), "h1".to_owned());
    assert_eq!(ask, GalleryAsk::Approve { key, hash });

    // Its author changed it at that moment.
    assert_eq!(model.hear(id, approval("a", "h2")), [Effect::Asks]);
    assert!(matches!(&model.card, Some(Card::Approval(card)) if card.again));
    model.answer_card(true);
    let (id, ask) = deed(&mut model)?;
    let (key, hash) = ("a".to_owned(), "h2".to_owned());
    assert_eq!(ask, GalleryAsk::Approve { key, hash });
    assert_eq!(model.hear(id, done(installed("a"))), []);
    let entry = model.entry.as_ref().ok_or("no entry")?;
    assert!(entry.item.installed);
    assert_eq!(entry.ways, ["Layout a"]);
    assert!(model.shelf.row(0).is_some_and(|row| row.installed));
    Ok(())
}

#[test]
fn a_no_sends_nothing() -> Outcome {
    let mut model = reading_a();
    model.begin(Deed::Install);
    let (id, _) = deed(&mut model)?;
    model.hear(id, approval("a", "h1"));
    model.answer_card(false);
    assert!(model.card.is_none() && model.work.is_none());
    assert!(deed(&mut model).is_err());

    model.ask_to_remove();
    model.answer_card(false);
    assert!(deed(&mut model).is_err());
    model.ask_to_remove();
    assert!(model.can_say_yes());
    model.answer_card(true);
    assert_eq!(deed(&mut model)?.1, GalleryAsk::Remove { key: "a".into() });
    Ok(())
}

/// The host decides what is shown for approval, so what does not fit is not
/// shown at all.
#[test]
fn an_approval_without_a_hash_or_of_another_entry_cannot_be_given() -> Outcome {
    let mut model = reading_a();
    model.begin(Deed::Install);
    let (id, _) = deed(&mut model)?;
    model.hear(id, approval("b", "h1"));
    assert!(model.card.is_none());
    assert_eq!(failed(&model), Some(UNKNOWN));

    model.begin(Deed::Install);
    assert_eq!(failed(&model), None);
    let (id, _) = deed(&mut model)?;
    model.hear(id, approval("a", ""));
    assert!(!model.can_say_yes());
    model.answer_card(true);
    assert!(model.card.is_some() && deed(&mut model).is_err());
    // Nor may one come where nobody asked to install.
    model.answer_card(false);
    model.begin(Deed::Stop);
    let (id, _) = deed(&mut model)?;
    model.hear(id, approval("a", "h1"));
    assert!(model.card.is_none());
    Ok(())
}

#[test]
fn an_approval_outlives_the_connection_but_needs_one() -> Outcome {
    let mut model = reading_a();
    model.begin(Deed::Install);
    let (id, _) = deed(&mut model)?;
    model.hear(id, approval("a", "h1"));
    model.connect(None);
    assert!(!model.can_say_yes());
    model.answer_card(true);
    assert!(model.card.is_some(), "it is not taken for a yes");
    model.connect(Some(2));
    model.answer_card(true);
    let (key, hash) = ("a".to_owned(), "h1".to_owned());
    assert_eq!(deed(&mut model)?.1, GalleryAsk::Approve { key, hash });
    Ok(())
}

#[test]
fn a_deed_is_never_repeated_by_itself() -> Outcome {
    let mut model = reading_a();
    model.begin(Deed::Install);
    let (id, _) = deed(&mut model)?;
    assert_eq!(model.connect(None), []);
    assert_eq!(failed(&model), Some(CUT_OFF));
    assert!(model.work.is_none());
    model.connect(Some(2));
    // Reading is asked again, the deed is not.
    let again: Vec<_> = asks(&mut model).into_iter().map(|(_, ask)| ask).collect();
    assert!(
        matches!(
            again.as_slice(),
            [GalleryAsk::List { .. }, GalleryAsk::Details { .. }]
        ),
        "{again:?}"
    );
    assert_eq!(model.hear(id, done(installed("a"))), []);
    let entry = model.entry.as_ref().ok_or("no entry")?;
    assert!(!entry.item.installed, "an answer to an old question");
    // What was read stays on the screen meanwhile.
    assert!(matches!(entry.about, About::Known(_)));

    // The person is somewhere else by then.
    model.begin(Deed::Install);
    model.select(item("b"));
    assert_eq!(
        model.connect(None),
        [Effect::Say(format!("The a: {CUT_OFF}"))]
    );
    assert_eq!(failed(&model), None);
    // What was never sent does not go to the next connection.
    model.connect(Some(3));
    assert!(deed(&mut model).is_err());
    Ok(())
}

#[test]
fn opening_leads_to_the_window_and_says_what_the_host_noticed() -> Outcome {
    let mut model = reading_a();
    model.begin(Deed::Open { way: 2 });
    let (id, ask) = deed(&mut model)?;
    let key = "a".to_owned();
    assert_eq!(ask, GalleryAsk::Open { key, way: 2 });
    let answer = GalleryAnswer::Done {
        item: installed("a"),
        ways: Vec::new(),
        notes: vec!["A key was taken.".into(), String::new()],
    };
    let say = Effect::Say("The a: A key was taken.".into());
    assert_eq!(model.hear(id, answer), [Effect::Shown, say]);

    model.begin(Deed::Open { way: 0 });
    let (id, _) = deed(&mut model)?;
    let text = "It is stopped. Start it first.";
    assert_eq!(
        model.hear(id, GalleryAnswer::Failed { text: text.into() }),
        []
    );
    assert_eq!(failed(&model), Some(text));
    Ok(())
}

/// A download can take minutes. The switch must not wait for it here.
#[test]
fn the_stop_switch_works_beside_everything_else() -> Outcome {
    let mut model = reading_a();
    model.begin(Deed::Install);
    let (work, _) = deed(&mut model)?;
    model.switch(false);
    assert!(deed(&mut model).is_err(), "starting is no emergency");
    model.switch(true);
    model.switch(true);
    let (id, ask) = deed(&mut model)?;
    assert_eq!(ask, GalleryAsk::Stop { key: None });
    assert_eq!(model.switching(), Some(true));
    model.hear(id, GalleryAnswer::All { stopped: true });
    assert!(model.shelf.stopped);
    assert_eq!(
        (model.switching(), model.switch_failed.as_ref()),
        (None, None)
    );
    model.hear(work, done(installed("a")));

    model.switch(false);
    let (id, ask) = deed(&mut model)?;
    assert_eq!(ask, GalleryAsk::Start { key: None });
    // It can be taken back at once.
    model.switch(true);
    let (stop, _) = deed(&mut model)?;
    model.hear(id, GalleryAnswer::All { stopped: false });
    assert_eq!(model.switching(), Some(true), "that was the older one");
    let text = "no".to_owned();
    model.hear(stop, GalleryAnswer::Failed { text });
    assert_eq!(model.switch_failed.as_deref(), Some("no"));
    model.switch(true);
    assert_eq!(model.switch_failed, None);
    model.connect(None);
    assert_eq!(model.switch_failed.as_deref(), Some(CUT_OFF));
    Ok(())
}

#[test]
fn an_entry_that_left_the_index_keeps_its_name() -> Outcome {
    let mut model = reading_a();
    model.begin(Deed::Remove);
    let (id, _) = deed(&mut model)?;
    let nameless = GalleryItem {
        key: "a".into(),
        ..GalleryItem::default()
    };
    model.hear(id, done(nameless));
    let entry = model.entry.as_ref().ok_or("no entry")?;
    assert_eq!(entry.item.name, "The a");
    assert!(!entry.item.installed);
    Ok(())
}

#[test]
fn the_entry_on_the_screen_follows_the_list() {
    let mut model = reading_a();
    model.shelf.want(Wanted {
        filter: Filter::Installed,
        words: String::new(),
    });
    let ask = asks(&mut model);
    let [(id, GalleryAsk::List { .. })] = ask.as_slice() else {
        panic!("{ask:?}");
    };
    assert_eq!(model.hear(*id, list(vec![installed("a")])), [Effect::Top]);
    assert!(
        model
            .entry
            .as_ref()
            .is_some_and(|entry| entry.item.installed)
    );
}

#[test]
fn a_list_that_failed_can_be_asked_for_again() {
    let mut model = Model::default();
    model.connect(Some(1));
    let ask = asks(&mut model);
    let [(id, _)] = ask.as_slice() else {
        panic!("{ask:?}");
    };
    let text = "no\u{202e} network".to_owned();
    model.hear(*id, GalleryAnswer::Failed { text });
    assert_eq!(model.shelf.failed(), Some("no� network"));
    assert_eq!(asks(&mut model), []);
    model.shelf.retry();
    let ask = asks(&mut model);
    let [(id, _)] = ask.as_slice() else {
        panic!("{ask:?}");
    };
    model.hear(*id, GalleryAnswer::Unknown);
    assert_eq!(model.shelf.failed(), Some(UNKNOWN));
}

#[test]
fn a_picture_is_fetched_for_the_entry_on_the_screen_only() -> Outcome {
    let mut model = Model::default();
    model.connect(Some(1));
    answer_reading(&mut model);
    model.select(item("a"));
    let with_picture = |key: &str| match details(key) {
        GalleryAnswer::Details {
            item,
            text,
            needs,
            mut facts,
        } => {
            facts.picture = format!("/{key}.png");
            GalleryAnswer::Details {
                item,
                text,
                needs,
                facts,
            }
        }
        other => other,
    };
    let ask = asks(&mut model);
    let (id, _) = ask.first().ok_or("not read")?;
    model.hear(*id, with_picture("a"));
    let fetch = model.questions();
    let [ClientControl::Fetch { id, path, offset }] = fetch.as_slice() else {
        return Err(format!("{fetch:?}").into());
    };
    assert_eq!((path.as_str(), *offset), ("/a.png", 0));
    let part = Part {
        offset: 0,
        total: 3,
        data: "YWJj".into(),
        error: String::new(),
    };
    assert_eq!(model.hear_part(id + 100, &part), (false, None));
    let whole = Effect::Unpack {
        path: "/a.png".into(),
        bytes: b"abc".to_vec(),
    };
    assert_eq!(model.hear_part(*id, &part), (true, Some(whole)));
    model.picture_broke("/other.png");
    let look = |model: &Model| model.entry.as_ref().map(|entry| entry.picture.look());
    assert_eq!(look(&model), Some(super::super::picture::Look::Whole));
    model.picture_broke("/a.png");
    assert_eq!(look(&model), Some(super::super::picture::Look::Broken));

    // One that comes for an entry left meanwhile is nobody's.
    model.select(item("b"));
    let ask = asks(&mut model);
    let (id, _) = ask.first().ok_or("not read")?;
    model.hear(*id, with_picture("b"));
    let fetch = model.questions();
    let [ClientControl::Fetch { id, .. }] = fetch.as_slice() else {
        return Err(format!("{fetch:?}").into());
    };
    model.leave_entry();
    assert_eq!(model.hear_part(*id, &part), (false, None));
    Ok(())
}
