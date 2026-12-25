//! What an SVG becomes once its references are followed. usvg recurses into
//! elements and what they refer to, so a deep one or a ring of masks overflows
//! the stack and ends the app, and it copies a clip path, a pattern or a marker
//! for each element that uses it, so a small file can take all memory.
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// Elements and references inside each other.
const DEPTH: usize = 256;
/// The elements with every reference followed, a long one counted as more.
const ELEMENTS: usize = 200_000;
/// The bytes of attributes that count as an element: usvg reads the points of
/// a path again for each `use`.
const BYTES: usize = 32;
/// The elements a letter counts as: each becomes an outline or a picture.
const LETTER: usize = 16;

/// Which elements a rule of a style sheet is for.
enum Selector<'a> {
    Class(&'a str),
    /// Anything but a single class counts for every element.
    Any,
}

struct Measure<'a, 'input> {
    ids: HashMap<&'a str, Node<'a, 'input>>,
    rules: Vec<(Selector<'a>, Vec<&'a str>)>,
    /// What each node refers to.
    targets: HashMap<usize, Rc<[Node<'a, 'input>]>>,
    /// The nodes already measured.
    known: HashMap<usize, Size>,
}

/// What an element becomes.
#[derive(Clone, Copy, Default)]
struct Size {
    levels: usize,
    elements: usize,
    /// The corners of its paths, each a place for a marker.
    corners: usize,
}

/// Whether `text` is an SVG small enough to be read.
pub(super) fn is_small(text: &str) -> bool {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let Ok(document) = Document::parse_with_options(text, options) else {
        return false;
    };
    let mut measure = Measure {
        ids: HashMap::new(),
        rules: Vec::new(),
        targets: HashMap::new(),
        known: HashMap::new(),
    };
    for node in document.descendants() {
        if let Some(id) = node.attribute("id") {
            measure.ids.entry(id).or_insert(node);
        }
        if node.tag_name().name() == "style" {
            let texts = node.children().filter_map(|child| child.text());
            measure.rules.extend(texts.flat_map(rules));
        }
    }
    measure.node(document.root_element(), 1).is_some()
}

impl<'a, 'input> Measure<'a, 'input> {
    /// The size of `node`, `depth` levels down. `None` when it is too much; a
    /// ring of references has no end, so it is too deep.
    fn node(&mut self, node: Node<'a, 'input>, depth: usize) -> Option<Size> {
        if let Some(&size) = self.known.get(&node.id().get_usize()) {
            return (depth + size.levels <= DEPTH).then_some(size);
        }
        if depth > DEPTH {
            return None;
        }
        let name = node.tag_name().name();
        let mut size = Size {
            elements: weight(node),
            ..Size::default()
        };
        let direct = self.targets(node);
        let direct = direct.iter().copied().filter(|target| !is_paint(*target));
        for next in node.children().filter(Node::is_element).chain(direct) {
            let below = self.node(next, depth + 1)?;
            size.levels = size.levels.max(below.levels + 1);
            size.elements = size.elements.saturating_add(below.elements);
            size.corners = size.corners.saturating_add(below.corners);
            if size.elements > ELEMENTS {
                return None;
            }
        }
        // Colours and markers are for every shape inside, and those of a `use`
        // for every shape it shows.
        let users = match name {
            "use" => (size.elements, size.corners),
            _ if CONTAINERS.contains(&name) => (0, 0),
            _ => {
                let path = node.attribute("d").or_else(|| node.attribute("points"));
                let corners = path.map_or(2, |path| path.len() / 2 + 2);
                size.corners = size.corners.saturating_add(corners);
                (1, corners)
            }
        };
        if users.0 > 0 {
            for paint in self.paints(node) {
                let is_marker = paint.tag_name().name() == "marker";
                let times = if is_marker { users.1 } else { users.0 };
                let below = self.node(paint, depth + 1)?;
                size.levels += below.levels + 1;
                let more = below.elements.saturating_mul(times);
                size.elements = size.elements.saturating_add(more);
                if size.elements > ELEMENTS {
                    return None;
                }
            }
        }
        self.known.insert(node.id().get_usize(), size);
        Some(size)
    }

    /// The patterns, gradients and markers `node` can be drawn with, its own
    /// and those of the elements it is in.
    fn paints(&mut self, node: Node<'a, 'input>) -> Vec<Node<'a, 'input>> {
        let mut seen = HashSet::new();
        let mut paints = Vec::new();
        for user in node.ancestors() {
            let targets = self.targets(user);
            let targets = targets.iter().copied().filter(|target| is_paint(*target));
            paints.extend(targets.filter(|target| seen.insert(target.id())));
        }
        paints
    }

    /// What `node` itself refers to.
    fn targets(&mut self, node: Node<'a, 'input>) -> Rc<[Node<'a, 'input>]> {
        if let Some(targets) = self.targets.get(&node.id().get_usize()) {
            return targets.clone();
        }
        let own = node.attributes().flat_map(|it| references(it.value()));
        let classes = node.attribute("class").unwrap_or_default();
        let styled = self.rules.iter().filter(|(selector, _)| match selector {
            Selector::Class(name) => classes.split_whitespace().any(|class| class == *name),
            Selector::Any => true,
        });
        let styled = styled.flat_map(|(_, names)| names.iter().copied());
        let targets: Rc<[_]> = own
            .chain(styled)
            .filter_map(|name| self.ids.get(name).copied())
            .collect();
        self.targets.insert(node.id().get_usize(), targets.clone());
        targets
    }
}

/// Elements that draw nothing themselves.
const CONTAINERS: &[&str] = &[
    "a", "clipPath", "defs", "filter", "g", "marker", "mask", "pattern", "style", "svg", "switch",
    "symbol",
];

/// Whether shapes take `target` from the elements they are in.
fn is_paint(target: Node) -> bool {
    let name = target.tag_name().name();
    matches!(
        name,
        "marker" | "pattern" | "linearGradient" | "radialGradient"
    )
}

/// How many elements `node` itself counts as.
fn weight(node: Node) -> usize {
    let bytes: usize = node.attributes().map(|it| it.value().len()).sum();
    let letters = match node.tag_name().name() {
        "text" | "tspan" | "textPath" | "tref" | "a" | "switch" => {
            let texts = node.children().filter(Node::is_text);
            let texts = texts.filter_map(|text| text.text());
            texts.map(|text| text.trim().chars().count()).sum()
        }
        _ => 0,
    };
    1 + bytes / BYTES + letters * LETTER
}

/// The names after each `#` of `text`; a colour names no element.
fn references(text: &str) -> impl Iterator<Item = &str> {
    text.split('#').skip(1).filter_map(|rest| {
        let end = |c: char| c.is_whitespace() || matches!(c, ')' | '"' | '\'' | ';');
        rest.split(end).next()
    })
}

/// The rules of a style sheet that refer to an element.
fn rules(sheet: &str) -> Vec<(Selector<'_>, Vec<&str>)> {
    let rules = sheet.split('}').filter_map(|rule| rule.rsplit_once('{'));
    rules
        .flat_map(|(selectors, body)| {
            let names: Vec<&str> = references(body).collect();
            let selectors = if names.is_empty() { "" } else { selectors };
            selectors
                .split(',')
                .map(str::trim)
                .filter(|selector| !selector.is_empty())
                .map(move |selector| {
                    let class = selector.strip_prefix('.').filter(|name| {
                        let plain = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
                        name.chars().all(plain)
                    });
                    (class.map_or(Selector::Any, Selector::Class), names.clone())
                })
                .collect::<Vec<_>>()
        })
        .collect()
}
