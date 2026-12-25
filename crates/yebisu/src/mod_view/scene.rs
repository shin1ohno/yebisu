//! An adopted publication's root view as the closed set of boxes this
//! prototype draws. GPUI-free, so it is built on a background task.
mod list;
mod source;
mod style;

pub(crate) use list::List;
pub(crate) use source::Source;
pub(crate) use style::Style;

use super::{
    Error, Result,
    motion::{self, Loop},
    picture::{MAX_SCENE_BYTES, Picture},
    tables::{ON_CLICK, ON_KEY_DOWN},
};
use std::collections::BTreeMap;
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
    Button,
    /// `List` and `VirtualList`: a scrolling column ([`SceneNode::list`]).
    List,
    Image,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SceneNode {
    pub(crate) kind: Kind,
    pub(crate) text: Option<String>,
    /// A picture's asset.
    pub(crate) asset: Option<String>,
    pub(crate) style: Style,
    /// What the manifest says of the rows; `Some` exactly for [`Kind::List`].
    pub(crate) list: Option<List>,
    /// Callback IDs; the event's target is the node index (`Action.target`).
    pub(crate) click: Option<u64>,
    pub(crate) key: Option<u64>,
    pub(crate) children: Vec<usize>,
    /// At most one for a property.
    pub(crate) loops: Vec<Loop>,
}

#[cfg(test)]
thread_local! {
    /// How many publications this thread turned into a scene.
    pub(crate) static DECODED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// One drawable root view. Node indices are the wire's, so an event target
/// names the same node the runner published.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scene {
    pub(crate) source: Source,
    pub(crate) generation: u64,
    pub(crate) pub_rev: u64,
    pub(crate) root: usize,
    pub(crate) nodes: Vec<SceneNode>,
    /// What the host says of each asset, to ask for it and check it by.
    pub(crate) manifests: BTreeMap<String, wire::AssetManifest>,
    /// The assets that arrived; the place of any other stays empty.
    pub(crate) pictures: BTreeMap<String, Picture>,
}

impl Scene {
    /// The first view of `publish` (its root view: the prototype draws no
    /// ChildView). `publish` must already be adopted by `CopyReceiver`, which
    /// checked indices, cycles and limits.
    pub(crate) fn from_publish(source: Source, publish: &wire::Publish) -> Result<Self> {
        #[cfg(test)]
        DECODED.with(|decoded| decoded.set(decoded.get() + 1));
        let view = publish.views_full.first().ok_or(Error::NoView)?;
        let mut nodes = view
            .nodes
            .iter()
            .map(|wire| node(wire, view.generation, &publish.list_manifests))
            .collect::<Result<Vec<_>>>()?;
        let manifests = publish.asset_manifests.iter();
        let manifests: BTreeMap<_, _> = manifests
            .map(|manifest| (manifest.id.clone(), manifest.clone()))
            .collect();
        for node in &mut nodes {
            own_size(node, &manifests);
        }
        Ok(Self {
            source,
            generation: view.generation.0,
            pub_rev: publish.pub_rev.0,
            root: view.root,
            nodes,
            manifests,
            pictures: BTreeMap::new(),
        })
    }

    /// Decodes the bytes of asset `id`, which the receiver checked against its
    /// manifest. Not for the UI thread.
    pub(crate) fn show(&mut self, id: &str, bytes: &[u8]) -> Result<()> {
        let manifest = self.manifests.get(id);
        let manifest = manifest.ok_or_else(|| Error::Picture(format!("no asset {id}")))?;
        let picture = Picture::decode(bytes, manifest, self.room(id))?;
        self.pictures.insert(id.to_owned(), picture);
        Ok(())
    }

    /// What the pictures besides `id` leave for its frames.
    pub(super) fn room(&self, id: &str) -> usize {
        let others = self.pictures.iter().filter(|(shown, _)| *shown != id);
        let taken: usize = others.map(|(_, picture)| picture.bytes()).sum();
        MAX_SCENE_BYTES.saturating_sub(taken)
    }

    pub(crate) fn node(&self, index: usize) -> Option<&SceneNode> {
        self.nodes.get(index)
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
        wire::Component::Button => Kind::Button,
        wire::Component::List | wire::Component::VirtualList => Kind::List,
        wire::Component::Image => Kind::Image,
        other => return Err(Error::UnsupportedComponent(other)),
    })
}

/// A picture is as large as its file says where the mod gave no size: its
/// place is right before its bytes arrive.
fn own_size(node: &mut SceneNode, manifests: &BTreeMap<String, wire::AssetManifest>) {
    let manifest = node.asset.as_ref().and_then(|asset| manifests.get(asset));
    let Some(manifest) = manifest.filter(|_| node.kind == Kind::Image) else {
        return;
    };
    let style = &mut node.style;
    let shape = manifest.width as f32 / manifest.height.max(1) as f32;
    let (width, height) = match (style.width, style.height) {
        (Some(width), None) => (width, width / shape),
        (None, Some(height)) => (height * shape, height),
        (Some(width), Some(height)) => (width, height),
        (None, None) => (manifest.width as f32, manifest.height as f32),
    };
    style.height = Some(height);
    if !(style.full_width || style.fill || style.grow) {
        style.width = Some(width);
    }
}

fn node(
    wire: &wire::Node,
    generation: wire::Counter,
    manifests: &[wire::ListManifest],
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
        asset: wire.asset.as_ref().map(|asset| asset.id.clone()),
        style: Style::default(),
        list,
        click: None,
        key: None,
        children: wire.children.clone(),
        loops: Vec::new(),
    };
    for op in &wire.ops {
        apply(&mut out, op)?;
    }
    Ok(out)
}

fn apply(node: &mut SceneNode, op: &wire::Op) -> Result<()> {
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
        wire::Op::Method { name, args } => match name.as_str() {
            motion::LOOP => {
                let new = Loop::parse(args)?;
                node.loops.retain(|old| old.property != new.property);
                node.loops.push(new);
                Ok(())
            }
            motion::TRANSITION => motion::check_transition(args),
            other => Err(Error::UnsupportedOp(other.into())),
        },
        wire::Op::ActionCallback { name, .. } | wire::Op::Slot { name, .. } => {
            Err(Error::UnsupportedOp(name.clone()))
        }
        wire::Op::StateStyle { name, .. } => Err(Error::UnsupportedOp(format!("{name:?}"))),
    }
}
