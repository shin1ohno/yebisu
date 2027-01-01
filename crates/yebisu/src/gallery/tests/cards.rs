//! The approval card: what it says of itself, and when it takes an answer.
use super::*;
use yebisu_scene_wire::GalleryStepState;

fn step(at: usize) -> GalleryStep {
    GalleryStep {
        title: format!("Step {at}"),
        why: "Its README asks for it.".into(),
        command: format!("make part-{at}\nmake install-{at}"),
        folder: "its own folder".into(),
        ..GalleryStep::default()
    }
}

/// The card with these steps is on the screen, and has been for long enough.
fn with_card(hall: &mut Hall, name: &str, steps: Vec<GalleryStep>) -> Outcome {
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    let mut answer = approval(item(0), "sum 1");
    if let GalleryAnswer::Approval { item, facts, .. } = &mut answer {
        item.name = name.to_owned();
        facts.steps = steps;
    }
    hall.answer(id, answer)?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    hall.wait(CALM);
    hall.stage.cx.run_until_parked();
    Ok(())
}

fn asks(hall: &mut Hall) -> Outcome<bool> {
    hall.read(|gallery| gallery.model.card.is_some())
}

#[test]
fn the_yes_is_for_all_of_the_card() -> Outcome {
    for (width, height) in [(1_194.0, 834.0), (834.0, 1_194.0), (375.0, 834.0)] {
        let mut app = app();
        let mut hall = Hall::with_rows(&mut app, 1)?;
        hall.resize(width, height);
        with_card(&mut hall, "Clock", (1..=8).map(step).collect())?;
        assert!(hall.bounds("gallery-fold").is_some(), "{width}: it says so");
        let thumb = hall.read(|gallery| gallery.fold.painted())?;
        assert!(thumb.is_some(), "{width}: and shows how much");
        hall.click("gallery-yes")?;
        assert!(asks(&mut hall)?, "{width}: nobody has seen its end");

        let before = hall.bounds("gallery-yes").ok_or("no button")?;
        hall.read_card()?;
        hall.stage.cx.run_until_parked();
        let steps = hall.bounds("gallery-facts").ok_or("no facts")?;
        let body = hall.bounds("gallery-card-body").ok_or("no text")?;
        assert!(steps.bottom() <= body.bottom(), "{width}: {steps:?}");
        assert_eq!(hall.bounds("gallery-yes"), Some(before), "no button moves");
        hall.click("gallery-yes")?;
        assert!(matches!(hall.deed()?.1, GalleryAsk::Approve { .. }));
    }
    Ok(())
}

/// A card that fits says nothing of the kind, and one that comes later is another.
#[test]
fn a_short_card_is_read_at_once_and_the_next_one_is_not() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 1)?;
    hall.choose_first()?;
    hall.act(|gallery, window, cx| gallery.change(window, cx, Model::ask_to_remove))?;
    hall.wait(CALM);
    assert!(hall.bounds("gallery-fold").is_none());
    assert!(hall.read(|gallery| gallery.fold.is_read())?);
    hall.click("gallery-no")?;
    assert!(!asks(&mut hall)?);
    hall.settle()?;
    with_card(&mut hall, "Clock", (1..=8).map(step).collect())?;
    assert!(!hall.read(|gallery| gallery.fold.is_read())?);
    Ok(())
}

#[test]
fn a_long_name_leaves_room_for_what_has_to_be_read() -> Outcome {
    for name in ["A panel that is well liked. ".repeat(60), "ש".repeat(4_000)] {
        let mut app = app();
        let mut hall = Hall::with_rows(&mut app, 1)?;
        hall.resize(1_194.0, 834.0);
        with_card(&mut hall, &name, vec![step(1)])?;
        let body = hall.bounds("gallery-card-body").ok_or("no text")?;
        assert!(body.size.height > px(400.0), "{body:?}");
    }
    Ok(())
}

/// The address is the host's: it is a question like every link, and the text that
/// is shown is the one that is opened.
#[test]
fn an_address_of_an_entry_is_asked_for() -> Outcome {
    const OPENED: &str = "https://xn--gthub-n2e.com/somebody/entry";
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 1)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    let mut answer = approval(item(0), "sum 1");
    if let GalleryAnswer::Approval { facts, .. } = &mut answer {
        facts.source = "https://g\u{456}thub.com/somebody/entry".into();
        facts.steps.clear();
        let rows = parts::rows(facts, Address::new(&facts.source).as_ref());
        assert!(
            rows.contains(&("Files from", OPENED.to_owned())),
            "{rows:?}"
        );
    }
    hall.answer(id, answer)?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    hall.read_card()?;
    hall.click("gallery-source")?;
    assert_eq!(hall.stage.cx.opened_url(), None);
    assert!(hall.bounds("remote-question-address").is_some());
    // The second tap of two.
    hall.click("remote-answer-yes")?;
    assert_eq!(hall.stage.cx.opened_url(), None);
    hall.wait(CALM * 2);
    hall.click("remote-answer-yes")?;
    assert_eq!(hall.stage.cx.opened_url().as_deref(), Some(OPENED));
    // The card was under it.
    hall.click("gallery-yes")?;
    assert!(asks(&mut hall)?);
    hall.wait(CALM);
    hall.click("gallery-yes")?;
    assert!(matches!(hall.deed()?.1, GalleryAsk::Approve { .. }));
    Ok(())
}

/// Something of the system lay over the app while the card came up.
#[test]
fn a_card_is_read_anew_after_the_app_was_away() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 1)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    hall.stage.act(|this, _, cx| this.let_go(cx));
    hall.answer(id, approval(item(0), "sum 1"))?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    hall.read_card()?;
    hall.wait(CALM * 3);
    hall.stage.act(|this, _, cx| this.return_to_screen(cx));
    for answer in ["gallery-yes", "gallery-no"] {
        hall.click(answer)?;
        assert!(asks(&mut hall)?, "{answer}");
    }
    hall.wait(CALM);
    hall.click("gallery-yes")?;
    assert!(matches!(hall.deed()?.1, GalleryAsk::Approve { .. }));
    Ok(())
}

#[test]
fn a_second_approval_says_what_it_is_about() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 1)?;
    hall.resize(1_194.0, 834.0);
    let mut steps: Vec<_> = (1..=4).map(step).collect();
    for step in &mut steps {
        step.state = GalleryStepState::Done;
    }
    steps.push(GalleryStep {
        title: "Change a file of yours".into(),
        file: "~/.claude/settings.json".into(),
        difference: "-a\n+b".into(),
        state: GalleryStepState::Asks,
        ..GalleryStep::default()
    });
    with_card(&mut hall, "Clock", steps)?;
    assert!(hall.bounds("gallery-more-asked").is_some());
    let asked = hall.bounds("gallery-card-step-4").ok_or("not the one")?;
    let done = hall.bounds("gallery-card-step-0").ok_or("not the rest")?;
    let body = hall.bounds("gallery-card-body").ok_or("no text")?;
    assert!(
        asked.bottom() < body.bottom(),
        "without a scroll: {asked:?}"
    );
    assert!(done.top() > asked.bottom());
    Ok(())
}
