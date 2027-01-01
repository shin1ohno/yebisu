//! The font, look and imported-theme choices side by side in one settings file.
use super::{
    SettingsHost, Values,
    face_tests::every_value,
    look::{Corners, InterfaceText, Look},
    store,
    tests::{directory, wait},
};
use crate::{
    app::Smoke,
    layout::SidebarSide,
    notifications::{Policy, Route},
    shell::{
        style::{radius, text},
        text_size::drawn,
    },
    terminal_painter::FaceOptions,
    text_scale::TextScale,
    theme::Theme,
    theme_picker::{Palette, custom::CustomTheme},
};
use gpui::{AppContext as _, Entity, TestAppContext};
use serde_json::json;
use std::{fs, path::Path, sync::Arc};

const FILE: &str = "yebisu-settings.json";

/// Every setting off its default and at its longest.
fn everything() -> Values {
    let palette: serde_json::Map<_, _> = (0..256)
        .map(|index| (index.to_string(), "#a1b2c3".into()))
        .collect();
    let theme = json!({"name": "n".repeat(64), "background": "#2e3440",
        "selection": "#434c5e", "palette": palette});
    let theme = CustomTheme::parse(theme.to_string().as_bytes());
    let points = InterfaceText::from_points(17.123_456);
    Values {
        theme: Palette::Imported,
        look: Look {
            sidebar_side: SidebarSide::Right,
            interface_text: points.unwrap_or_else(|| panic!("17 is offered")),
            corners: Corners::from_factor(0.123_456_79).unwrap_or_else(|| panic!("offered")),
            imported: Some(Arc::new(theme.unwrap_or_else(|e| panic!("{e}")))),
        },
        text_scale: TextScale::from_percent(125).unwrap_or_else(|| panic!("125 is offered")),
        notifications: Policy {
            route: Route::System,
            sound: false,
            volume: 100,
            muted: false,
            quiet: Some((1439, 1438)),
        },
        ..every_value()
    }
}

/// The app after a launch with the files in `root`.
fn launched(cx: &mut TestAppContext, root: &Path) -> Entity<Smoke> {
    let mut host = SettingsHost::open(root.to_path_buf()).unwrap_or_else(|e| panic!("{e}"));
    let view = cx.new(Smoke::new);
    view.update(cx, |this, cx| {
        // As the timer does: the first poll carries a fresh launch's defaults.
        host.edit(this.settings_values());
        this.settings = Some(host);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !this.settings.as_ref().is_some_and(SettingsHost::ready) {
            assert!(std::time::Instant::now() < until, "settings did not settle");
            this.poll_settings(cx);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    });
    view
}

#[gpui::test]
fn font_look_and_imported_theme_survive_a_restart_together(cx: &mut TestAppContext) {
    let root = directory("together");
    let expected = everything();
    let first = launched(cx, &root);
    first.update(cx, |this, cx| {
        this.apply_settings(expected.clone(), cx);
        let host = this.settings.as_mut().unwrap_or_else(|| panic!("no host"));
        wait(host, SettingsHost::ready);
        assert_eq!(host.error, None);
    });
    let length = fs::metadata(root.join(FILE)).map(|file| file.len());
    let length = length.unwrap_or_else(|e| panic!("{e}"));
    // A list of families is only ever written by hand. The longest fits too,
    // as the file above says; what a person can choose leaves room.
    let by_hand = json!(expected.font.fallbacks).to_string().len() as u64;
    let length = length - by_hand;
    assert!(length <= 3072, "{length} of 4,096 bytes");

    let again = launched(cx, &root);
    again.read_with(cx, |this, _| {
        assert_eq!(this.terminal.font, expected.font);
        assert_eq!(this.look, expected.look);
        assert_eq!(this.local_theme, Palette::Imported);
        let theme = this.terminal_theme();
        assert_eq!(theme.background, 0x2e3440);
        assert_eq!(theme.terminal_selection(), 0x434c5e);
        assert_eq!(theme.palette, [0xa1b2c3; 256]);
    });
    assert_eq!(
        store::load(&root).unwrap_or_else(|e| panic!("{e}")),
        expected
    );

    // Going back to the defaults leaves none of the new keys behind.
    again.update(cx, |this, cx| {
        this.apply_settings(Values::default(), cx);
        let host = this.settings.as_mut().unwrap_or_else(|| panic!("no host"));
        wait(host, SettingsHost::ready);
    });
    let file = fs::read_to_string(root.join(FILE)).unwrap_or_else(|e| panic!("{e}"));
    for key in [
        "weight",
        "features",
        "cell_width",
        "sidebar_side",
        "interface_text",
        "corner_radius",
    ] {
        assert!(!file.contains(key), "{key} in {file}");
    }
    let _ = fs::remove_dir_all(root);
}

/// The file an older build wrote draws exactly what that build drew.
#[gpui::test]
fn a_file_without_the_new_keys_looks_as_it_did(cx: &mut TestAppContext) {
    let root = directory("older-file");
    let older = json!({"version": 1, "language": "en-US", "compact": false,
        "terminal_priority": false, "board_hidden": false, "theme": "owner-default",
        "terminal_font_size": null, "terminal_font_family": "SauceCodePro Nerd Font Mono"});
    fs::create_dir_all(&root).unwrap_or_else(|e| panic!("{e}"));
    fs::write(root.join(FILE), older.to_string()).unwrap_or_else(|e| panic!("{e}"));
    let view = launched(cx, &root);
    view.read_with(cx, |this, _| {
        let font = &this.terminal.font;
        assert_eq!(font.face(), gpui::font("SauceCodePro Nerd Font Mono"));
        assert_eq!(font.metrics(false), (14., 20.));
        let options = FaceOptions {
            bold: None,
            cell_width: 1.,
        };
        assert_eq!(font.options(), options);
        assert!(this.terminal_theme() == Theme::default());
        assert_eq!(this.look.sidebar_side, SidebarSide::Left);
        this.look.apply_to_frame();
    });
    for points in [18., 15., 14., 13., 12., 11., 10.] {
        assert_eq!(f32::from(drawn(points)), points);
    }
    assert_eq!(f32::from(drawn(text::BASE)), 13.);
    for (radius, points) in [
        (radius::SHEET, 18.),
        (radius::POPOVER, 14.),
        (radius::CARD, 12.),
        (radius::EDIT_BAR, 10.),
        (radius::CONTROL, 8.),
        (radius::RAIL_ITEM, 6.),
        (radius::BADGE, 4.),
    ] {
        assert_eq!(f32::from(radius::of(radius)), points);
    }
    let _ = fs::remove_dir_all(root);
}
