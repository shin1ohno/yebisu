//! A text view's document and options, read from its node.
use super::{Kind, SceneNode, style};
use crate::{
    mod_view::{
        Error, Result,
        markdown::{Budget, Document, Mark, Options},
        tables,
    },
    shell::style::color,
};
use std::sync::Arc;
use yebisu_mod_wire as wire;

/// A highlight whose colour cannot be read.
const MARK: u32 = (color::YELLOW << 8) | 0x59;

/// Text the person can read as formatted, and may select.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextView {
    pub(crate) document: Arc<Document>,
    pub(crate) selectable: bool,
    /// The mod asks for a copy of each selection. The person's own setting
    /// decides.
    pub(crate) copy_on_select: bool,
}

/// The text methods of one node; they are read before its text.
#[derive(Debug, Default)]
pub(super) struct TextOps {
    selectable: bool,
    copy_on_select: bool,
    options: Options,
    marks: Vec<Mark>,
}

impl TextOps {
    /// Reads method `name`, if it is one of a text.
    pub(super) fn method(&mut self, name: &str, args: &[wire::Argument]) -> Result<bool> {
        match name {
            tables::SELECTABLE => self.selectable = flag(name, args)?,
            tables::COPY_ON_SELECT => self.copy_on_select = flag(name, args)?,
            tables::RAW_HTML => self.options.raw_html = flag(name, args)?,
            tables::CODE_BLOCK_BOX => self.options.code_box = flag(name, args)?,
            tables::HIGHLIGHTS => self.marks.extend(args.chunks(3).filter_map(mark)),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Makes the node's text a view, where it is more than plain words.
    pub(super) fn read(self, wire: &wire::Node, node: &mut SceneNode, budget: &mut Budget) {
        let source = wire.text.as_deref().unwrap_or_default();
        let mut document = match (node.kind, wire.text_format) {
            (Kind::TextView, Some(format)) => Document::read(source, format, self.options, budget),
            (Kind::Text, _) if self.selectable || !self.marks.is_empty() => Document::plain(source),
            _ => return,
        };
        document.mark(&self.marks);
        node.text = None;
        node.view = Some(TextView {
            document: Arc::new(document),
            selectable: self.selectable,
            copy_on_select: self.copy_on_select,
        });
    }
}

/// A switch: on without an argument.
pub(super) fn flag(name: &str, args: &[wire::Argument]) -> Result<bool> {
    match args {
        [] => Ok(true),
        [wire::Argument::Bool(on)] => Ok(*on),
        _ => Err(Error::StyleArgument(name.into())),
    }
}

/// Start, end and colour of one highlight. One that names no range is left
/// out; it never hides the text.
fn mark(args: &[wire::Argument]) -> Option<Mark> {
    let at = |arg: &wire::Argument| match arg {
        wire::Argument::Number(v) if *v >= 0. && v.fract() == 0. => Some(*v as usize),
        _ => None,
    };
    let [start, end, color] = args else {
        return None;
    };
    Some(Mark {
        start: at(start)?,
        end: at(end)?,
        color: style::color(std::slice::from_ref(color)).unwrap_or(MARK),
    })
}
