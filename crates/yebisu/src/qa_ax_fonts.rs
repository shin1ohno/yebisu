//! `qa.state`'s `fonts` field (herdr-app #1069): which faces the platform
//! gives for the weights and styles yebisu asks for. Only with
//! `YEBISU_FONT_QA` at launch, for SmokeQA's `testDrawnFontFaces`.
use gpui::{Font, FontStyle, FontWeight, SharedString, TextRun, WindowTextSystem, font, px};
use serde_json::{Value, json};

const ENV: &str = "YEBISU_FONT_QA";
/// The shell's font and the terminal's bundled one.
const UI: &str = ".SystemUIFont";
const TERMINAL: &str = "SauceCodePro Nerd Font Mono";

pub(super) fn field(text: &WindowTextSystem) -> Option<(&'static str, Value)> {
    std::env::var_os(ENV)
        .is_some()
        .then(|| ("fonts", faces(text)))
}

/// Per family, the id of each face; and how wide the shell's font draws one
/// word, which a face that is only named bold would not change.
fn faces(text: &WindowTextSystem) -> Value {
    let face = |family: &'static str, weight: f32, style: FontStyle| Font {
        weight: FontWeight(weight),
        style,
        ..font(family)
    };
    let ids = |family: &'static str| {
        json!({
            "regular": text.resolve_font(&face(family, 400., FontStyle::Normal)).0,
            "semibold": text.resolve_font(&face(family, 600., FontStyle::Normal)).0,
            "bold": text.resolve_font(&face(family, 700., FontStyle::Normal)).0,
            "italic": text.resolve_font(&face(family, 400., FontStyle::Italic)).0,
            "bold_italic": text.resolve_font(&face(family, 700., FontStyle::Italic)).0,
        })
    };
    let width = |weight: f32| {
        let word = SharedString::from("Working");
        let run = TextRun {
            len: word.len(),
            font: face(UI, weight, FontStyle::Normal),
            color: gpui::Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(text.shape_line(word, px(100.), &[run], None).width)
    };
    json!({
        "ui": ids(UI),
        "terminal": ids(TERMINAL),
        "width_regular": width(400.),
        "width_bold": width(700.),
    })
}
