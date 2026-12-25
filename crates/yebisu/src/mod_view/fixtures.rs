//! Fixture publications for the spike. Each one is encoded and adopted by the
//! real `CopyReceiver`, so only what the renderer's receiving rules accept is
//! ever drawn. `YEBISU_MOD_FIXTURE` picks one in a running app (QA).
mod files;
mod gallery;

pub(crate) use files::fetch;
#[cfg(test)]
pub(crate) use files::{manifest, picture};
#[cfg(test)]
pub(crate) use gallery::{overlay_window, shape};

use super::{Error, Result, Scene, scene::Source, tables};
use yebisu_mod_renderer::{ClientHandshake, CopyReceiver, SharedScopes};
use yebisu_mod_wire as wire;
use yebisu_mod_wire::{Argument, Component, Counter, Op};

/// The rows of [`Fixture::List`] and the height of each.
const LIST_ROWS: usize = 30;
const LIST_ROW: f64 = 24.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fixture {
    /// A count and two buttons (+1, Reset).
    Counter,
    /// Three fixed-width status cells, no callbacks.
    Status,
    /// A label, a key-accepting field and a Send button.
    Form,
    /// A button inside a tappable padded box inside a padded box.
    Nested,
    /// A list of 30 rows.
    List,
    /// 600 rows of a label and a value (issue 1024); not in `ALL`.
    #[cfg(test)]
    Large,
    /// Markdown the person can select and copy.
    Text,
    /// Pictures, styles under the pointer, shapes and a window.
    Gallery,
}

/// What [`Fixture::Text`] draws.
const TEXT: &str = "# Release notes

Some **bold**, *italic* and `code`, and [a link](https://example.com/notes).

- one
  - two, a longer item that wraps in a narrow region
1. first

| Key | What it does |
|---|---|
| ⌘C | copies the selected text, also from one cell of a table |

```rust
let answer = 42; // a long line scrolls inside its own block
```

> quoted, with ![a picture](docs/picture.png)
";

impl Fixture {
    pub(crate) const ALL: [Fixture; 7] = [
        Fixture::Counter,
        Fixture::Status,
        Fixture::Form,
        Fixture::Nested,
        Fixture::List,
        Fixture::Text,
        Fixture::Gallery,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Fixture::Counter => "counter",
            Fixture::Status => "status",
            Fixture::Form => "form",
            Fixture::Nested => "nested",
            Fixture::List => "list",
            #[cfg(test)]
            Fixture::Large => "large",
            Fixture::Text => "text",
            Fixture::Gallery => "gallery",
        }
    }

    pub(crate) fn from_name(name: &str) -> Result<Self> {
        #[cfg(test)]
        if name == Fixture::Large.name() {
            return Ok(Fixture::Large);
        }
        Self::ALL
            .into_iter()
            .find(|f| f.name() == name)
            .ok_or_else(|| Error::UnknownFixture(name.into()))
    }

    /// The root view's nodes, root first.
    pub(crate) fn nodes(self) -> Result<Vec<wire::Node>> {
        Ok(match self {
            Fixture::Counter => vec![
                with(
                    Component::VFlex,
                    None,
                    &[1, 2],
                    vec![style("size_full")?, dim("p", 12.), dim("gap", 8.)],
                ),
                with(Component::Text, Some("Count 3"), &[], vec![dim("h", 24.)]),
                with(
                    Component::HFlex,
                    None,
                    &[3, 4],
                    vec![dim("gap", 8.), dim("h", 44.)],
                ),
                button("+1", 96., 44., 7),
                button("Reset", 96., 44., 8),
            ],
            Fixture::Status => vec![
                with(
                    Component::HFlex,
                    None,
                    &[1, 2, 3],
                    vec![
                        style("size_full")?,
                        style("items_center")?,
                        dim("p", 4.),
                        dim("gap", 4.),
                    ],
                ),
                cell("CPU 3%"),
                cell("MEM 41%"),
                cell("NET 1.2M"),
            ],
            Fixture::Form => vec![
                with(
                    Component::VFlex,
                    None,
                    &[1, 2, 4],
                    vec![style("size_full")?, dim("p", 8.), dim("gap", 6.)],
                ),
                with(Component::Text, Some("Name"), &[], vec![dim("h", 20.)]),
                with(
                    Component::Div,
                    None,
                    &[3],
                    vec![
                        style("w_full")?,
                        dim("h", 36.),
                        rgb("bg", 0x22_2633),
                        callback(tables::ON_CLICK, 11),
                        callback(tables::ON_KEY_DOWN, 12),
                    ],
                ),
                with(Component::Text, Some("type here"), &[], vec![dim("h", 20.)]),
                button("Send", 80., 36., 13),
            ],
            Fixture::Nested => vec![
                with(
                    Component::Div,
                    None,
                    &[1],
                    vec![style("size_full")?, dim("p", 16.)],
                ),
                with(
                    Component::Div,
                    None,
                    &[2],
                    vec![
                        dim("p", 8.),
                        rgb("bg", 0x1B_1F2A),
                        callback(tables::ON_CLICK, 20),
                    ],
                ),
                button("Deep", 64., 32., 21),
            ],
            Fixture::List => {
                let rows: Vec<usize> = (2..2 + LIST_ROWS).collect();
                let mut nodes = vec![
                    with(Component::VFlex, None, &[1], vec![style("size_full")?]),
                    with(Component::List, None, &rows, vec![]),
                ];
                nodes.extend((1..=LIST_ROWS).map(|row| {
                    let label = format!("Row {row}");
                    with(Component::Text, Some(&label), &[], vec![dim("h", LIST_ROW)])
                }));
                nodes
            }
            #[cfg(test)]
            Fixture::Large => {
                let rows = (0..600).map(|row| 1 + row * 3).collect::<Vec<_>>();
                let column = vec![style("size_full")?];
                let mut nodes = vec![with(Component::VFlex, None, &rows, column)];
                for row in rows {
                    let line = vec![dim("h", 28.)];
                    nodes.push(with(Component::HFlex, None, &[row + 1, row + 2], line));
                    nodes.push(cell("label"));
                    nodes.push(cell("value"));
                }
                nodes
            }
            Fixture::Text => {
                let mut text = with(
                    Component::TextView,
                    Some(TEXT),
                    &[],
                    vec![
                        style("size_full")?,
                        dim("p", 12.),
                        method(tables::SELECTABLE, vec![]),
                        method(tables::COPY_ON_SELECT, vec![]),
                        method(tables::SCROLLABLE, vec![]),
                    ],
                );
                text.text_format = Some(wire::TextFormat::Markdown);
                vec![text]
            }
            Fixture::Gallery => gallery::nodes()?,
        })
    }

    /// The fixture as publication `pub_rev` of view generation 1.
    pub(crate) fn publish(self, pub_rev: u64) -> Result<wire::Publish> {
        let publish = publication(pub_rev, 1, self.nodes()?)?;
        match self {
            Fixture::List => with_list(
                publish,
                1,
                wire::ListKind::Uniform,
                LIST_ROWS,
                wire::ListSizes::Estimate(LIST_ROW),
            ),
            Fixture::Gallery => gallery::finish(publish),
            _ => Ok(publish),
        }
    }

    /// Encodes, adopts and converts the fixture in a fresh session.
    pub(crate) fn adopt(self) -> Result<Scene> {
        self.adopt_as("fixture")
    }

    /// The same, as the mod `name`.
    pub(crate) fn adopt_as(self, name: &str) -> Result<Scene> {
        Session::named(name)?.adopt(self.publish(1)?)
    }
}

/// One renderer session for one copy: the handshake values, the receiver and
/// its host and application ledgers.
pub(crate) struct Session {
    receiver: CopyReceiver,
    context: wire::ReceiveContext,
    name: String,
    tables: wire::ValidationTables,
    host: wire::ResourceLedger,
    app: wire::ResourceLedger,
}

impl Session {
    pub(crate) fn new() -> Result<Self> {
        Self::named("fixture")
    }

    /// The session of the one copy of mod `name`.
    pub(crate) fn named(name: &str) -> Result<Self> {
        Self::of_copy(name, name)
    }

    /// The session of the copy `copy_id` of mod `name`.
    pub(crate) fn of_copy(copy_id: &str, name: &str) -> Result<Self> {
        let tables = tables();
        let limits = wire::NegotiatedLimits::default();
        let nonce = id(9)?;
        let copy = wire::CopyInfo {
            id: copy_id.into(),
            incarnation: id(3)?,
            r#mod: wire::ModIdentity {
                location: wire::ModLocation::HerdrApp,
                name: name.into(),
            },
        };
        let handshake = ClientHandshake::new(
            "ipad".into(),
            nonce.clone(),
            tables.digests()?,
            Vec::new(),
            limits.clone(),
        )?;
        let negotiated = handshake.accept(&wire::HelloAck {
            nonce,
            protocol: wire::PROTOCOL,
            serve: wire::ServeVersion {
                version: "0.1.0".into(),
                commit: "fixture".into(),
            },
            boot: id(1)?,
            epoch: id(2)?,
            limits: limits.clone(),
            copies: vec![copy.clone()],
        })?;
        let context =
            negotiated.context("SHA256:fixture".into(), "ipad".into(), &copy, Counter(1))?;
        Ok(Self {
            receiver: CopyReceiver::new(context.clone(), limits.clone(), tables.clone())?,
            context,
            name: name.into(),
            tables,
            host: wire::ResourceLedger::negotiated(&limits)?,
            app: wire::ResourceLedger::negotiated(&limits)?,
        })
    }

    /// The bytes the line would carry for `publish`.
    pub(crate) fn encode(&self, publish: wire::Publish) -> Result<Vec<u8>> {
        self.encode_with(publish, &self.tables)
    }

    /// The bytes a runner with reflection tables `tables` would send.
    pub(crate) fn encode_with(
        &self,
        publish: wire::Publish,
        tables: &wire::ValidationTables,
    ) -> Result<Vec<u8>> {
        let seq = publish.pub_rev.0;
        let envelope = wire::Envelope::new(
            self.context.session.clone(),
            self.context.scope.clone(),
            self.context.owner_fence,
            format!("message-{seq}"),
            Counter(seq),
            publish,
        );
        Ok(wire::encode_publish(&envelope, tables)?)
    }

    /// Adopts encoded bytes and converts the adopted root view.
    pub(crate) fn adopt_bytes(&mut self, bytes: &[u8]) -> Result<Scene> {
        let mut scopes = SharedScopes {
            host: &mut self.host,
            app: &mut self.app,
        };
        let source = Source::of(self.receiver.context(), &self.name);
        match self.receiver.adopt_bytes(bytes, &mut scopes) {
            Ok(adopted) => Scene::from_publish(source, adopted),
            Err(error) => Err(named(error, bytes, &self.tables)),
        }
    }

    pub(crate) fn adopt(&mut self, publish: wire::Publish) -> Result<Scene> {
        if let Some(error) = too_many_rows(&publish) {
            return Err(error);
        }
        let bytes = self.encode(publish)?;
        self.adopt_bytes(&bytes)
    }
}

/// The receiver refuses a longer list by the name of its limit alone.
fn too_many_rows(publish: &wire::Publish) -> Option<Error> {
    let rows = publish.list_manifests.iter().map(|list| list.item_count);
    let most = rows.max().filter(|&rows| rows > wire::limits::LIST_ITEMS)?;
    Some(Error::TooManyRows(most))
}

/// The receiver refuses an operation outside its tables without its name.
/// The bytes passed its size limit by then, so they are read again for it.
fn named(
    error: yebisu_mod_renderer::Error,
    bytes: &[u8],
    tables: &wire::ValidationTables,
) -> Error {
    if matches!(
        error,
        yebisu_mod_renderer::Error::Wire(wire::Error::Unknown(_) | wire::Error::Limit(_))
    ) && let Ok(envelope) = serde_json::from_slice::<wire::Envelope<wire::Publish>>(bytes)
    {
        if let Some(error) = too_many_rows(&envelope.body) {
            return error;
        }
        if let Some(name) = tables::unlisted_op(&envelope.body, tables) {
            return Error::UnsupportedOp(name.into());
        }
    }
    error.into()
}

/// Makes node `index` of the one view the list named `list`: its manifest and its
/// scroll entity.
pub(crate) fn with_list(
    mut publish: wire::Publish,
    index: usize,
    kind: wire::ListKind,
    item_count: usize,
    sizes_or_estimate: wire::ListSizes,
) -> Result<wire::Publish> {
    let scroll = wire::EntityRef {
        id: Counter(2),
        incarnation: id(3)?,
        kind: wire::EntityKind::VirtualScroll,
    };
    publish.entities_full.push(wire::EntityCreate {
        r#ref: scroll.clone(),
        rev: Counter(1),
        config: wire::EntityConfig::VirtualScroll {},
        state: wire::EntityState::VirtualScroll {
            offset: wire::Point { x: 0., y: 0. },
            anchor_key: String::new(),
            anchor_index: 0,
            content_rev: Counter(1),
            request: None,
        },
        subscriptions: wire::Subscriptions {
            rev: Counter(1),
            events: Vec::new(),
        },
    });
    for view in &mut publish.views_full {
        if let Some(node) = view.nodes.get_mut(index) {
            node.entity = Some(scroll.clone());
            node.list_id = Some("list".into());
        }
        publish.list_manifests.push(wire::ListManifest {
            list_id: "list".into(),
            content_rev: Counter(1),
            kind,
            item_count,
            sizes_or_estimate: sizes_or_estimate.clone(),
            handler_generation: view.generation,
        });
    }
    Ok(publish)
}

/// Gives node `index` of the one view the input or text area `config` with
/// `text` in it and the caret at its end. Each call adds an entity.
pub(crate) fn with_field(
    mut publish: wire::Publish,
    index: usize,
    config: wire::EntityConfig,
    text: &str,
) -> Result<wire::Publish> {
    let text = text.to_owned();
    let selection = wire::Selection {
        start: text.len(),
        end: text.len(),
        direction: wire::Direction::Forward,
    };
    let (kind, state) = match config {
        wire::EntityConfig::Input { .. } => (
            wire::EntityKind::Input,
            wire::EntityState::Input { text, selection },
        ),
        _ => (
            wire::EntityKind::Textarea,
            wire::EntityState::Textarea { text, selection },
        ),
    };
    let entity = wire::EntityRef {
        id: Counter(100 + publish.entities_full.len() as u64),
        incarnation: id(3)?,
        kind,
    };
    publish.entities_full.push(wire::EntityCreate {
        r#ref: entity.clone(),
        rev: Counter(1),
        config,
        state,
        subscriptions: wire::Subscriptions {
            rev: Counter(1),
            events: Vec::new(),
        },
    });
    let mut nodes = publish
        .views_full
        .iter_mut()
        .flat_map(|view| &mut view.nodes);
    if let Some(node) = nodes.nth(index) {
        node.entity = Some(entity);
    }
    Ok(publish)
}

/// A publication whose single view (entity 1) has `nodes`, root 0. Encoding
/// it validates it.
pub(crate) fn publication(
    pub_rev: u64,
    generation: u64,
    nodes: Vec<wire::Node>,
) -> Result<wire::Publish> {
    let view_ref = wire::EntityRef {
        id: Counter(1),
        incarnation: id(3)?,
        kind: wire::EntityKind::View,
    };
    Ok(wire::Publish {
        pub_rev: Counter(pub_rev),
        wm: wire::OpWatermark {
            processed_op_seq: Counter(0),
            state_rev: Counter(pub_rev),
            settled_local_seq: Counter(0),
        },
        entities_full: vec![wire::EntityCreate {
            r#ref: view_ref.clone(),
            rev: Counter(1),
            config: wire::EntityConfig::View {},
            state: wire::EntityState::View {
                parent: None,
                root: 0,
                generation: Counter(generation),
                props_rev: Counter(1),
            },
            subscriptions: wire::Subscriptions {
                rev: Counter(1),
                events: Vec::new(),
            },
        }],
        views_full: vec![wire::ViewSnapshot {
            view_ref,
            generation: Counter(generation),
            root: 0,
            nodes,
            state_rev: Counter(pub_rev),
        }],
        focus_state: Vec::new(),
        overlays_full: Vec::new(),
        list_manifests: Vec::new(),
        asset_manifests: Vec::new(),
    })
}

fn id(n: u8) -> Result<wire::Id128> {
    Ok(wire::Id128::new(format!("{n:032x}"))?)
}

pub(crate) fn with(
    component: Component,
    text: Option<&str>,
    children: &[usize],
    ops: Vec<Op>,
) -> wire::Node {
    wire::Node {
        component,
        text: text.map(str::to_string),
        entity: None,
        asset: None,
        text_format: None,
        child_view: None,
        list_id: None,
        children: children.to_vec(),
        ops,
    }
}

pub(super) fn button(label: &str, width: f64, height: f64, click: u64) -> wire::Node {
    with(
        Component::Button,
        Some(label),
        &[],
        vec![
            dim("w", width),
            dim("h", height),
            callback(tables::ON_CLICK, click),
        ],
    )
}

fn cell(label: &str) -> wire::Node {
    with(
        Component::Text,
        Some(label),
        &[],
        vec![dim("w", 80.), dim("h", 28.)],
    )
}

/// A nullary style by its table index.
pub(crate) fn style(name: &str) -> Result<Op> {
    let (index, _) = tables::STYLES
        .iter()
        .find(|(_, n)| *n == name)
        .ok_or_else(|| Error::UnsupportedOp(name.into()))?;
    Ok(Op::NullaryStyle {
        index: *index,
        name: name.into(),
    })
}

pub(crate) fn dim(name: &str, value: f64) -> Op {
    Op::ParamStyle {
        name: name.into(),
        args: vec![Argument::Dimension(value)],
    }
}

pub(crate) fn rgb(name: &str, value: u32) -> Op {
    Op::ParamStyle {
        name: name.into(),
        args: vec![Argument::Number(f64::from(value))],
    }
}

pub(crate) fn method(name: &str, args: Vec<Argument>) -> Op {
    Op::Method {
        name: name.into(),
        args,
    }
}

pub(crate) fn callback(name: &str, id: u64) -> Op {
    Op::Callback {
        name: name.into(),
        id: Counter(id),
    }
}
