//! The settings file with every value at its longest.
use super::{Values, look::Corners, look::InterfaceText, store, tests::directory};
use crate::{
    layout::SidebarSide,
    theme_picker::{
        Palette,
        ghostty::{HostTheme, Imported, parse},
    },
};
use std::sync::Arc;

/// Two themes, a font with every choice and the look of the app share the
/// 4,096 bytes with the older settings: a file over them could not be saved.
#[test]
fn the_longest_settings_fit_their_file_and_come_back() {
    let mut reply = String::from("ghostty-colours 1\n");
    for key in ["background", "foreground", "cursor-color", "bold-color"] {
        reply.push_str(&format!("{key} = #a1b2c3\n"));
    }
    reply.push_str("selection-background = #a1b2c3\nselection-foreground = #a1b2c3\n");
    for index in 0..256 {
        reply.push_str(&format!("palette = {index}=#a1b2c3\n"));
    }
    reply.push_str("end\n");
    let colours = parse(reply.as_bytes()).unwrap_or_else(|e| panic!("{e}"));
    let mut values = Values {
        theme: Palette::HighContrast,
        host_theme: HostTheme {
            selected: false,
            palette: Some(Arc::new(Imported::new(&"\u{1f343}".repeat(64), colours))),
        },
        ..Values::default()
    };
    values.font.size = Some(13.5);
    values.font.family = "f".repeat(128);
    values.font.weight = 300;
    values.font.bold_weight = Some(700);
    values.font.features = (10..26).map(|n| format!("-cv{n}")).collect();
    values.font.cell_width = 115;
    values.notifications.quiet = Some((1320, 1439));
    values.look.sidebar_side = SidebarSide::Right;
    values.look.interface_text = InterfaceText::from_points(17.).unwrap_or_default();
    values.look.corners = Corners::SLIGHT;
    let root = directory("longest");
    store::save(&root, &values).unwrap_or_else(|e| panic!("{e}"));
    let read = store::load(&root).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read, values);
    let _ = std::fs::remove_dir_all(root);
}
