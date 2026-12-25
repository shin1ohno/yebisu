//! What a node has beyond its box and text: a label, the styles of its
//! states, a picture or a shape.
use super::{Kind, Picture, SceneNode, Shape};
use crate::mod_view::{Error, Result, markdown::hidden::shown, tables};
use yebisu_mod_wire as wire;

/// The longest label and group name read, in bytes.
const WORDS: usize = 4_096;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Look {
    /// What a screen reader says of the node (`accessibility_label`).
    pub(crate) label: Option<String>,
    /// The nodes whose style this one takes under the pointer and while it is
    /// pressed.
    pub(crate) hover: Option<usize>,
    pub(crate) active: Option<usize>,
    /// The group this node leads; on a group-hover style, the group it
    /// follows. The nameless group is the empty name.
    pub(crate) group: Option<String>,
    /// The node whose style this one takes while the pointer is over its
    /// group.
    pub(crate) group_hover: Option<usize>,
    pub(crate) picture: Option<Picture>,
    pub(crate) shape: Option<Shape>,
    /// The shapes a node made by `shape::batches` draws, in order.
    pub(crate) batch: Vec<usize>,
}

impl Look {
    /// Reads method `name`, if it belongs here.
    pub(super) fn method(&mut self, name: &str, args: &[wire::Argument]) -> Result<bool> {
        match name {
            tables::LABEL => self.label = Some(shown(&words(name, args)?).into_owned()),
            tables::GROUP => {
                self.group = Some(if args.is_empty() {
                    String::new()
                } else {
                    words(name, args)?
                });
            }
            tables::IMAGE_RENDERING => {
                let pixelated = words(name, args)? == "pixelated";
                if let Some(picture) = &mut self.picture {
                    picture.pixelated = pixelated;
                }
            }
            _ => {
                return Ok(match &mut self.shape {
                    Some(shape) => shape.method(name, args),
                    None => false,
                });
            }
        }
        Ok(true)
    }

    pub(super) fn state(&mut self, name: wire::StateStyle, node: usize) {
        match name {
            wire::StateStyle::Hover => self.hover = Some(node),
            wire::StateStyle::Active => self.active = Some(node),
            // The region shows no focus of a node of its own yet.
            wire::StateStyle::Focus => {}
        }
    }
}

impl SceneNode {
    /// What a screen reader says of the node and what it is, for a node that
    /// says anything.
    pub(crate) fn spoken(&self) -> Option<(gpui::Role, String)> {
        let label = self.look.label.clone();
        let own = || label.clone().or_else(|| self.text.clone());
        let (role, words) = match self.kind {
            Kind::Button => (gpui::Role::Button, Some(own().unwrap_or_default())),
            Kind::Text | Kind::TextView => {
                let read = || Some(self.view.as_ref()?.document.words(WORDS));
                (gpui::Role::Label, own().or_else(read))
            }
            Kind::Image => (
                gpui::Role::Image,
                Some(own().unwrap_or_else(|| "Image".into())),
            ),
            Kind::Svg => (gpui::Role::Image, own()),
            Kind::Field => (gpui::Role::TextInput, own()),
            Kind::Unknown(component) => (gpui::Role::Label, Some(unknown(component))),
            // A row whose texts became one line.
            _ if label.is_none() => (gpui::Role::Label, self.text.clone()),
            _ => (gpui::Role::Group, label),
        };
        words.map(|words| (role, words))
    }
}

/// The words in the place of a component yebisu cannot draw.
pub(crate) fn unknown(component: wire::Component) -> String {
    let mut name = String::new();
    for letter in format!("{component:?}").chars() {
        if letter.is_uppercase() && !name.is_empty() {
            name.push(' ');
            name.extend(letter.to_lowercase());
        } else {
            name.push(letter);
        }
    }
    format!("{name} is not shown yet")
}

fn words(name: &str, args: &[wire::Argument]) -> Result<String> {
    match args {
        [wire::Argument::Text(text)] => {
            let end = text.floor_char_boundary(WORDS);
            Ok(text.get(..end).unwrap_or_default().to_owned())
        }
        _ => Err(Error::StyleArgument(name.into())),
    }
}
