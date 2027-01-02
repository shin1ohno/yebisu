//! The sheet over the host's files: what fingers and keys make of it, and what the
//! host hears.
use super::{
    stage::{Stage, app},
    support::{self, Outcome},
};
use crate::{
    question::CALM,
    remote_scene::{SurfaceEvent, files::Places},
};
use gpui::{Modifiers, Pixels, Point, TouchPhase};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use yebisu_scene_wire::{ClientControl, FolderEntry, FolderPage, HostControl, Notes, Pick};

fn only_files() -> Pick {
    Pick {
        files: true,
        ..Pick::default()
    }
}

/// Names of folders end with a slash.
fn folder(id: u32, path: &str, names: &[&str]) -> HostControl {
    let entries = names.iter().map(|name| FolderEntry {
        name: name.trim_end_matches('/').to_owned(),
        folder: name.ends_with('/'),
        bytes: 1,
    });
    let page = FolderPage {
        path: path.to_owned(),
        total: u32::try_from(names.len()).unwrap_or(0),
        entries: entries.collect(),
        ..FolderPage::default()
    };
    HostControl::Folder { id, page }
}

fn browse(id: u32, path: &str) -> ClientControl {
    ClientControl::Browse {
        id,
        path: path.to_owned(),
        offset: 0,
    }
}

fn picked(id: u32, paths: &[&str]) -> ClientControl {
    let paths = paths.iter().map(|&path| path.to_owned()).collect();
    ClientControl::Picked {
        id,
        paths: Some(paths),
    }
}

fn place(stage: &mut Stage, name: &'static str) -> Outcome<Point<Pixels>> {
    stage.cx.run_until_parked();
    let bounds = stage.cx.debug_bounds(name);
    Ok(bounds.ok_or_else(|| format!("no {name}"))?.center())
}

fn press(stage: &mut Stage, name: &'static str) -> Outcome {
    let there = place(stage, name)?;
    stage.touch(TouchPhase::Started, there);
    stage.touch(TouchPhase::Ended, there);
    Ok(())
}

/// The person does something in the host's window, which hears it.
fn press_window(stage: &mut Stage) -> Outcome {
    stage.tap(10.0, 10.0);
    let is_over = |said| matches!(said, ClientControl::Release { .. });
    while !is_over(stage.said()?) {}
    Ok(())
}

fn is_up(stage: &mut Stage) -> bool {
    stage.cx.debug_bounds("remote-files").is_some()
}

/// Asks, and answers the first question of the sheet.
fn ask(stage: &mut Stage, id: u32, pick: Pick, names: &[&str]) -> Outcome {
    stage.host.say(&HostControl::Pick { id, pick })?;
    stage.until("the sheet", |this| this.files_are_shown())?;
    assert_eq!(stage.said()?, browse(id, ""));
    show(stage, id, "/home", names)
}

fn show(stage: &mut Stage, id: u32, path: &str, names: &[&str]) -> Outcome {
    stage.host.say(&folder(id, path, names))?;
    let end = Instant::now() + support::PATIENCE;
    while stage.act(|this, _, cx| this.files_path(cx)).as_deref() != Some(path) {
        if Instant::now() > end {
            return Err(format!("{path} is not shown").into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

#[test]
fn a_file_is_chosen_with_a_mark_and_a_button() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    ask(&mut stage, 8, only_files(), &["sub/", "a", "b"])?;
    stage.wait(CALM);
    press(&mut stage, "remote-files-choose")?;
    stage.silence()?;
    press(&mut stage, "remote-files-name-0")?;
    assert_eq!(stage.said()?, browse(8, "/home/sub"));
    show(&mut stage, 8, "/home/sub", &["c", "d"])?;
    press(&mut stage, "remote-files-name-1")?;
    press(&mut stage, "remote-files-name-0")?;
    assert!(is_up(&mut stage), "a mark opens nothing");
    stage.silence()?;
    press(&mut stage, "remote-files-choose")?;
    assert_eq!(stage.said()?, picked(8, &["/home/sub/c"]));
    assert!(!is_up(&mut stage));
    stage.silence()?;
    // The picture has its fingers again.
    stage.tap(10.0, 10.0);
    assert!(matches!(stage.said()?, ClientControl::Press { .. }));
    Ok(())
}

/// The sheet covers the way out of the window, and a host can always have another
/// question.
#[test]
fn a_sheet_comes_again_only_when_the_person_wants_it() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let close = place(&mut stage, "remote-close")?;
    let closed = Rc::new(Cell::new(0));
    let (kept, surface) = (closed.clone(), stage.surface.clone());
    stage.cx.update(|_, cx| {
        let heard = cx.subscribe(&surface, move |_, event: &SurfaceEvent, _| {
            kept.set(kept.get() + usize::from(*event == SurfaceEvent::Close));
        });
        heard.detach();
    });
    for id in 1..=3 {
        let pick = only_files();
        stage.host.say(&HostControl::Pick { id, pick })?;
    }
    stage.until("the questions", |this| this.notice.waiting() == 3)?;
    press(&mut stage, "remote-files-cancel")?;
    assert!(!is_up(&mut stage));
    assert!(stage.cx.debug_bounds("remote-question").is_some());
    stage.cx.simulate_click(close, Modifiers::default());
    assert_eq!(closed.get(), 1, "the way out is free");

    // A card like every other, whose yes is not the answer yet.
    press(&mut stage, "remote-answer-yes")?;
    assert!(!is_up(&mut stage), "too early");
    stage.wait(CALM);
    press(&mut stage, "remote-answer-yes")?;
    assert!(is_up(&mut stage));
    press(&mut stage, "remote-files-cancel")?;
    stage.wait(CALM);
    stage.cx.simulate_keystrokes("escape");
    stage.cx.run_until_parked();
    assert_eq!(stage.read(|this| this.notice.waiting()), 0);
    let mut refused = Vec::new();
    while refused.len() < 3 {
        match stage.said()? {
            ClientControl::Picked { id, paths: None } => refused.push(id),
            ClientControl::Browse { .. } | ClientControl::KeyUp { .. } => {}
            other => return Err(format!("{other:?}").into()),
        }
    }
    assert_eq!(refused, [1, 2, 3]);

    // Who presses something in the window may have asked for it.
    stage.tap(300.0, 300.0);
    let pick = only_files();
    stage.host.say(&HostControl::Pick { id: 4, pick })?;
    stage.until("the sheet", |this| this.files_are_shown())?;
    Ok(())
}

/// yebisu's own sheet for a folder has that number.
#[test]
fn a_question_with_the_number_0_is_answered_as_well() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    ask(&mut stage, 0, only_files(), &["a"])?;
    press(&mut stage, "remote-files-cancel")?;
    assert_eq!(stage.said()?, ClientControl::Picked { id: 0, paths: None });
    stage.tap(10.0, 10.0);
    assert!(matches!(stage.said()?, ClientControl::Press { .. }));
    Ok(())
}

/// The host chose the moment, and may know where the finger is.
#[test]
fn a_hasty_press_chooses_nothing_and_cancel_always_works() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let folders = Pick {
        folders: true,
        ..Pick::default()
    };
    ask(&mut stage, 8, folders.clone(), &["sub/"])?;
    press(&mut stage, "remote-files-choose")?;
    assert!(is_up(&mut stage));
    stage.silence()?;
    press(&mut stage, "remote-files-cancel")?;
    assert_eq!(stage.said()?, ClientControl::Picked { id: 8, paths: None });
    assert!(!is_up(&mut stage));
    // Not under a finger.
    let there = place(&mut stage, "remote-window")?;
    stage.touch(TouchPhase::Started, there);
    let pick = folders;
    stage.host.say(&HostControl::Pick { id: 9, pick })?;
    stage.until("the question", |this| this.notice.asks())?;
    assert!(!is_up(&mut stage));
    stage.touch(TouchPhase::Ended, there);
    stage.cx.run_until_parked();
    assert!(is_up(&mut stage));
    // And Escape is no.
    stage.cx.simulate_keystrokes("escape");
    let mut said = stage.said()?;
    while !matches!(said, ClientControl::Picked { .. }) {
        said = stage.said()?;
    }
    assert_eq!(said, ClientControl::Picked { id: 9, paths: None });
    Ok(())
}

#[test]
fn several_files_and_folders_by_their_marks() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let pick = Pick {
        files: true,
        folders: true,
        multiple: true,
        ..Pick::default()
    };
    ask(&mut stage, 8, pick, &["sub/", "a", "b"])?;
    stage.wait(CALM);
    for name in [
        "remote-files-mark-0",
        "remote-files-mark-2",
        "remote-files-name-1",
        "remote-files-mark-2",
    ] {
        press(&mut stage, name)?;
    }
    stage.silence()?;
    press(&mut stage, "remote-files-choose")?;
    assert_eq!(stage.said()?, picked(8, &["/home/a", "/home/sub"]));
    Ok(())
}

#[test]
fn letters_go_to_the_search_and_the_host_hears_none() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    ask(
        &mut stage,
        8,
        only_files(),
        &["sub/", "may.txt", "june.txt"],
    )?;
    stage.wait(CALM);
    press(&mut stage, "remote-files-search")?;
    stage.cx.simulate_input("june");
    stage.cx.run_until_parked();
    assert!(stage.cx.debug_bounds("remote-files-name-1").is_none());
    press(&mut stage, "remote-files-name-0")?;
    stage.silence()?;
    press(&mut stage, "remote-files-choose")?;
    assert_eq!(stage.said()?, picked(8, &["/home/june.txt"]));
    Ok(())
}

#[test]
fn a_new_file_gets_the_name_in_the_field() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let pick = Pick {
        new_name: Some("theme".to_owned()),
        ..Pick::default()
    };
    ask(&mut stage, 8, pick, &["old"])?;
    stage.wait(CALM);
    press(&mut stage, "remote-files-name")?;
    stage.cx.simulate_keystrokes("end");
    stage.cx.simulate_input(".json");
    press(&mut stage, "remote-files-choose")?;
    assert_eq!(stage.said()?, picked(8, &["/home/theme.json"]));
    Ok(())
}

/// The host asks again on every link until it is answered.
#[test]
fn the_sheet_outlives_a_link_that_breaks() -> Outcome {
    let mut app = app();
    let around = crate::remote_scene::Around {
        hardware_keyboard: true,
        ..Default::default()
    };
    let mut stage = Stage::with(&mut app, around, support::quick())?;
    ask(&mut stage, 8, only_files(), &["a"])?;
    stage.wait(CALM);
    press(&mut stage, "remote-files-name-0")?;
    stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    stage.until("the loss", |this| !this.screen.is_live())?;
    assert!(is_up(&mut stage), "the place is not lost");
    press(&mut stage, "remote-files-choose")?;
    assert!(is_up(&mut stage), "nobody would hear it");

    stage.host = support::arrival(&stage.hosts)?;
    stage.host.greet()?;
    let pick = only_files();
    stage.host.say(&HostControl::Pick { id: 8, pick })?;
    stage.show(1, 7, Notes::default())?;
    assert!(is_up(&mut stage));
    press(&mut stage, "remote-files-choose")?;
    assert_eq!(stage.said()?, picked(8, &["/home/a"]));
    assert!(!is_up(&mut stage), "it was one question");

    // This time it does not ask again.
    press_window(&mut stage)?;
    ask(&mut stage, 9, only_files(), &["a"])?;
    stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    stage.until("the loss", |this| !this.screen.is_live())?;
    stage.host = support::arrival(&stage.hosts)?;
    stage.host.greet()?;
    assert!(is_up(&mut stage));
    stage.show(1, 8, Notes::default())?;
    assert!(!is_up(&mut stage));
    stage.silence()
}

#[test]
fn a_folder_of_an_earlier_choice_is_one_press_away() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    assert_eq!(stage.read(|this| this.places.clone()), Places::default());
    ask(&mut stage, 8, only_files(), &["a"])?;
    assert!(stage.cx.debug_bounds("remote-files-places").is_none());
    stage.wait(CALM);
    press(&mut stage, "remote-files-name-0")?;
    press(&mut stage, "remote-files-choose")?;
    assert_eq!(stage.said()?, picked(8, &["/home/a"]));
    press_window(&mut stage)?;
    ask(&mut stage, 9, only_files(), &[])?;
    show_other(&mut stage)?;
    press(&mut stage, "remote-files-place-0")?;
    assert_eq!(stage.said()?, browse(9, "/home"));
    Ok(())
}

/// Up, to where the chip is of use.
fn show_other(stage: &mut Stage) -> Outcome {
    press(stage, "remote-files-up")?;
    assert_eq!(stage.said()?, browse(9, "/"));
    show(stage, 9, "/", &["home/"])
}

#[test]
fn a_mouse_reaches_nothing_under_the_sheet() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    ask(&mut stage, 8, only_files(), &["a"])?;
    let there = place(&mut stage, "remote-files-footer")?;
    stage.cx.simulate_click(there, Modifiers::default());
    stage.cx.simulate_keystrokes("x");
    stage.silence()
}

/// An older host answers no `browse` without a `pick`.
#[test]
fn a_host_that_does_not_answer_is_said_to() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let pick = only_files();
    stage.host.say(&HostControl::Pick { id: 8, pick })?;
    stage.until("the sheet", |this| this.files_are_shown())?;
    stage.wait(Duration::from_secs(9));
    assert!(!stage.act(|this, _, cx| this.files_are_slow(cx)));
    stage.wait(Duration::from_secs(2));
    assert!(stage.act(|this, _, cx| this.files_are_slow(cx)));
    assert_eq!(stage.said()?, browse(8, ""));
    show(&mut stage, 8, "/home", &["a"])?;
    assert!(!stage.act(|this, _, cx| this.files_are_slow(cx)));
    Ok(())
}

/// Something of the system may have been over the sheet.
#[test]
fn a_sheet_is_read_anew_after_the_app_was_away() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let folders = Pick {
        folders: true,
        ..Pick::default()
    };
    ask(&mut stage, 8, folders, &["sub/"])?;
    stage.wait(CALM * 2);
    stage.act(|this, _, cx| this.return_to_screen(cx));
    press(&mut stage, "remote-files-choose")?;
    assert!(is_up(&mut stage));
    stage.wait(CALM);
    press(&mut stage, "remote-files-choose")?;
    assert_eq!(stage.said()?, picked(8, &["/home"]));
    Ok(())
}

/// It may carry words of the host about the button under it.
#[test]
fn nothing_is_chosen_under_a_note() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let folders = Pick {
        folders: true,
        ..Pick::default()
    };
    ask(&mut stage, 8, folders, &["sub/"])?;
    let around = |is_noted| crate::remote_scene::Around {
        hardware_keyboard: true,
        is_noted,
        ..Default::default()
    };
    let note = |stage: &mut Stage, is_noted| {
        stage.act(|this, window, cx| {
            this.set_around(around(is_noted), window, cx);
            cx.notify();
        });
    };
    note(&mut stage, true);
    stage.wait(CALM * 2);
    press(&mut stage, "remote-files-choose")?;
    assert!(is_up(&mut stage));
    note(&mut stage, false);
    stage.wait(CALM * 2);
    press(&mut stage, "remote-files-choose")?;
    assert_eq!(stage.said()?, picked(8, &["/home"]));
    Ok(())
}
