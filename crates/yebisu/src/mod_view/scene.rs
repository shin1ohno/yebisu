//! An adopted publication's root view as the closed set of boxes this
//! prototype draws. GPUI-free, so it is built on a background task.
mod field;
mod list;
mod look;
mod merge;
mod picture;
mod same;
mod shape;
mod source;
mod style;
mod text;
mod tint;
mod window;

pub(crate) use field::Field;
pub(crate) use list::{List, ScrollRequest};
pub(crate) use look::{Look, unknown};
pub(crate) use merge::Run;
pub(crate) use picture::{Asset, Picture};
pub(crate) use same::Same;
pub(crate) use shape::{Shape, Spot, Step};
pub(crate) use source::Source;
pub(crate) use style::Style;
pub(crate) use text::TextView;
#[cfg(test)]
pub(crate) use tint::{VISIBLE, over};
pub(crate) use window::ModWindow;

use super::{
    Error, Result, depth,
    markdown::{Budget, Document, hidden::shown},
    motion::{self, Loop},
    tables::{
        CONTENT, GROUP_HOVER, ON_CLICK, ON_HOVER, ON_KEY_DOWN, ON_SIZE_CHANGE, ON_TEXT_LAYOUT,
        OVERLAY_WINDOW, SCROLL_X, SCROLL_Y, SCROLLABLE, TRIGGER,
    },
};
use yebisu_mod_wire as wire;

/// What the prototype draws of a component; the others are placeholders.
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
    /// A picture of the mod ([`Look::picture`]).
    Image,
    /// A picture in the text colour around it.
    Svg,
    /// Lines and filled areas ([`Look::shape`]).
    Path,
    /// A component yebisu cannot draw: its name stands in its place, and the
    /// rest of the view stays.
    Unknown(wire::Component),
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
    pub(crate) look: Look,
    pub(crate) hover: Option<u64>,
    /// Wants the node's size, and the layout of its text.
    pub(crate) size: Option<u64>,
    pub(crate) layout: Option<u64>,
    /// The only ID of a node that lasts over publications.
    pub(crate) entity: Option<wire::EntityRef>,
    pub(crate) children: Vec<usize>,
    /// What moves of it, at most one for a property (`motion.rs`).
    pub(crate) loops: Vec<Loop>,
}

#[cfg(test)]
thread_local! {
    /// How many publications this thread turned into a scene.
    pub(crate) static DECODED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
    /// The ID of its view, the same over publications.
    pub(crate) view: u64,
    pub(crate) generation: u64,
    pub(crate) pub_rev: u64,
    pub(crate) root: usize,
    pub(crate) nodes: Vec<SceneNode>,
    /// The windows the mod opened over the terminal.
    pub(crate) windows: Vec<ModWindow>,
}

impl Scene {
    /// The first view of `publish` (its root view: the prototype draws no
    /// ChildView). `publish` must already be adopted by `CopyReceiver`, which
    /// checked indices, cycles and limits.
    pub(crate) fn from_publish(source: Source, publish: &wire::Publish) -> Result<Self> {
        #[cfg(test)]
        DECODED.with(|decoded| decoded.set(decoded.get() + 1));
        let view = publish.views_full.first().ok_or(Error::NoView)?;
        let mut scene = Self::of_view(source, publish, view)?;
        scene.windows = window::windows(&scene.source, publish)?;
        Ok(scene)
    }

    fn of_view(source: Source, publish: &wire::Publish, view: &wire::ViewSnapshot) -> Result<Self> {
        let entities = publish.entities_full.iter();
        let mut reader = Reader {
            generation: view.generation,
            manifests: &publish.list_manifests,
            entities: entities.map(|entity| (entity.r#ref.id, entity)).collect(),
            budget: Budget::default(),
            assets: &publish.asset_manifests,
            shapes: shape::Limits::default(),
        };
        let mut nodes = view
            .nodes
            .iter()
            .zip(shape::places(view))
            .map(|(wire, places)| reader.node(wire, places))
            .collect::<Result<Vec<_>>>()?;
        shape::batches(&mut nodes);
        let mut scene = Self {
            source,
            view: view.view_ref.id.0,
            generation: view.generation.0,
            pub_rev: publish.pub_rev.0,
            root: view.root,
            nodes,
            windows: Vec::new(),
        };
        tint::diff_rows(&mut scene);
        merge::texts(&mut scene.nodes);
        // Last: what is made of nodes in each other is made by now.
        depth::flatten(&mut scene.nodes, scene.root);
        Ok(scene)
    }

    pub(crate) fn node(&self, index: usize) -> Option<&SceneNode> {
        self.nodes.get(index)
    }

    /// The document of text view `index`.
    pub(crate) fn document(&self, index: usize) -> Option<&Document> {
        let view = self.node(index)?.view.as_ref()?;
        Some(&view.document)
    }
}

fn kind(component: wire::Component) -> Kind {
    match component {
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
        wire::Component::Image => Kind::Image,
        wire::Component::Svg => Kind::Svg,
        wire::Component::Path => Kind::Path,
        other => Kind::Unknown(other),
    }
}

/// Reads the nodes of one view.
struct Reader<'a> {
    generation: wire::Counter,
    manifests: &'a [wire::ListManifest],
    entities: field::Entities<'a>,
    /// What the text of all its views may still take.
    budget: Budget,
    assets: &'a [wire::AssetManifest],
    /// What the shapes may still take.
    shapes: shape::Limits,
}

impl Reader<'_> {
    /// Reads a node that is drawn in `places` places.
    fn node(&mut self, wire: &wire::Node, places: usize) -> Result<SceneNode> {
        let kind = kind(wire.component);
        let list = (kind == Kind::List)
            .then(|| List::of(wire, self.generation, self.manifests, &self.entities))
            .transpose()?;
        let field = (kind == Kind::Field)
            .then(|| Field::of(wire, &self.entities))
            .transpose()?;
        let mut out = SceneNode {
            kind,
            text: wire.text.as_deref().map(|text| shown(text).into_owned()),
            runs: Vec::new(),
            view: None,
            style: Style::default(),
            list,
            field,
            trigger: None,
            click: None,
            key: None,
            look: Look {
                picture: matches!(kind, Kind::Image | Kind::Svg)
                    .then(|| Picture::of(wire, self.assets)),
                shape: (kind == Kind::Path).then(Shape::default),
                ..Look::default()
            },
            hover: None,
            size: None,
            layout: None,
            entity: wire.entity.clone(),
            children: wire.children.clone(),
            loops: Vec::new(),
        };
        let mut text = text::TextOps::default();
        for op in &wire.ops {
            match apply(&mut out, &mut text, op) {
                // Its name is drawn, whatever it was told to look like.
                Err(_) if matches!(kind, Kind::Unknown(_)) => {}
                applied => applied?,
            }
        }
        shape::finish(&mut out, places, &mut self.shapes);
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
                ON_HOVER => node.hover = Some(id.0),
                ON_SIZE_CHANGE => node.size = Some(id.0),
                ON_TEXT_LAYOUT => node.layout = Some(id.0),
                other => return Err(Error::UnsupportedOp(other.into())),
            }
            Ok(())
        }
        wire::Op::Method { name, args } => {
            match name.as_str() {
                SCROLL_X => node.style.scroll_x = true,
                SCROLL_Y => node.style.scroll_y = true,
                SCROLLABLE => node.style.scroll_y = text::flag(name, args)?,
                motion::LOOP => {
                    let new = Loop::parse(args)?;
                    node.loops.retain(|old| old.property != new.property);
                    node.loops.push(new);
                }
                motion::TRANSITION => motion::check_transition(args)?,
                other if text.method(other, args)? => {}
                other if node.look.method(other, args)? => {}
                // Read with the root of its view (`window::windows`).
                OVERLAY_WINDOW => {}
                other => return Err(Error::UnsupportedOp(other.into())),
            }
            Ok(())
        }
        wire::Op::Slot { name, node: style } if name == GROUP_HOVER => {
            node.look.group_hover = Some(*style);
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
        wire::Op::StateStyle { name, node: style } => {
            node.look.state(*name, *style);
            Ok(())
        }
    }
}
