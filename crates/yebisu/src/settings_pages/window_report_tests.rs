use super::{Report, Sizes};

const NORMAL: Sizes = Sizes {
    scene: (1024., 768.),
    window: (1024., 768.),
    window_scaling: (1., 1.),
    view: (1024., 768.),
    screen: (1920., 1080.),
    screen_scale: 2.,
    external_screen: true,
};

fn report(sizes: Option<Sizes>) -> Report {
    Report {
        build: Some("49".into()),
        zoom_percent: 100,
        sizes,
        safe_area: (0., 10.),
    }
}

/// The scene stays at the size the window had before it was resized: iPadOS
/// scales the picture and tells the app nothing.
const SCENE_AT_OLD_SIZE: Sizes = Sizes {
    scene: (744., 1133.),
    window: (744., 1133.),
    view: (744., 1133.),
    screen: (1920., 1080.),
    ..NORMAL
};

/// The scene follows the resize and the window is put back at the old size
/// with a transform.
const WINDOW_PUT_BACK: Sizes = Sizes {
    window: (744., 1133.),
    window_scaling: (1.376, 0.678),
    view: (744., 1133.),
    ..NORMAL
};

#[test]
fn a_normal_window_lists_every_size() {
    assert_eq!(
        report(Some(NORMAL)).text(),
        "Build 49 · Zoom 100%\n\
         Scene 1024 x 768\n\
         Window 1024 x 768, scaling 1 x 1\n\
         View 1024 x 768\n\
         Screen 1920 x 1080 @2, external\n\
         Safe area 0 / 10"
    );
}

#[test]
fn a_scene_held_at_an_old_size_reads_differently_from_a_normal_window() {
    let held = report(Some(SCENE_AT_OLD_SIZE)).text();
    assert_ne!(held, report(Some(NORMAL)).text());
    assert!(held.contains("Scene 744 x 1133\n"), "{held}");
    assert!(
        held.contains("Window 744 x 1133, scaling 1 x 1\n"),
        "{held}"
    );
    assert!(held.contains("Screen 1920 x 1080 @2"), "{held}");
}

#[test]
fn a_window_put_back_behind_the_scene_reads_differently_from_both() {
    let put_back = report(Some(WINDOW_PUT_BACK)).text();
    assert_ne!(put_back, report(Some(NORMAL)).text());
    assert_ne!(put_back, report(Some(SCENE_AT_OLD_SIZE)).text());
    assert!(put_back.contains("Scene 1024 x 768\n"), "{put_back}");
    assert!(
        put_back.contains("Window 744 x 1133, scaling 1.376 x 0.678\n"),
        "{put_back}"
    );
}

#[test]
fn the_build_and_zoom_come_first() {
    let mut zoomed = report(Some(NORMAL));
    zoomed.zoom_percent = 150;
    assert!(zoomed.text().starts_with("Build 49 · Zoom 150%\nScene "));
}

#[test]
fn fractions_and_a_built_in_screen_are_shown() {
    let sizes = Sizes {
        scene: (1366.5, 1024.),
        screen_scale: 2.5,
        external_screen: false,
        ..NORMAL
    };
    let text = report(Some(sizes)).text();
    assert!(text.contains("Scene 1366.5 x 1024\n"), "{text}");
    assert!(text.ends_with("Safe area 0 / 10"), "{text}");
    assert!(text.contains("@2.5, built in\n"), "{text}");
}

#[test]
fn without_a_live_window_the_sizes_are_not_available() {
    let mut none = report(None);
    none.build = None;
    assert_eq!(
        none.text(),
        "Build unknown · Zoom 100%\n\
         Sizes are not available: this window has no live scene.\n\
         Safe area 0 / 10"
    );
}
