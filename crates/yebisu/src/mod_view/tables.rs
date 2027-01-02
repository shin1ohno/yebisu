//! The receiving side's reflection tables. `ValidationTables` is empty by
//! default, so the renderer rejects every style and callback name that is not
//! listed here. The real tables come from the negotiated gpui-kit version
//! (E-1 work); this prototype lists only what `scene` can draw.
use std::collections::{BTreeMap, BTreeSet};
use yebisu_mod_wire as wire;

/// Nullary styles by wire index.
pub(crate) const STYLES: [(u16, &str); 9] = [
    (0, "flex_1"),
    (1, "size_full"),
    (2, "items_center"),
    (3, "w_full"),
    (4, "absolute"),
    (5, "relative"),
    (6, "overflow_hidden"),
    (7, "invisible"),
    (8, "visible"),
];
/// Styles with one argument: dimensions in points and two colours.
pub(crate) const PARAM_STYLES: [&str; 14] = [
    "backdrop_blur",
    "bg",
    "gap",
    "h",
    "left",
    "line_clamp",
    "max_h",
    "opacity",
    "p",
    "size",
    "text_color",
    "text_size",
    "top",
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
/// What a screen reader says of the node.
pub(crate) const LABEL: &str = "accessibility_label";
/// Gives the node a group's name, or none. On the style of a group hover, the
/// group it follows.
pub(crate) const GROUP: &str = "group";
/// `pixelated`, or anything else for smooth.
pub(crate) const IMAGE_RENDERING: &str = "image_rendering";
/// The commands of a path, as `PathBuilder` names them, and its line width.
pub(crate) const PATH_STEPS: [&str; 6] = [
    "move_to",
    "line_to",
    "curve_to",
    "cubic_bezier_to",
    "arc_to",
    "close",
];
pub(crate) const STROKE_WIDTH: &str = "stroke_width";
/// Many filled triangles in one path; the desktop has not named it yet.
pub(crate) const TRIANGLES: &str = "triangles";
/// On the root of a view: the ID of the published overlay it is the content
/// of, its title and whether it can be resized.
pub(crate) const OVERLAY_WINDOW: &str = "overlay_window";
/// The style a node takes while the pointer is over its group.
pub(crate) const GROUP_HOVER: &str = "group_hover";
/// The parts of a hover card: what is there, and what it shows on hover.
pub(crate) const TRIGGER: &str = "trigger";
pub(crate) const CONTENT: &str = "content";
/// Every method `scene` reads, but the commands of a path.
pub(crate) const METHODS: [&str; 16] = [
    super::motion::LOOP,
    super::motion::TRANSITION,
    SCROLL_X,
    SCROLL_Y,
    SELECTABLE,
    COPY_ON_SELECT,
    SCROLLABLE,
    RAW_HTML,
    HIGHLIGHTS,
    CODE_BLOCK_BOX,
    LABEL,
    GROUP,
    IMAGE_RENDERING,
    STROKE_WIDTH,
    TRIANGLES,
    OVERLAY_WINDOW,
];
pub(crate) const ON_CLICK: &str = "on_click";
pub(crate) const ON_KEY_DOWN: &str = "on_key_down";
pub(crate) const ON_HOVER: &str = "on_hover";
/// The node's size in the unit its `w` and `h` take.
pub(crate) const ON_SIZE_CHANGE: &str = "on_size_change";
/// A text's lines, height and whether they fit; the desktop has not named
/// this one yet.
pub(crate) const ON_TEXT_LAYOUT: &str = "on_text_layout";
const CALLBACKS: [&str; 5] = [
    ON_CLICK,
    ON_KEY_DOWN,
    ON_HOVER,
    ON_SIZE_CHANGE,
    ON_TEXT_LAYOUT,
];

pub(crate) fn tables() -> wire::ValidationTables {
    wire::ValidationTables {
        styles: STYLES
            .iter()
            .map(|(index, name)| (*index, (*name).to_string()))
            .collect::<BTreeMap<_, _>>(),
        param_styles: PARAM_STYLES.iter().map(|s| (*s).to_string()).collect(),
        methods: METHODS
            .iter()
            .chain(&PATH_STEPS)
            .map(|s| (*s).to_string())
            .collect(),
        callbacks: CALLBACKS.iter().map(|s| (*s).to_string()).collect(),
        actions: BTreeSet::new(),
        slots: [TRIGGER, CONTENT, GROUP_HOVER]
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
