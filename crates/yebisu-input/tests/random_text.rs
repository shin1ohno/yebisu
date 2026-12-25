//! Any edit with any offsets: a document does what a simple model does, and a
//! field never holds what it should not. The orders are the same in every run.
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;
use yebisu_input::{
    Accept, Core, Document, Effect, Field, FieldId, Layer, LayerId, Mods, Native, NoKeys, Quiet,
    Stroke, World, document::Step,
};

/// Whole characters, and parts that join what they come next to.
const PIECES: [&str; 26] = [
    "a",
    "Z",
    "7",
    "e\u{301}",
    "\u{301}",
    " ",
    "-",
    "\u{1f389}",
    "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
    "\u{1f44d}\u{1f3fd}",
    "\u{1f3fd}",
    "\u{200d}",
    "\u{1f1ef}\u{1f1f5}",
    "\u{1f1f0}",
    "1\u{fe0f}\u{20e3}",
    "한",
    "국어",
    "ㄷ",
    "監視",
    "の",
    "か\u{3099}",
    "\u{3099}",
    "サー",
    "ー",
    "、",
    "𠮷",
];
const STEPS: [Step; 3] = [Step::Char, Step::Word, Step::Line];

/// xorshift64*
struct Dice(u64);

impl Dice {
    fn below(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        let high = self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33;
        usize::try_from(high).unwrap_or_default() % sides
    }
    fn coin(&mut self) -> bool {
        self.below(2) == 0
    }
    fn text(&mut self) -> String {
        let pieces = self.below(4);
        (0..pieces)
            .map(|_| PIECES[self.below(PIECES.len())])
            .collect()
    }
    /// Inside the text, half in a pair, behind its end, ends in any order.
    fn range(&mut self, len: usize) -> Range<usize> {
        let mut offset = || match self.below(30) {
            0 => usize::MAX,
            _ => self.below(len + 3),
        };
        let (start, end) = (offset(), offset());
        Range { start, end }
    }
    fn some_range(&mut self, len: usize) -> Option<Range<usize>> {
        self.coin().then(|| self.range(len))
    }
}

/// The same document in UTF-16 units, without a thought for speed.
#[derive(Clone, Debug, Default, PartialEq)]
struct Model {
    units: Vec<u16>,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    begun: Option<Box<Model>>,
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

impl Model {
    fn text(&self) -> String {
        String::from_utf16_lossy(&self.units)
    }
    /// Every offset between two characters as a person sees them, and the
    /// kind of the one behind it.
    fn seen(&self) -> (Vec<usize>, Vec<char>) {
        let (mut offsets, mut kinds) = (vec![0], Vec::new());
        for cluster in self.text().graphemes(true) {
            offsets.push(offsets.last().unwrap_or(&0) + units(cluster).len());
            let last = kinds.last().copied().unwrap_or(' ');
            kinds.push(match cluster.chars().next() {
                _ if cluster.contains(['\u{fe0f}', '\u{20e3}']) => 'e',
                Some('\u{1f000}'..='\u{1ffff}') => 'e',
                Some('ー') if last == 'h' => 'h',
                Some('a' | 'Z' | '7' | '1' | 'e' | '한' | '국' | '어' | 'ㄷ') => 'l',
                Some('監' | '視' | '𠮷') => 'k',
                Some('の' | 'か') => 'h',
                Some('サ' | 'ー') => 't',
                _ => ' ',
            });
        }
        (offsets, kinds)
    }
    fn half(&self, at: usize) -> bool {
        self.units
            .get(at)
            .is_some_and(|unit| (0xdc00..0xe000).contains(unit))
    }
    fn round(&self, range: Range<usize>, seen: bool) -> Range<usize> {
        let len = self.units.len();
        let mut ends = [range.start.min(len), range.end.min(len)];
        ends.sort_unstable();
        let [mut start, mut end] = ends;
        let empty = range.start == range.end;
        let offsets = self.seen().0;
        let inside = |at: usize| self.half(at) || (seen && !offsets.contains(&at));
        while inside(start) {
            start -= 1;
        }
        while inside(end) {
            end += 1;
        }
        start..if empty { start } else { end }
    }
    fn put(&mut self, range: Option<Range<usize>>, text: &str) -> Range<usize> {
        let range = range
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let range = self.round(range, false);
        let end = range.start + units(text).len();
        self.units.splice(range.clone(), units(text));
        self.selected = end..end;
        self.reversed = false;
        range.start..end
    }
    /// The composition is over: no end of the selection is inside a character.
    fn settle(&mut self) {
        (self.marked, self.begun) = (None, None);
        let at = self.selected.end;
        if self.selected.is_empty() {
            let end = self.seen().0.into_iter().find(|offset| *offset >= at);
            let end = end.unwrap_or_default();
            self.selected = end..end;
        } else {
            self.selected = self.round(self.selected.clone(), true);
        }
    }
    fn insert(&mut self, range: Option<Range<usize>>, text: &str) {
        let whole = text.is_empty() && self.marked.is_none();
        let range = range.map(|range| self.round(range, whole));
        self.put(range, text);
        self.settle();
    }
    fn mark(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>) {
        let begun = self.begun.take().unwrap_or(Box::new(self.clone()));
        let at = self.put(range, text);
        if at.is_empty() {
            self.settle();
            return;
        }
        if let Some(selected) = selected {
            let ends = [selected.start, selected.end].map(|end| at.start + end.min(at.len()));
            self.selected = self.round(ends[0]..ends[1], false);
        }
        (self.marked, self.begun) = (Some(at), Some(begun));
    }
    fn edit_marked(&mut self, range: &Range<usize>, text: &str) -> bool {
        let Some(marked) = self.marked.clone() else {
            return false;
        };
        let inside = marked.start <= range.start && range.end <= marked.end;
        let whole = self.round(range.clone(), false);
        if range.start > range.end || !inside || whole == marked {
            return false;
        }
        let behind = self.units.len() - marked.end;
        self.put(Some(whole), text);
        self.marked = Some(marked.start..self.units.len() - behind);
        true
    }
    fn reach(&self, from: usize, back: bool, step: Step) -> usize {
        let (offsets, kinds) = self.seen();
        let mut before: Vec<_> = offsets.iter().copied().zip(kinds).collect();
        let ends = &offsets[1..];
        let behind = if back { &offsets[..before.len()] } else { ends };
        let split = behind.partition_point(|at| *at < from + usize::from(!back));
        let mut after = before.split_off(split);
        let len = self.units.len();
        let near = if back { &mut before } else { &mut after };
        if !back {
            near.reverse();
        }
        // The next character is the last of them.
        let mut passed = near.pop();
        match step {
            Step::Line => near.clear(),
            Step::Char => {}
            Step::Word => {
                while passed.is_some_and(|(_, kind)| kind == ' ') {
                    passed = near.pop();
                }
                while passed.is_some() && near.last().map(|one| one.1) == passed.map(|one| one.1) {
                    passed = near.pop();
                }
            }
        }
        if back {
            passed.filter(|_| step != Step::Line).map_or(0, |one| one.0)
        } else {
            near.last().map_or(len, |one| one.0)
        }
    }
    fn step(&mut self, back: bool, step: Step, extend: bool) {
        let Range { start, end } = self.selected;
        if extend {
            let (caret, fixed) = if self.reversed {
                (start, end)
            } else {
                (end, start)
            };
            let caret = self.reach(caret, back, step);
            self.selected = caret.min(fixed)..caret.max(fixed);
            self.reversed = caret < fixed;
            return;
        }
        let mut at = if back { start } else { end };
        if start == end || step != Step::Char {
            at = self.reach(at, back, step);
        }
        (self.selected, self.reversed) = (at..at, false);
    }
    fn delete(&mut self, back: bool, step: Step) -> bool {
        if self.selected.is_empty() {
            let at = self.selected.start;
            let to = self.reach(at, back, step);
            self.selected = at.min(to)..at.max(to);
        }
        let range = self.selected.clone();
        if !range.is_empty() {
            self.insert(Some(range.clone()), "");
        }
        !range.is_empty()
    }
}

fn is_valid(line: &Document) -> bool {
    let whole = |range: Range<usize>| {
        let part = units(line.text()).get(range.clone()).map(<[u16]>::to_vec);
        let part = part.and_then(|part| String::from_utf16(&part).ok());
        part.as_deref() == line.slice(&range) && part.is_some()
    };
    whole(line.selected())
        && line.marked().is_none_or(|marked| {
            !marked.is_empty() && whole(marked.clone()) && marked.end <= line.len()
        })
}

#[test]
fn any_edit_does_what_the_model_does() {
    for seed in 1..=1000 {
        let mut dice = Dice(seed);
        let (mut line, mut model) = (Document::default(), Model::default());
        let mut done = Vec::new();
        for _ in 0..60 {
            let before = model.clone();
            let len = model.units.len();
            let (text, range) = (dice.text(), dice.range(len));
            let some = dice.some_range(len);
            let (back, extend) = (dice.coin(), dice.coin());
            let step = STEPS[dice.below(3)];
            let what = dice.below(12);
            done.push(format!(
                "{what}: {text:?} {range:?} {some:?} {back} {extend} {step:?}"
            ));
            let same = match what {
                0 | 1 => {
                    model.insert(some.clone(), &text);
                    line.insert(some, &text);
                    true
                }
                2 | 3 => {
                    let inner = dice.some_range(units(&text).len());
                    model.mark(some.clone(), &text, inner.clone());
                    line.mark(some, &text, inner);
                    true
                }
                4 => model.edit_marked(&range, &text) == line.edit_marked(&range, &text),
                5 => {
                    let whole = model.round(range.clone(), model.marked.is_none());
                    model.reversed = range.start > range.end && !whole.is_empty();
                    model.selected = whole;
                    line.select(range);
                    true
                }
                6 | 7 => {
                    model.step(back, step, extend);
                    line.step(back, step, extend);
                    true
                }
                8 | 9 => model.delete(back, step) == line.delete(back, step),
                10 if back => {
                    model.settle();
                    line.unmark();
                    true
                }
                10 => {
                    if let Some(marked) = model.marked.clone() {
                        model.put(Some(marked), "");
                        model.settle();
                    }
                    line.cancel();
                    true
                }
                _ => {
                    if let Some(begun) = model.begun.take() {
                        model = *begun;
                    }
                    line.give_back();
                    true
                }
            };
            let shown = (line.text(), line.selected(), line.reversed(), line.marked());
            let text = model.text();
            let expected = (
                text.as_str(),
                model.selected.clone(),
                model.reversed,
                model.marked.clone(),
            );
            let last = done.last();
            assert_eq!(shown, expected, "seed {seed}, {last:?} on {before:?}");
            assert!(same, "seed {seed}, {last:?} on {before:?}");
            assert!(is_valid(&line), "seed {seed}, {last:?} on {before:?}");
            let range = dice.range(line.len());
            assert_eq!(line.clamp(range.clone()), model.round(range.clone(), false));
            let word = line.word_at(range.start);
            assert!(line.slice(&word).is_some() && word.end <= line.len());
        }
    }
}

const FIELD: FieldId = FieldId(1);

fn world(accept: Accept, limit: usize, enabled: bool) -> World<u8> {
    let field = Field {
        accept,
        enabled,
        ..Field::line(FIELD, limit)
    };
    let mut layer = Layer::with_field(LayerId(1), field);
    layer.fields.push(Field::line(FieldId(2), limit));
    World {
        layers: vec![layer],
        ..World::default()
    }
}

/// Callbacks, keys and pastes in any order, as no UIKit would send them.
#[test]
fn a_field_never_holds_what_it_should_not() {
    for seed in 1..=1000 {
        let mut dice = Dice(seed);
        let mut core = Core::<u8>::default();
        let accept = [Accept::Line, Accept::Digits][dice.below(2)];
        let limit = dice.below(24);
        core.sync(world(accept, limit, true), &mut NoKeys);
        core.observe::<()>(Native {
            responder: true,
            keys_down: 0,
        });
        if accept == Accept::Line {
            core.set_text(FIELD, &dice.text());
        }
        let mut enabled = true;
        for _ in 0..60 {
            let settled = |core: &Core<u8>| {
                let line = core.field(FIELD);
                line.map_or_else(String::new, |line| line.settled_text().to_owned())
            };
            let shown = core.field(FIELD).cloned().unwrap_or_default();
            let before = settled(&core);
            let (text, some) = (dice.text(), dice.some_range(shown.len()));
            let what = dice.below(12);
            let out = match what {
                0..=2 => core.insert(some, &text, &mut NoKeys),
                3 | 4 => {
                    let inner = dice.some_range(text.len());
                    // UIKit marks over what is marked, and nowhere else.
                    let some = some.filter(|_| shown.marked().is_none());
                    core.mark(some, &text, inner, &mut NoKeys)
                }
                5 => core.unmark(&mut NoKeys),
                6 => {
                    core.select(dice.range(shown.len()));
                    Vec::new()
                }
                7 => core.paste_text(FIELD, &(text + ["", "\n", " "][dice.below(3)])),
                8 => {
                    enabled = !enabled;
                    core.sync(world(accept, limit, enabled), &mut NoKeys)
                }
                9 => core.focus(FieldId(1 + u16::from(dice.coin())), &mut NoKeys),
                _ => {
                    let key = ["backspace", "delete", "left", "right", "x", "tab"][dice.below(6)];
                    let mods = [Mods::NONE, Mods::SHIFT, Mods::ALT, Mods::COMMAND][dice.below(4)];
                    let (_, out) = core.key_down(&Stroke::new(key, mods), false, &mut NoKeys);
                    core.key_up::<()>(key);
                    out
                }
            };
            if out.contains(&Effect::AskQuiet) {
                let did = [Quiet::Ran, Quiet::Delivered][usize::from(core.drains())];
                core.quiet(did, &mut NoKeys);
            }
            let line = core.field(FIELD).cloned().unwrap_or_default();
            let told = format!("seed {seed}, {what} on {shown:?} gave {line:?}");
            assert!(is_valid(&line), "{told}");
            let after = settled(&core);
            assert!(after.len() <= limit.max(before.len()), "{told}");
            if accept == Accept::Digits {
                assert!(after.chars().all(|char| char.is_ascii_digit()), "{told}");
            }
            // Delete alone can be UIKit's, for the place that was left, and
            // `take_back` does not ask whether a job reads that.
            let may_take_back = what > 9;
            if !enabled && !may_take_back && shown.marked().is_none() && line.marked().is_none() {
                assert_eq!(line.text(), shown.text(), "{told}");
            }
        }
    }
}
