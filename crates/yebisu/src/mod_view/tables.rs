//! The receiving side's reflection tables. `ValidationTables` is empty by
//! default, so the renderer rejects every style and callback name that is not
//! listed here. The real tables come from the negotiated gpui-kit version
//! (E-1 work); this prototype lists only what `scene` can draw.
use std::collections::{BTreeMap, BTreeSet};
use yebisu_mod_wire as wire;

/// Nullary styles by wire index.
pub(crate) const STYLES: [(u16, &str); 4] = [
    (0, "flex_1"),
    (1, "size_full"),
    (2, "items_center"),
    (3, "w_full"),
];
/// Styles with one argument: dimensions in points and two colours.
pub(crate) const PARAM_STYLES: [&str; 8] = [
    "bg",
    "gap",
    "h",
    "max_h",
    "p",
    "text_color",
    "text_size",
    "w",
];
/// Methods that make a node scroll what does not fit it.
pub(crate) const SCROLL_X: &str = "overflow_x_scrollbar";
pub(crate) const SCROLL_Y: &str = "overflow_y_scrollbar";
/// Methods of a text view. `highlights` takes any number of ranges, each a
/// start, an end and a colour.
pub(crate) const SELECTABLE: &str = "selectable";
pub(crate) const COPY_ON_SELECT: &str = "copy_on_select";
pub(crate) const SCROLLABLE: &str = "scrollable";
pub(crate) const RAW_HTML: &str = "raw_html";
pub(crate) const HIGHLIGHTS: &str = "highlights";
pub(crate) const CODE_BLOCK_BOX: &str = "code_block_box";
/// The parts of a hover card: what is there, and what it shows on hover.
pub(crate) const TRIGGER: &str = "trigger";
pub(crate) const CONTENT: &str = "content";
/// Every method `scene` reads.
pub(crate) const METHODS: [&str; 8] = [
    SCROLL_X,
    SCROLL_Y,
    SELECTABLE,
    COPY_ON_SELECT,
    SCROLLABLE,
    RAW_HTML,
    HIGHLIGHTS,
    CODE_BLOCK_BOX,
];
pub(crate) const ON_CLICK: &str = "on_click";
pub(crate) const ON_KEY_DOWN: &str = "on_key_down";

pub(crate) fn tables() -> wire::ValidationTables {
    wire::ValidationTables {
        styles: STYLES
            .iter()
            .map(|(index, name)| (*index, (*name).to_string()))
            .collect::<BTreeMap<_, _>>(),
        param_styles: PARAM_STYLES.iter().map(|s| (*s).to_string()).collect(),
        methods: METHODS.iter().map(|s| (*s).to_string()).collect(),
        callbacks: [ON_CLICK, ON_KEY_DOWN]
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
        actions: BTreeSet::new(),
        slots: [TRIGGER, CONTENT]
            .iter()
            .map(|s| (*s).to_string())
            .collect(),
    }
}

/// The first operation of `publish` that `tables` does not list.
pub(crate) fn unlisted_op<'a>(
    publish: &'a wire::Publish,
    tables: &wire::ValidationTables,
) -> Option<&'a str> {
    let ops = publish
        .views_full
        .iter()
        .flat_map(|view| view.nodes.iter().flat_map(|node| &node.ops));
    ops.filter_map(|op| {
        let (name, listed) = match op {
            wire::Op::NullaryStyle { index, name } => {
                (name, tables.styles.get(index) == Some(name))
            }
            wire::Op::ParamStyle { name, .. } => (name, tables.param_styles.contains(name)),
            wire::Op::Method { name, .. } => (name, tables.methods.contains(name)),
            wire::Op::Callback { name, .. } => (name, tables.callbacks.contains(name)),
            wire::Op::ActionCallback { name, .. } => (name, tables.actions.contains(name)),
            wire::Op::Slot { name, .. } => (name, tables.slots.contains(name)),
            wire::Op::StateStyle { .. } => return None,
        };
        (!listed).then_some(name.as_str())
    })
    .next()
}
