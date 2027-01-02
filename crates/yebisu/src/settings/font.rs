//! Terminal appearance persisted by SettingsHost; defaults retain owner metrics.
//! The values are here, their edits before the first load in `font_edits.rs`.
use crate::{Error, Result};
use gpui::{Font, FontFallbacks, FontFeatures, FontWeight};
use serde_json::{Map, Value};
use std::sync::Arc;

#[path = "font_edits.rs"]
mod edits;
pub(crate) use edits::{Edits, Key};

const WEIGHT: &str = "terminal_font_weight";
const BOLD_WEIGHT: &str = "terminal_bold_weight";
const FEATURES: &str = "terminal_font_features";
const CELL_WIDTH: &str = "terminal_cell_width";
/// More would only fill the 4,096 byte settings file.
const FEATURES_MAX: usize = 16;

/// The face in the app bundle: terminal text and every Nerd Font icon.
pub(crate) const BUNDLED: &str = "SauceCodePro Nerd Font Mono";

/// Most names in `terminal_font_fallbacks`.
const MAX_FALLBACKS: usize = 7;
/// How far the rows may close up or spread, times the usual line height.
pub(crate) const LINE_HEIGHTS: std::ops::RangeInclusive<f32> = 0.8..=2.0;
const FALLBACKS: &str = "terminal_font_fallbacks";
const LINE_HEIGHT: &str = "terminal_line_height";
const CJK: &str = "terminal_cjk_font_family";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TerminalFont {
    pub size: Option<f32>,
    pub family: String,
    /// More names, tried in order for a character `family` has none for.
    pub fallbacks: Vec<String>,
    /// The family Chinese, Japanese and Korean text falls to; the system
    /// picks one without it.
    pub cjk: Option<String>,
    /// Times the usual line height, within `LINE_HEIGHTS`.
    pub line_height: f32,
    /// The weight of text that is not bold, 100 to 900.
    pub weight: u16,
    /// The weight of bold text; `None` is a step above `weight`.
    pub bold_weight: Option<u16>,
    /// OpenType features as Ghostty writes them: `cv02` on, `-calt` off.
    pub features: Vec<String>,
    /// The width of a cell in percent of the font's own.
    pub cell_width: u16,
}
impl Default for TerminalFont {
    fn default() -> Self {
        Self {
            size: None,
            family: BUNDLED.into(),
            fallbacks: Vec::new(),
            cjk: None,
            line_height: 1.,
            weight: 400,
            bold_weight: None,
            features: Vec::new(),
            cell_width: 100,
        }
    }
}

/// A feature entry as its tag and value.
fn feature(entry: &str) -> Option<(&str, u32)> {
    let (tag, value) = entry.strip_prefix('-').map_or((entry, 1), |tag| (tag, 0));
    (tag.len() == 4 && tag.bytes().all(|byte| byte.is_ascii_alphanumeric())).then_some((tag, value))
}

impl TerminalFont {
    pub(crate) const CELL_WIDTHS: std::ops::RangeInclusive<u16> = 80..=130;

    pub fn metrics(&self, compact: bool) -> (f32, f32) {
        let (size, height) = if compact { (12., 17.) } else { (14., 20.) };
        let (size, height) = self
            .size
            .map_or((size, height), |value| (value, value * height / size));
        (size, height * self.line_height)
    }
    /// The line height one 5 % step looser or tighter.
    pub fn stepped_line_height(&self, steps: f32) -> f32 {
        let next = ((self.line_height * 20.).round() + steps) / 20.;
        next.clamp(*LINE_HEIGHTS.start(), *LINE_HEIGHTS.end())
    }

    /// The face every terminal text is shaped in, painted or measured. Another
    /// family takes the icons it lacks from the bundled one, before the CJK
    /// family could offer its own, two cells wide, for a symbol.
    pub(crate) fn face(&self) -> Font {
        let mut features: Vec<(String, u32)> = Vec::new();
        for (tag, value) in self.features.iter().filter_map(|entry| feature(entry)) {
            // The last entry of a tag wins.
            features.retain(|(earlier, _)| earlier != tag);
            features.push((tag.to_owned(), value));
        }
        let mut names = self.fallbacks.clone();
        if self.family != BUNDLED && !names.iter().any(|name| name == BUNDLED) {
            names.push(BUNDLED.into());
        }
        names.extend(self.cjk.clone());
        Font {
            weight: FontWeight(f32::from(self.weight)),
            features: FontFeatures(Arc::new(features)),
            fallbacks: (!names.is_empty()).then(|| FontFallbacks::from_fonts(names)),
            ..gpui::font(self.family.clone())
        }
    }

    /// What the painter needs beside the face.
    pub(crate) fn options(&self) -> crate::terminal_painter::FaceOptions {
        crate::terminal_painter::FaceOptions {
            bold: self.bold_weight.map(|weight| FontWeight(f32::from(weight))),
            cell_width: f32::from(self.cell_width) / 100.,
        }
    }

    /// Whether `tag` is on, and turning it on or back to the font's default.
    pub(crate) fn has_feature(&self, tag: &str) -> bool {
        let entry = self.features.iter().rev().filter_map(|e| feature(e));
        entry.into_iter().find(|(t, _)| *t == tag).map(|(_, v)| v) == Some(1)
    }
    pub(crate) fn toggle_feature(&mut self, tag: &str) {
        let on = self.has_feature(tag);
        self.features
            .retain(|entry| feature(entry).is_none_or(|(other, _)| other != tag));
        if !on {
            self.features.push(tag.to_owned());
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self
            .size
            .is_some_and(|value| !value.is_finite() || !(8.0..=48.0).contains(&value))
        {
            return Err(Error::Settings("invalid terminal font size".into()));
        }
        if self.fallbacks.len() > MAX_FALLBACKS
            || !std::iter::once(&self.family)
                .chain(&self.fallbacks)
                .all(|name| valid_family(name))
        {
            return Err(Error::Settings("invalid terminal font family".into()));
        }
        if self.cjk.as_ref().is_some_and(|name| !valid_family(name)) {
            return Err(Error::Settings("invalid terminal CJK font family".into()));
        }
        let weights = 100..=900;
        for (key, valid) in [
            (WEIGHT, weights.contains(&self.weight)),
            (
                BOLD_WEIGHT,
                self.bold_weight.is_none_or(|w| weights.contains(&w)),
            ),
            (
                FEATURES,
                self.features.len() <= FEATURES_MAX
                    && self.features.iter().all(|entry| feature(entry).is_some()),
            ),
            (CELL_WIDTH, Self::CELL_WIDTHS.contains(&self.cell_width)),
            // A NaN is in no range.
            (LINE_HEIGHT, LINE_HEIGHTS.contains(&self.line_height)),
        ] {
            if !valid {
                return Err(invalid(key));
            }
        }
        Ok(())
    }
    pub fn from_json(value: &Value) -> Result<Self> {
        let present = |key| value.get(key).filter(|stored: &&Value| !stored.is_null());
        let mut font = Self::default();
        if let Some(size) = present("terminal_font_size") {
            font.size = Some(
                size.as_f64()
                    .ok_or_else(|| Error::Settings("invalid terminal font size".into()))?
                    as f32,
            );
        }
        if let Some(family) = value.get("terminal_font_family") {
            let mut names = families(family)
                .ok_or_else(|| Error::Settings("invalid terminal font family".into()))?
                .into_iter();
            // An empty list leaves an empty name, which `validate` refuses.
            font.family = names.next().unwrap_or_default();
            font.fallbacks = names.collect();
        }
        // Keys a build before them ignores, and which in turn never fail the
        // file: a value this build cannot use leaves the default.
        if let Some(names) = present(FALLBACKS).and_then(families)
            && names.len() <= MAX_FALLBACKS
            && names.iter().all(|name| valid_family(name))
        {
            font.fallbacks = names;
        }
        font.cjk = present(CJK)
            .and_then(Value::as_str)
            .filter(|name| valid_family(name))
            .map(str::to_owned);
        if let Some(height) = present(LINE_HEIGHT).and_then(Value::as_f64)
            && LINE_HEIGHTS.contains(&(height as f32))
        {
            font.line_height = height as f32;
        }
        if let Some(weight) = value.get(WEIGHT) {
            font.weight = whole(weight).ok_or_else(|| invalid(WEIGHT))?;
        }
        if let Some(weight) = value.get(BOLD_WEIGHT) {
            font.bold_weight = Some(whole(weight).ok_or_else(|| invalid(BOLD_WEIGHT))?);
        }
        if let Some(features) = value.get(FEATURES) {
            font.features = features
                .as_array()
                .and_then(|list| {
                    let entries = list.iter().map(|entry| entry.as_str().map(str::to_owned));
                    entries.collect()
                })
                .ok_or_else(|| invalid(FEATURES))?;
        }
        if let Some(width) = value.get(CELL_WIDTH) {
            let percent = width.as_f64().map(|factor| (factor * 100.).round());
            font.cell_width = percent
                .filter(|percent| (0.0..=1000.0).contains(percent))
                .map(|percent| percent as u16)
                .ok_or_else(|| invalid(CELL_WIDTH))?;
        }
        font.validate()?;
        Ok(font)
    }

    /// Writes the font's keys. What the defaults say is left out, except the
    /// two keys older builds always wrote.
    pub(super) fn save(&self, document: &mut Map<String, Value>) {
        document.insert("terminal_font_size".into(), Value::from(self.size));
        // One name, always: older builds refuse the file for anything else.
        document.insert(
            "terminal_font_family".into(),
            Value::from(self.family.as_str()),
        );
        let default = Self::default();
        // Two decimals: 0.9, not the 0.8999999761581421 an f32 widens to.
        let height = (f64::from(self.line_height) * 100.).round() / 100.;
        for (key, value) in [
            (
                FALLBACKS,
                (!self.fallbacks.is_empty()).then(|| self.fallbacks.clone().into()),
            ),
            (CJK, self.cjk.as_deref().map(Value::from)),
            (LINE_HEIGHT, (height != 1.).then(|| height.into())),
            (
                WEIGHT,
                (self.weight != default.weight).then(|| self.weight.into()),
            ),
            (BOLD_WEIGHT, self.bold_weight.map(Value::from)),
            (
                FEATURES,
                (!self.features.is_empty()).then(|| self.features.clone().into()),
            ),
            (
                CELL_WIDTH,
                (self.cell_width != default.cell_width)
                    .then(|| (f64::from(self.cell_width) / 100.).into()),
            ),
        ] {
            match value {
                Some(value) => document.insert(key.to_owned(), value),
                None => document.remove(key),
            };
        }
    }
}

fn whole(value: &Value) -> Option<u16> {
    value.as_u64().and_then(|value| u16::try_from(value).ok())
}

/// The names in a string or a list of strings.
fn families(value: &Value) -> Option<Vec<String>> {
    match value {
        Value::String(name) => Some(vec![name.clone()]),
        Value::Array(names) => names
            .iter()
            .map(|name| name.as_str().map(str::to_owned))
            .collect(),
        _ => None,
    }
}

fn valid_family(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
}

fn invalid(key: &str) -> Error {
    Error::Settings(format!("invalid {} ({key})", key.replace('_', " ")))
}
