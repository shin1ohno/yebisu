//! The gallery in windows of every size, in both appearances.
use super::*;

/// Every control that is on the screen, with its place.
fn controls(hall: &mut Hall) -> Vec<(&'static str, Bounds<Pixels>)> {
    let on_screen = CONTROLS.map(|name| (name, hall.bounds(name)));
    let on_screen = on_screen.into_iter();
    on_screen
        .filter_map(|(name, bounds)| Some((name, bounds?)))
        .collect()
}

/// What scrolls may reach out of the window; the rest may not.
const SCROLLED: [&str; 10] = [
    "gallery-close-it",
    "gallery-dial",
    "gallery-install",
    "gallery-open",
    "gallery-read-again",
    "gallery-remove",
    "gallery-source",
    "gallery-stop",
    "gallery-way-0",
    "gallery-way-1",
];

fn check(hall: &mut Hall, width: f32, height: f32, what: &str) -> Outcome {
    let around = hall.read(|gallery| gallery.around)?;
    let bottom = height - around.keyboard.max(around.safe_area.bottom);
    let controls = controls(hall);
    assert!(controls.len() >= 2, "{what}: {controls:?}");
    for (name, bounds) in &controls {
        let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        assert!(
            w >= 44.0 && h >= 44.0,
            "{what} {width}x{height}: {name} is {w}x{h}"
        );
        let (left, right) = (f32::from(bounds.left()), f32::from(bounds.right()));
        assert!(
            left >= 0.0 && right <= width,
            "{what} {width}: {name} {left} to {right}"
        );
        let (top, foot) = (f32::from(bounds.top()), f32::from(bounds.bottom()));
        if !SCROLLED.contains(name) && *name != "gallery-row-0" {
            assert!(
                top >= around.safe_area.top && foot <= bottom + 0.5,
                "{what} {width}x{height}: {name} {top} to {foot}"
            );
        }
    }
    // Nothing that a finger presses lies on something else that it presses.
    for (at, (name, bounds)) in controls.iter().enumerate() {
        for (other, theirs) in controls.iter().skip(at + 1) {
            let card = ["gallery-more", "gallery-no", "gallery-yes"];
            if card.contains(name) != card.contains(other) {
                continue;
            }
            let shared = bounds.intersect(theirs).size;
            let is_apart = shared.width <= px(0.5) || shared.height <= px(0.5);
            assert!(is_apart, "{what} {width}x{height}: {name} lies on {other}");
        }
    }
    Ok(())
}

/// The iPad from a slide over to the whole of the largest one, and with the
/// software keyboard.
const WINDOWS: [(f32, f32, f32); 7] = [
    (320.0, 1_000.0, 0.0),
    (375.0, 640.0, 0.0),
    (507.0, 834.0, 0.0),
    (744.0, 1_133.0, 380.0),
    (834.0, 1_194.0, 0.0),
    (1_194.0, 834.0, 400.0),
    (1_376.0, 1_032.0, 0.0),
];

#[test]
fn every_control_fits_a_finger_and_the_window() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 40)?;
    hall.choose_first()?;
    hall.act(|gallery, _, _| {
        if let Some(entry) = &mut gallery.model.entry {
            entry.item = GalleryItem {
                open: true,
                ..installed(0)
            };
            entry.ways = vec!["Layout one".into(), "As a dialog: two".into()];
        }
    })?;
    for (width, height, keyboard) in WINDOWS {
        let around = Around {
            keyboard,
            hardware_keyboard: false,
            safe_area: Insets {
                top: 24.0,
                bottom: 20.0,
                ..Insets::default()
            },
            ..Around::default()
        };
        hall.stage.act(|surface, window, cx| {
            surface.set_around(around, window, cx);
            cx.notify();
        });
        hall.resize(width, height);
        let is_wide = hall.bounds("gallery-list").is_some();
        assert_eq!(is_wide, width - 32.0 >= 760.0, "{width}");
        assert_eq!(hall.bounds("gallery-back").is_some(), !is_wide);
        check(&mut hall, width, height, "an entry")?;

        hall.act(|gallery, window, cx| gallery.change(window, cx, Model::ask_to_remove))?;
        check(&mut hall, width, height, "a card")?;
        hall.act(|gallery, window, cx| {
            gallery.change(window, cx, |model| model.answer_card(false));
        })?;

        // Only the list, in a narrow window.
        let entry = hall.act(|gallery, _, cx| {
            cx.notify();
            gallery.model.entry.take()
        })?;
        assert!(hall.bounds("gallery-list").is_some());
        assert!(hall.bounds("gallery-row-0").is_some(), "{width}x{height}");
        check(&mut hall, width, height, "the list")?;
        hall.act(|gallery, _, cx| {
            gallery.model.entry = entry;
            cx.notify();
        })?;
    }
    Ok(())
}

/// An approval has far more text than a small window can hold. Its two answers
/// stay in reach.
#[test]
fn the_answers_to_an_approval_are_always_on_the_screen() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    hall.click("gallery-install")?;
    let (id, _) = hall.deed()?;
    let GalleryAnswer::Approval {
        item,
        statement,
        mut facts,
        ..
    } = approval(item(0), "sum")
    else {
        return Err("no approval".into());
    };
    facts.runs = (0..200).map(|at| format!("program-{at}")).collect();
    let answer = GalleryAnswer::Approval {
        item: GalleryItem {
            name: "A name that takes a line of its own and then one more".into(),
            ..item
        },
        statement: statement.repeat(12),
        needs: (0..60).map(|at| format!("Needs the thing {at}.")).collect(),
        facts,
    };
    hall.answer(id, answer)?;
    hall.until("the approval", |gallery| gallery.model.card.is_some())?;
    for (width, height, keyboard) in WINDOWS {
        let around = Around {
            keyboard,
            ..Around::default()
        };
        hall.stage.act(|surface, window, cx| {
            surface.set_around(around, window, cx);
            cx.notify();
        });
        hall.resize(width, height);
        check(&mut hall, width, height, "an approval")?;
        let card = hall.bounds("gallery-card").ok_or("no card")?;
        let body = hall.bounds("gallery-card-body").ok_or("no text")?;
        assert!(body.size.height >= px(100.0), "{width}x{height}: {body:?}");
        for name in ["gallery-no", "gallery-yes"] {
            let answer = hall.bounds(name).ok_or(name)?;
            assert!(card.contains(&answer.center()), "{width}x{height}: {name}");
            assert!(answer.top() >= body.bottom(), "{width}x{height}: {name}");
        }
    }
    Ok(())
}

/// A page alone says why nothing can be done, and offers what the list would.
#[test]
fn a_narrow_page_says_that_the_link_is_lost() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    hall.resize(375.0, 812.0);
    assert!(hall.bounds("gallery-offline").is_none());
    hall.is_down.store(true, Ordering::SeqCst);
    hall.stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    hall.until("the loss", |gallery| !gallery.model.is_online())?;
    assert!(hall.bounds("gallery-list").is_none());
    assert!(hall.bounds("gallery-offline").is_some());
    let again = hall.act(|gallery, _, cx| {
        gallery.line.again = true;
        cx.notify();
        gallery.model.is_free()
    })?;
    assert!(!again);
    check(&mut hall, 375.0, 812.0, "a page without a link")?;
    assert!(hall.bounds("gallery-dial").is_some());
    Ok(())
}

/// Textures would pile up otherwise.
#[test]
fn a_picture_goes_with_its_entry() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    hall.choose_first()?;
    let keep = |hall: &mut Hall, path: &str| {
        hall.act(|gallery, _, cx| {
            let picture = picture::texture(RgbaImage::new(4, 4));
            gallery.picture = Some((path.to_owned(), picture));
            if let Some(entry) = &mut gallery.model.entry {
                entry.picture.want("/a.png".into());
            }
            cx.notify();
        })
    };
    keep(&mut hall, "/a.png")?;
    assert!(hall.read(|gallery| gallery.picture.is_some())?);
    keep(&mut hall, "/of-another.png")?;
    assert!(hall.read(|gallery| gallery.picture.is_none())?);
    Ok(())
}

#[test]
fn it_follows_the_appearance_of_the_system() -> Outcome {
    let mut app = app();
    let mut hall = Hall::with_rows(&mut app, 3)?;
    let grounds = |hall: &mut Hall| {
        let quads = hall.stage.cx.update(|window, _| window.painted_quads());
        let has = |color: u32| {
            let color = gpui::Hsla::from(rgb(color));
            quads
                .iter()
                .any(|quad| quad.background.as_solid() == Some(color))
        };
        (has(look::LIGHT.surface), has(look::LIGHT.field))
    };
    // GPUI's test window is light.
    assert_eq!(grounds(&mut hall), (true, true));
    Ok(())
}
