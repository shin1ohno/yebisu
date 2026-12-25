//! What an SVG becomes once its references are followed. usvg recurses into
//! elements and what they refer to, so a deep one or a ring of masks overflows
//! the stack and ends the app, and it copies a clip path for each element that
//! uses it, so a small file can take all memory.
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::HashMap;

/// Elements and references inside each other.
const DEPTH: usize = 256;
/// The elements with every reference followed.
const ELEMENTS: usize = 200_000;

/// Which elements a rule of a style sheet is for.
enum Selector<'a> {
    Class(&'a str),
    /// Anything but a single class counts for every element.
    Any,
}

struct Measure<'a, 'input> {
    ids: HashMap<&'a str, Node<'a, 'input>>,
    rules: Vec<(Selector<'a>, Vec<&'a str>)>,
    /// The levels and elements of each node already measured.
    known: HashMap<usize, (usize, usize)>,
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
    /// The levels and elements of `node`, `depth` levels down. `None` when
    /// there are too many; a ring of references has no end, so it is too deep.
    fn node(&mut self, node: Node<'a, 'input>, depth: usize) -> Option<(usize, usize)> {
        if let Some(&(levels, elements)) = self.known.get(&node.id().get_usize()) {
            return (depth + levels <= DEPTH).then_some((levels, elements));
        }
        if depth > DEPTH {
            return None;
        }
        let (mut levels, mut elements) = (0, 1_usize);
        let children = node.children().filter(Node::is_element);
        for child in children.map(|child| (child, 1)).chain(self.targets(node)) {
            let (next, times) = child;
            let (below, more) = self.node(next, depth + 1)?;
            levels = levels.max(below + 1);
            elements = elements.saturating_add(more.saturating_mul(times));
        }
        if elements > ELEMENTS {
            return None;
        }
        self.known.insert(node.id().get_usize(), (levels, elements));
        Some((levels, elements))
    }

    /// What `node` refers to, and how often it is drawn there.
    fn targets(&self, node: Node<'a, 'input>) -> Vec<(Node<'a, 'input>, usize)> {
        let own = node.attributes().flat_map(|it| references(it.value()));
        let classes = node.attribute("class").unwrap_or_default();
        let styled = self.rules.iter().filter(|(selector, _)| match selector {
            Selector::Class(name) => classes.split_whitespace().any(|class| class == *name),
            Selector::Any => true,
        });
        let styled = styled.flat_map(|(_, names)| names.iter().copied());
        // A marker is drawn at each corner of a path.
        let path = node.attribute("d").or_else(|| node.attribute("points"));
        let corners = path.map_or(2, |path| path.len() / 2 + 2);
        own.chain(styled)
            .filter_map(|name| {
                let target = *self.ids.get(name)?;
                let is_marker = target.tag_name().name() == "marker";
                Some((target, if is_marker { corners } else { 1 }))
            })
            .collect()
    }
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
