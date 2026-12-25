//! Which values of the terminal font were edited before the settings file was
//! read: those keep the edit, the others take the file's value.
use super::TerminalFont;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Size,
    Family,
    Cjk,
    LineHeight,
    Weight,
    BoldWeight,
    Features,
    CellWidth,
}

/// One value: whether it differs, and copying it from the second font.
struct Field {
    key: Key,
    differs: fn(&TerminalFont, &TerminalFont) -> bool,
    copy: fn(&mut TerminalFont, &TerminalFont),
}

macro_rules! fields {
    ($($key:ident $name:ident),* $(,)?) => {
        &[$(Field {
            key: Key::$key,
            differs: |a, b| a.$name != b.$name,
            copy: |to, from| to.$name.clone_from(&from.$name),
        }),*]
    };
}

const FIELDS: &[Field] = fields![
    Size size,
    Family family,
    // A list in the file is one choice: a new family leaves none of it.
    Family fallbacks,
    Cjk cjk,
    LineHeight line_height,
    Weight weight,
    BoldWeight bold_weight,
    Features features,
    CellWidth cell_width,
];

/// One flag per `FIELDS` entry.
#[derive(Default)]
pub(crate) struct Edits([bool; FIELDS.len()]);

impl Edits {
    /// Choosing the value already shown is an edit too.
    pub(crate) fn mark(&mut self, key: Key) {
        for (edited, field) in self.0.iter_mut().zip(FIELDS) {
            *edited |= field.key == key;
        }
    }

    pub(crate) fn track(&mut self, old: &TerminalFont, new: &TerminalFont) {
        let differs = FIELDS.iter().filter(|field| (field.differs)(old, new));
        for field in differs {
            self.mark(field.key);
        }
    }

    pub(crate) fn merge(&self, draft: &mut TerminalFont, loaded: &TerminalFont) {
        for (edited, field) in self.0.iter().zip(FIELDS) {
            if !edited {
                (field.copy)(draft, loaded);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn has(&self, key: Key) -> bool {
        self.0
            .iter()
            .zip(FIELDS)
            .any(|(edited, field)| *edited && field.key == key)
    }
}
