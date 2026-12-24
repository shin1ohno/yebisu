//! An adopted publication's root view as the closed set of boxes this
//! prototype draws. GPUI-free, so it is built on a background task.
mod list;
mod merge;
mod source;
mod style;
mod text;

pub(crate) use list::List;
pub(crate) use merge::Run;
pub(crate) use source::Source;
pub(crate) use style::Style;
pub(crate) use text::TextView;

use super::{
    Error, Result,
    markdown::{Budget, Document},
    tables::{ON_CLICK, ON_KEY_DOWN, SCROLL_X, SCROLL_Y, SCROLLABLE},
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
    /// Callback IDs; the event's target is the node index (`Action.target`).
    pub(crate) click: Option<u64>,
    pub(crate) key: Option<u64>,
    pub(crate) children: Vec<usize>,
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
        let mut budget = Budget::default();
        let mut nodes = view
            .nodes
            .iter()
            .map(|wire| node(wire, view.generation, &publish.list_manifests, &mut budget))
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
        other => return Err(Error::UnsupportedComponent(other)),
    })
}

fn node(
    wire: &wire::Node,
    generation: wire::Counter,
    manifests: &[wire::ListManifest],
    budget: &mut Budget,
) -> Result<SceneNode> {
    let kind = kind(wire.component)?;
    let list = if kind == Kind::List {
        Some(List::of(wire, generation, manifests)?)
    } else {
        None
    };
    let mut out = SceneNode {
        kind,
        text: wire.text.clone(),
        runs: Vec::new(),
        view: None,
        style: Style::default(),
        list,
        click: None,
        key: None,
        children: wire.children.clone(),
    };
    let mut text = text::TextOps::default();
    for op in &wire.ops {
        apply(&mut out, &mut text, op)?;
    }
    text.read(wire, &mut out, budget);
    Ok(out)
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
        wire::Op::ActionCallback { name, .. } | wire::Op::Slot { name, .. } => {
            Err(Error::UnsupportedOp(name.clone()))
        }
        wire::Op::StateStyle { name, .. } => Err(Error::UnsupportedOp(format!("{name:?}"))),
    }
}
