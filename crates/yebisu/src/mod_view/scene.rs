//! An adopted publication's root view as the closed set of boxes this
//! prototype draws. GPUI-free, so it is built on a background task.
mod field;
mod list;
mod merge;
mod source;
mod style;
mod text;

pub(crate) use field::Field;
pub(crate) use list::List;
pub(crate) use merge::Run;
pub(crate) use source::Source;
pub(crate) use style::Style;
pub(crate) use text::TextView;

use super::{
    Error, Result,
    markdown::{Budget, Document},
    tables::{CONTENT, ON_CLICK, ON_KEY_DOWN, SCROLL_X, SCROLL_Y, SCROLLABLE, TRIGGER},
};
use yebisu_mod_wire as wire;

/// The components the prototype draws; every other one is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Div,
    /// `HFlex`: children left to right.
    Row,
    /// `VFlex`: children top to bottom.
    Column,
    Text,
    /// Markdown or HTML ([`SceneNode::view`]).
    TextView,
    Button,
    /// `List` and `VirtualList`: a scrolling column ([`SceneNode::list`]).
    List,
    /// `Input`, `NumberInput` and `Textarea` ([`SceneNode::field`]).
    Field,
    /// Its trigger ([`SceneNode::trigger`]) and nothing around it: a box of
    /// its own would not take the trigger's flex size. The card itself is
    /// not drawn yet.
    HoverCard,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SceneNode {
    pub(crate) kind: Kind,
    pub(crate) text: Option<String>,
    /// The coloured parts of `text`, where several text nodes became one;
    /// their lengths add up to the text's.
    pub(crate) runs: Vec<Run>,
    /// Formatted or selectable text; `text` is then empty.
    pub(crate) view: Option<TextView>,
    pub(crate) style: Style,
    /// What the manifest says of the rows; `Some` exactly for [`Kind::List`].
    pub(crate) list: Option<List>,
    pub(crate) field: Option<Field>,
    /// The node a [`Kind::HoverCard`] is drawn as.
    pub(crate) trigger: Option<usize>,
    /// Callback IDs; the event's target is the node index (`Action.target`).
    pub(crate) click: Option<u64>,
    pub(crate) key: Option<u64>,
    pub(crate) children: Vec<usize>,
}

impl SceneNode {
    /// Whether a tap gives the node the region's keys.
    pub(crate) fn takes_keys(&self) -> bool {
        self.key.is_some() || self.field.as_ref().is_some_and(|field| !field.readonly)
    }
}

/// One drawable root view. Node indices are the wire's, so an event target
/// names the same node the runner published; nodes made here (`merge`) come
/// after them and have no callback.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scene {
    pub(crate) source: Source,
    pub(crate) generation: u64,
    pub(crate) pub_rev: u64,
    pub(crate) root: usize,
    pub(crate) nodes: Vec<SceneNode>,
}

impl Scene {
    /// The first view of `publish` (its root view: the prototype draws no
    /// ChildView). `publish` must already be adopted by `CopyReceiver`, which
    /// checked indices, cycles and limits.
    pub(crate) fn from_publish(source: Source, publish: &wire::Publish) -> Result<Self> {
        let view = publish.views_full.first().ok_or(Error::NoView)?;
        let entities = publish.entities_full.iter();
        let mut reader = Reader {
            generation: view.generation,
            manifests: &publish.list_manifests,
            entities: entities.map(|entity| (entity.r#ref.id, entity)).collect(),
            budget: Budget::default(),
        };
        let mut nodes = view
            .nodes
            .iter()
            .map(|wire| reader.node(wire))
            .collect::<Result<Vec<_>>>()?;
        merge::texts(&mut nodes);
        Ok(Self {
            source,
            generation: view.generation.0,
            pub_rev: publish.pub_rev.0,
            root: view.root,
            nodes,
        })
    }

    pub(crate) fn node(&self, index: usize) -> Option<&SceneNode> {
        self.nodes.get(index)
    }

    /// The document of text view `index`.
    pub(crate) fn document(&self, index: usize) -> Option<&Document> {
        let view = self.node(index)?.view.as_ref()?;
        Some(&view.document)
    }

    /// Whether the same runner published `other` after this scene. A runner
    /// never reuses a generation, so an older one is an older publication.
    pub(crate) fn precedes(&self, other: &Self) -> bool {
        self.source == other.source
            && (self.generation, self.pub_rev) < (other.generation, other.pub_rev)
    }
}

fn kind(component: wire::Component) -> Result<Kind> {
    Ok(match component {
        wire::Component::Div => Kind::Div,
        wire::Component::HFlex => Kind::Row,
        wire::Component::VFlex => Kind::Column,
        wire::Component::Text => Kind::Text,
        wire::Component::TextView => Kind::TextView,
        wire::Component::Button => Kind::Button,
        wire::Component::List | wire::Component::VirtualList => Kind::List,
        wire::Component::Input | wire::Component::NumberInput | wire::Component::Textarea => {
            Kind::Field
        }
        wire::Component::HoverCard => Kind::HoverCard,
        other => return Err(Error::UnsupportedComponent(other)),
    })
}

/// Reads the nodes of one view.
struct Reader<'a> {
    generation: wire::Counter,
    manifests: &'a [wire::ListManifest],
    entities: field::Entities<'a>,
    /// What the text of all its views may still take.
    budget: Budget,
}

impl Reader<'_> {
    fn node(&mut self, wire: &wire::Node) -> Result<SceneNode> {
        let kind = kind(wire.component)?;
        let list = (kind == Kind::List)
            .then(|| List::of(wire, self.generation, self.manifests))
            .transpose()?;
        let field = (kind == Kind::Field)
            .then(|| Field::of(wire, &self.entities))
            .transpose()?;
        let mut out = SceneNode {
            kind,
            text: wire.text.clone(),
            runs: Vec::new(),
            view: None,
            style: Style::default(),
            list,
            field,
            trigger: None,
            click: None,
            key: None,
            children: wire.children.clone(),
        };
        let mut text = text::TextOps::default();
        for op in &wire.ops {
            apply(&mut out, &mut text, op)?;
        }
        text.read(wire, &mut out, &mut self.budget);
        if kind == Kind::HoverCard {
            out.trigger = out.trigger.or(out.children.first().copied());
        }
        Ok(out)
    }
}

fn apply(node: &mut SceneNode, text: &mut text::TextOps, op: &wire::Op) -> Result<()> {
    match op {
        wire::Op::NullaryStyle { name, .. } => node.style.nullary(name),
        wire::Op::ParamStyle { name, args } => node.style.param(name, args),
        wire::Op::Callback { name, id } => {
            match name.as_str() {
                ON_CLICK => node.click = Some(id.0),
                ON_KEY_DOWN => node.key = Some(id.0),
                other => return Err(Error::UnsupportedOp(other.into())),
            }
            Ok(())
        }
        wire::Op::Method { name, args } => {
            match name.as_str() {
                SCROLL_X => node.style.scroll_x = true,
                SCROLL_Y => node.style.scroll_y = true,
                SCROLLABLE => node.style.scroll_y = text::flag(name, args)?,
                other if text.method(other, args)? => {}
                other => return Err(Error::UnsupportedOp(other.into())),
            }
            Ok(())
        }
        wire::Op::Slot { name, node: slot } if node.kind == Kind::HoverCard => {
            match name.as_str() {
                TRIGGER => node.trigger = Some(*slot),
                CONTENT => {}
                other => return Err(Error::UnsupportedOp(other.into())),
            }
            Ok(())
        }
        wire::Op::ActionCallback { name, .. } | wire::Op::Slot { name, .. } => {
            Err(Error::UnsupportedOp(name.clone()))
        }
        wire::Op::StateStyle { name, .. } => Err(Error::UnsupportedOp(format!("{name:?}"))),
    }
}
