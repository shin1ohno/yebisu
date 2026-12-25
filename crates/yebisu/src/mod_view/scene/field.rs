//! An input or text area as the runner last published it. It is drawn here;
//! typing into it needs the line to the runner.
use crate::mod_view::{Error, Result, markdown::hidden};
use std::{collections::BTreeMap, ops::Range, sync::Arc};
use yebisu_mod_wire as wire;

/// The publication's entities by ID.
pub(super) type Entities<'a> = BTreeMap<wire::Counter, &'a wire::EntityCreate>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Field {
    /// What is drawn: the value, dots for a masked one, or the placeholder.
    pub(crate) text: Arc<str>,
    /// `text` is the placeholder.
    pub(crate) empty: bool,
    /// In bytes of `text`.
    pub(crate) caret: usize,
    pub(crate) selected: Option<Range<usize>>,
    pub(crate) readonly: bool,
    /// Long lines wrap; otherwise the field scrolls sideways.
    pub(crate) wrap: bool,
    /// The lines a text area shows at least, 1 for an input.
    pub(crate) rows: usize,
    /// The least and most height of a text area, in points.
    pub(crate) heights: Option<(f32, f32)>,
}

/// The most lines a mod can keep room for.
const ROWS: usize = 100;

impl Field {
    /// The field of `node`, whose entity the receiver checked.
    pub(super) fn of(node: &wire::Node, entities: &Entities<'_>) -> Result<Self> {
        let missing = || Error::UnsupportedComponent(node.component);
        let entity = node.entity.as_ref().and_then(|e| entities.get(&e.id));
        let entity = entity.ok_or_else(missing)?;
        let (wire::EntityState::Input { text, selection }
        | wire::EntityState::Textarea { text, selection }) = &entity.state
        else {
            return Err(missing());
        };
        let one_line = |text: &str| text.replace(['\n', '\r'], " ");
        Ok(match &entity.config {
            wire::EntityConfig::Input {
                placeholder,
                masked,
                readonly,
                ..
            } => Self {
                readonly: *readonly,
                ..Self::reading(&one_line(text), selection, &one_line(placeholder), *masked)
            },
            wire::EntityConfig::Textarea {
                placeholder,
                masked,
                readonly,
                rows,
                min_height,
                max_height,
                wrap,
                ..
            } => Self {
                readonly: *readonly,
                wrap: *wrap,
                rows: (*rows).clamp(1, ROWS),
                heights: Some((
                    super::style::points(*min_height),
                    super::style::points(*max_height),
                )),
                ..Self::reading(text, selection, placeholder, *masked)
            },
            _ => return Err(missing()),
        })
    }

    fn reading(text: &str, selection: &wire::Selection, placeholder: &str, masked: bool) -> Self {
        // Where `offset` is in the dots of a masked text, which has no other
        // trace of what is in it but its length.
        let at = |offset: usize| {
            if masked {
                let before = text.get(..offset).unwrap_or_default();
                before.chars().count() * DOT.len_utf8()
            } else {
                offset
            }
        };
        let selected = at(selection.start)..at(selection.end);
        let shown = if text.is_empty() {
            // What is typed is the person's and stays as it is.
            hidden::shown(placeholder).into()
        } else if masked {
            text.chars().map(|_| DOT).collect::<String>().into()
        } else {
            text.into()
        };
        Self {
            text: shown,
            empty: text.is_empty(),
            caret: match selection.direction {
                wire::Direction::Forward => selected.end,
                wire::Direction::Backward => selected.start,
            },
            selected: (!selected.is_empty()).then_some(selected),
            readonly: false,
            wrap: false,
            rows: 1,
            heights: None,
        }
    }
}

const DOT: char = '•';
