//! One piece of text while it is read: what was written so far, the styles
//! over it, and the signs that turned out to be markup and are cut out.
use super::{Budget, Image, Look, Part, Piece};
use crate::terminal_links::names_another_site;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Style {
    Bold,
    Italic,
    Strike,
    Code,
    Link(usize),
    Image(usize),
}

#[derive(Default)]
pub(super) struct Rich {
    pub(super) out: String,
    pub(super) styles: Vec<(Range<usize>, Style)>,
    pub(super) links: Vec<String>,
    pub(super) images: Vec<Image>,
    pub(super) cut: Vec<Range<usize>>,
}

impl Rich {
    pub(super) fn style(&mut self, from: usize, style: Style) {
        if from < self.out.len() {
            self.styles.push((from..self.out.len(), style));
        }
    }

    /// The text from `from` on opens `url`; an address inside it does not.
    pub(super) fn link(&mut self, from: usize, inner: usize, url: String) {
        if let Some(inside) = self.styles.get_mut(inner..) {
            for (range, style) in inside {
                if matches!(style, Style::Link(_)) {
                    range.start = range.end;
                }
            }
        }
        self.links.push(url);
        self.style(from, Style::Link(self.links.len() - 1));
    }

    /// The text from `from` on stands for the image `source`. An image
    /// without words is named by its file.
    pub(super) fn image(&mut self, from: usize, source: &str) {
        if self.out.get(from..).is_none_or(|alt| alt.trim().is_empty()) {
            let path = source.split(['?', '#']).next().unwrap_or_default();
            let name = path.rsplit('/').find(|name| !name.is_empty());
            let name: String = name.unwrap_or("image").chars().take(80).collect();
            self.out.push_str(&name);
        }
        let alt = self.out.get(from..).unwrap_or_default().trim().to_owned();
        self.images.push(Image {
            source: source.to_owned(),
            alt,
        });
        self.style(from, Style::Image(self.images.len() - 1));
    }

    /// Drops the spaces at the end, also from the styles over them.
    pub(super) fn trim_spaces(&mut self) {
        let kept = self.out.trim_end_matches(' ').len();
        self.out.truncate(kept);
        let over = |(range, _): &&mut (Range<usize>, Style)| range.end > kept;
        for (range, _) in self.styles.iter_mut().rev().take_while(over) {
            range.end = kept;
        }
    }

    pub(super) fn finish(mut self, budget: &mut Budget) -> Piece {
        self.cut.sort_by_key(|cut| cut.start);
        let text = self.kept();
        let cuts = Cuts::of(&self.cut);
        let mut edges = Vec::with_capacity(self.styles.len() * 2);
        for (range, style) in &self.styles {
            let (from, to) = (cuts.after(range.start), cuts.after(range.end));
            // `get` also refuses an edge inside a character.
            let words = text.get(from..to).unwrap_or_default();
            let link = match style {
                Style::Link(index) => self.links.get(*index),
                _ => None,
            };
            let misleads = link.is_some_and(|url| names_another_site(words, url));
            if !words.is_empty() && !misleads {
                edges.push((from, true, *style));
                edges.push((to, false, *style));
            }
        }
        // Where one style ends and another begins, the end comes first.
        edges.sort_by_key(|(at, starts, _)| (*at, *starts));
        let parts = parts(text.len(), &edges);
        let Some(left) = budget.parts.checked_sub(parts.len()) else {
            return Piece::plain(&text);
        };
        budget.parts = left;
        Piece {
            text: text.into(),
            parts,
            links: self.links.into_iter().map(Into::into).collect(),
            images: self.images,
            cell: false,
            row_goes_on: false,
        }
    }

    fn kept(&self) -> String {
        let mut text = String::with_capacity(self.out.len());
        let mut from = 0;
        for cut in &self.cut {
            text.push_str(self.out.get(from..cut.start).unwrap_or_default());
            from = from.max(cut.end);
        }
        text.push_str(self.out.get(from..).unwrap_or_default());
        text
    }
}

/// Each cut with the bytes cut before it.
struct Cuts(Vec<(Range<usize>, usize)>);

impl Cuts {
    /// `cut` is in order and does not overlap.
    fn of(cut: &[Range<usize>]) -> Self {
        let mut before = 0;
        let with_before = cut.iter().map(|cut| {
            let earlier = before;
            before += cut.len();
            (cut.clone(), earlier)
        });
        Self(with_before.collect())
    }

    /// Where the byte at `at` is once the cuts are out.
    fn after(&self, at: usize) -> usize {
        let passed = self.0.partition_point(|(cut, _)| cut.start < at);
        let last = passed.checked_sub(1).and_then(|last| self.0.get(last));
        let gone = last.map_or(0, |(cut, before)| before + cut.end.min(at) - cut.start);
        at.saturating_sub(gone)
    }
}

fn parts(len: usize, edges: &[(usize, bool, Style)]) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut open = Open::default();
    let mut from = 0;
    let mut push = |to: usize, look: Look| {
        if to > from {
            let len = to - from;
            match parts.last_mut() {
                Some(last) if last.look == look => last.len += len,
                _ => parts.push(Part { len, look }),
            }
            from = to;
        }
    };
    for (at, starts, style) in edges {
        push(*at, open.look());
        open.turn(*style, *starts);
    }
    push(len, open.look());
    parts
}

/// How many times each style is on: styles may overlap themselves.
#[derive(Default)]
struct Open {
    bold: usize,
    italic: usize,
    strike: usize,
    code: usize,
    link: Option<usize>,
    image: Option<usize>,
}

impl Open {
    fn turn(&mut self, style: Style, on: bool) {
        let count = match style {
            Style::Bold => &mut self.bold,
            Style::Italic => &mut self.italic,
            Style::Strike => &mut self.strike,
            Style::Code => &mut self.code,
            Style::Link(index) => {
                self.link = on.then_some(index);
                return;
            }
            Style::Image(index) => {
                self.image = on.then_some(index);
                return;
            }
        };
        *count = if on {
            *count + 1
        } else {
            count.saturating_sub(1)
        };
    }

    fn look(&self) -> Look {
        Look {
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code: self.code > 0,
            link: self.link,
            image: self.image,
            word: None,
            mark: None,
        }
    }
}
