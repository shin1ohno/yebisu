//! Everything the rules say about one page.

use super::{
    boxes::{self, Piece},
    clean::{self, Clean, Question},
    context, decode,
    keys::{self, Before},
    page::{Page, is_frame},
    paths,
    qr::{self, CodeRow},
    quiet::{Quiet, Voice},
    rules::{CONTEXT, KEY_BLOCK, Rules, Shape, Span, Wants},
    scan::{COLOURFUL, Scanner},
    shape,
    t1::{lone_in_prose, lone_secrets, public_prefix},
    taint::Draft,
};
use std::ops::Range;
use zeroize::Zeroizing;

/// Rows that a value in a column goes on for.
const REST_ROWS: usize = 8;
/// The kind of what was recognised because it was found before.
pub(super) const KNOWN: &str = "known-value";

/// A value on a page.
pub(super) struct Find {
    pub kind: &'static str,
    pub places: Vec<Range<usize>>,
    /// To recognise what was on the screen while the value grew.
    pub draft: Option<Draft>,
    /// To recognise it anywhere: values, and how many bytes of each are public.
    pub lessons: Vec<(Zeroizing<String>, usize)>,
    /// The value is a line of a private key.
    pub key_line: bool,
}

#[derive(Default)]
pub(super) struct Verdict {
    pub finds: Vec<Find>,
    pub codes: Vec<CodeRow>,
    /// A private key began on this page and did not end, or ended.
    pub key_open: Option<bool>,
    /// The page ends inside a private key; what stands before each line of it.
    pub key_lead: Option<String>,
    /// Lines of a private key are on this page.
    pub key_lines: bool,
}

impl Verdict {
    /// The rules have nothing to say about the page.
    fn is_empty(&self) -> bool {
        let key = self.key_open.is_some() || self.key_lead.is_some() || self.key_lines;
        self.finds.is_empty() && self.codes.is_empty() && !key
    }

    /// Adds what the same page says when it is read in the other way.
    fn add(&mut self, other: Self) {
        self.finds.extend(other.finds);
        self.codes.extend(other.codes);
        // A key that one of them sees open has more lines to come.
        self.key_open = match (self.key_open, other.key_open) {
            (Some(one), Some(two)) => Some(one || two),
            (one, two) => one.or(two),
        };
        self.key_lead = other.key_lead.or(self.key_lead.take());
        self.key_lines |= other.key_lines;
    }
}

impl Find {
    fn known(kind: &'static str, place: Range<usize>) -> Self {
        Self {
            kind,
            places: vec![place],
            draft: None,
            lessons: Vec::new(),
            key_line: false,
        }
    }

    /// `parts` are the pieces of the value, one unless it was broken. Rows can
    /// lie next to each other by chance; a word among them is covered, but it
    /// is not taken for a part of the value from then on.
    fn new(line: &str, span: Span, places: Vec<Range<usize>>, parts: &[&str]) -> Self {
        let own = parts.iter().enumerate();
        let own = own.take_while(|(at, part)| *at == 0 || shape::is_no_word(part));
        let length: usize = own.map(|(_, part)| part.len()).sum();
        let own = span.range.start..span.range.start + length;
        let lessons = lessons(span.kind, span.shape, &line[own.clone()]);
        Self {
            // Nobody types a key block letter by letter.
            draft: (span.kind != "private-key")
                .then(|| Draft::new(line, &own, !lessons.is_empty())),
            lessons,
            key_line: span.kind == "private-key",
            kind: span.kind,
            places,
        }
    }
}

/// What to remember of a value for good. A label can be wrong, and a prefix can
/// begin a style sheet's class: only what looks like a secret itself is learned.
fn lessons(kind: &'static str, shape: Shape, value: &str) -> Vec<(Zeroizing<String>, usize)> {
    if kind == "private-key" {
        // A whole key on one line, its line ends written as `\n`.
        return value
            .split(|c: char| !(c.is_ascii_alphanumeric() || "+/=".contains(c)))
            .filter(|part| part.len() >= 32)
            .enumerate()
            .map(|(at, part)| {
                let part = part.strip_prefix('n').unwrap_or(part);
                (
                    Zeroizing::new(part.to_owned()),
                    if at == 0 { 40 } else { 0 },
                )
            })
            .collect();
    }
    let by_form = shape == Shape::Known && !matches!(kind, "url-credential" | "bearer" | "webhook");
    let public = if by_form {
        public_prefix(value).min(value.len())
    } else {
        0
    };
    if !by_form {
        return worth(value);
    }
    if value.get(public..).is_some_and(shape::is_no_word) {
        vec![(Zeroizing::new(value.to_owned()), public)]
    } else {
        Vec::new()
    }
}

/// The same of a value that only its place gave away.
fn worth(value: &str) -> Vec<(Zeroizing<String>, usize)> {
    let parts = paths::random_parts(value).into_iter();
    parts
        .map(|part| (Zeroizing::new(part.to_owned()), paths::word_before(part)))
        .collect()
}

/// Judges `page`, in both ways where its rows can be read in two. `before` says
/// whether a private key began on an earlier one. What the rules have nothing to
/// say about is remembered in `clean`.
pub(super) fn judge(
    page: &mut Page,
    rules: &Rules,
    scanner: &Scanner,
    before: &Before,
    clean: &mut Clean,
) -> Verdict {
    // The brightness of blanks is not in the key. A picture has no lines.
    let picture = !page.prose && has_picture(page, scanner);
    let mut verdict = judge_as_read(page, rules, scanner, before, clean, picture);
    if page.read_apart(true) {
        verdict.add(judge_as_read(page, rules, scanner, before, clean, false));
        page.read_apart(false);
    }
    verdict
}

fn judge_as_read(
    page: &Page,
    rules: &Rules,
    scanner: &Scanner,
    before: &Before,
    clean: &mut Clean,
    picture: bool,
) -> Verdict {
    let known = rules.memory().generation();
    let key = page.key().filter(|_| before.is_nothing());
    let key = key.map(|key| clean::key(Question::Page, key, known));
    if key.is_some_and(|key| clean.has(key)) && !picture {
        return Verdict::default();
    }
    let verdict = judge_anew(page, rules, scanner, before, clean, picture);
    if let Some(key) = key.filter(|_| verdict.is_empty()) {
        clean.add(key);
    }
    verdict
}

fn judge_anew(
    page: &Page,
    rules: &Rules,
    scanner: &Scanner,
    before: &Before,
    clean: &mut Clean,
    picture: bool,
) -> Verdict {
    let mut verdict = Verdict::default();
    let quiet = if page.key().is_some() {
        let known = rules.memory().generation();
        Quiet::of(page, rules, clean, known)
    } else {
        Quiet::nothing(page)
    };
    if quiet.is_all() && before.is_nothing() && !picture {
        return verdict;
    }
    let named = lines(page, rules, clean, &quiet, &mut verdict);
    let key_block = named.key_block;
    other_readings(page, rules, clean, &quiet, &mut verdict);
    let mut known = Vec::new();
    let mut fragment = |range: Range<usize>, key_line| {
        let line = page.line_around(&range);
        let whole = shape::with_rest(&page.text, &line, range.clone(), key_line);
        if key_line {
            known.push(whole.clone());
        }
        // The rest is learned too, so that the next letter is next to it.
        let lessons = if whole == range {
            Vec::new()
        } else {
            vec![(Zeroizing::new(page.text[whole.clone()].to_owned()), 0)]
        };
        verdict.finds.push(Find {
            lessons,
            key_line,
            ..Find::known(KNOWN, whole)
        });
    };
    for (part, _) in quiet.parts(page, rules.reach(), |voice| *voice != Voice::Quiet) {
        rules
            .memory()
            .find(&page.text[part.clone()], |range, key_line| {
                fragment(part.start + range.start..part.start + range.end, key_line);
            });
    }
    if page.prose {
        return verdict;
    }
    let asks_for_keys = key_block || !before.is_nothing() || !known.is_empty();
    let mut pieces = Vec::new();
    if quiet.has_joins() || asks_for_keys {
        for row in 0..page.rows.len() {
            boxes::pieces(page, row, &mut pieces);
        }
        broken(page, rules, &pieces, |row| quiet.joins(row), &mut verdict);
    }
    if !named.asked.is_empty() {
        // A value in a column begins in a row that some rule asked for.
        let end = (named.asked.end + REST_ROWS).min(page.rows.len());
        in_columns(page, rules, named.asked.start..end, clean, &mut verdict);
    }
    let mut below = Vec::new();
    context::find(page, &named.rows, clean, &mut below);
    for place in below {
        verdict.finds.push(named_elsewhere(page, place));
    }
    if asks_for_keys {
        let keys = keys::find(page, &pieces, before, &known);
        verdict.key_open = keys.open;
        verdict.key_lead = keys.lead;
        verdict.key_lines = !keys.lines.is_empty() || !known.is_empty();
        for (line, first) in keys.lines {
            let value = Zeroizing::new(page.text[line.clone()].to_owned());
            verdict.finds.push(Find {
                kind: "private-key",
                places: vec![line],
                draft: None,
                lessons: vec![(value, if first { 40 } else { 0 })],
                key_line: true,
            });
        }
    }
    if picture {
        verdict.codes = qr::find(page, |at| {
            let origin = page.stretches(at..at + 1).next();
            scanner.shade_at(origin.map_or(0, |stretch| stretch.origin))
        });
    }
    verdict
}

/// Whether rows next to each other are drawn with blocks or with coloured
/// blanks: the least a corner of a QR code needs.
fn has_picture(page: &Page, scanner: &Scanner) -> bool {
    let coloured = scanner.paper_changes(page.oldest..page.newest) >= COLOURFUL;
    if !coloured && !page.rows.iter().any(|row| row.blocks) {
        return false; // nearly every page
    }
    let mut together = 0;
    page.rows.iter().any(|row| {
        let drawn = row.blocks || {
            let mut parts = page.stretches(row.range()).map(|part| part.origin);
            let first = parts.next().filter(|_| coloured);
            let last = parts.next_back().or(first);
            first.zip(last).is_some_and(|(first, last)| {
                scanner.paper_changes(first.min(last)..first.max(last)) >= 3
            })
        };
        together = if drawn { together + 1 } else { 0 };
        together >= 4
    })
}

/// What the lines of a page say about the lines next to them.
#[derive(Default)]
struct Named {
    /// A private key may be here.
    key_block: bool,
    /// Rows with words that can name a value in another row, in order.
    rows: Vec<usize>,
    /// From the first row that asked for a rule to the last one.
    asked: Range<usize>,
}

/// Values inside one line.
fn lines(
    page: &Page,
    rules: &Rules,
    clean: &mut Clean,
    quiet: &Quiet,
    verdict: &mut Verdict,
) -> Named {
    // Which rules each line asks for; most lines ask for none.
    let mut asked: Vec<(usize, Wants)> = Vec::new();
    let mut named = Named::default();
    for (rows, voice) in quiet.lines() {
        if let Voice::Asks(wants @ 1..) = voice {
            named.key_block |= wants & KEY_BLOCK != 0;
            asked.push((rows.start, *wants));
        }
    }
    let is_new = |voice: &Voice| matches!(voice, Voice::New(_));
    for (part, start) in quiet.parts(page, rules.reach(), is_new) {
        rules.anchors(&page.text[part.clone()], |end, wants| {
            let end = part.start + end;
            if end <= start && start > 0 {
                return; // of a line that is quiet
            }
            named.key_block |= wants & KEY_BLOCK != 0;
            let row = page.rows.partition_point(|row| row.end < end);
            match asked.last_mut() {
                Some((last, all)) if *last == row => *all |= wants,
                _ => asked.push((row, wants)),
            }
        });
    }
    // Not every kind of anchor is found from top to bottom.
    asked.sort_by_key(|(row, _)| *row);
    let context = asked.iter().filter(|(_, wants)| wants & CONTEXT != 0);
    named.rows = context.map(|(row, _)| *row).collect();
    named.rows.dedup();
    if let (Some((first, _)), Some((last, _))) = (asked.first(), asked.last()) {
        named.asked = *first..last + 1;
    }
    let mut asked = asked.into_iter().peekable();
    let mut column = Column::default();
    for (rows, voice) in quiet.lines() {
        if page.reads_apart() && page.is_apart(rows.start) {
            // What stands above is older, and no part of the same column.
            column.end(&mut |place| verdict.finds.push(alone(page, place)));
        }
        if *voice == Voice::Quiet {
            column.end(&mut |place| verdict.finds.push(alone(page, place)));
            continue;
        }
        let bytes = page.bytes_of(rows);
        let line = &page.text[bytes.clone()];
        let mut wants = 0;
        while let Some((_, all)) = asked.next_if(|(row, _)| *row < rows.end) {
            wants |= all;
        }
        if let Voice::New(Some(key)) = voice {
            clean.keep_wants(*key, wants);
        }
        let shift = |range: &Range<usize>| bytes.start + range.start..bytes.start + range.end;
        let key = page.key_of(rows).filter(|_| wants != 0);
        let key = key.map(|key| {
            let wants = clean::both(wants as u64, (wants >> 64) as u64);
            clean::key(Question::Line, key, wants)
        });
        if wants != 0 && !key.is_some_and(|key| clean.has(key)) {
            let spans = rules.spans(line, wants);
            if let Some(key) = key.filter(|_| spans.is_empty()) {
                clean.add(key);
            }
            for span in spans {
                let place = shift(&span.range);
                let value = &line[span.range.clone()];
                verdict
                    .finds
                    .push(Find::new(line, span, vec![place], &[value]));
            }
        }
        if page.prose {
            // A notification or a title that is nothing else.
            for range in lone_in_prose(line) {
                verdict.finds.push(alone(page, shift(&range)));
            }
            continue;
        }
        column.push(line, bytes.start, &mut |place| {
            verdict.finds.push(alone(page, place))
        });
    }
    if !page.goes_on {
        column.end(&mut |place| verdict.finds.push(alone(page, place)));
    }
    named
}

/// Values that show when a line is read in another way: percent-encoded, in
/// base64, as a dump.
fn other_readings(
    page: &Page,
    rules: &Rules,
    clean: &mut Clean,
    quiet: &Quiet,
    verdict: &mut Verdict,
) {
    let known = rules.memory().generation();
    let look = |reading: &decode::Reading, shift: usize, verdict: &mut Verdict| {
        let line = reading.text.as_str();
        for span in rules.spans_of(line) {
            let places = reading.places(&span.range, shift);
            let value = &line[span.range.clone()];
            verdict.finds.push(Find {
                lessons: lessons(span.kind, span.shape, value),
                places,
                ..Find::known(span.kind, 0..0)
            });
        }
        rules.memory().find(line, |range, _| {
            let places = reading.places(&range, shift);
            verdict.finds.push(Find {
                places,
                ..Find::known(KNOWN, 0..0)
            });
        });
    };
    for (rows, _) in quiet.lines().filter(|(_, voice)| *voice != Voice::Quiet) {
        let key = page.key_of(rows);
        let key = key.map(|key| clean::key(Question::Reading, key, known));
        if key.is_some_and(|key| clean.has(key)) {
            continue;
        }
        let (bytes, before) = (page.bytes_of(rows), verdict.finds.len());
        decode::each(&page.text[bytes.clone()], |reading| {
            look(&reading, bytes.start, verdict);
        });
        if let Some(key) = key.filter(|_| verdict.finds.len() == before) {
            clean.add(key);
        }
    }
    for dump in decode::dumps(page) {
        look(&dump, 0, verdict);
    }
}

/// Lines in a row that are one long word each. A few random values are what a
/// person asked for; a long column, or one with other words in it, is data, and
/// what follows a `-----BEGIN ` is for everybody unless `keys` knows it.
#[derive(Default)]
struct Column {
    values: Vec<Range<usize>>,
    /// Lines, and those of them that have a value.
    words: usize,
    secret: usize,
    is_public: bool,
    /// Its lines are paths or addresses. Where the next one is not, or is the first,
    /// another column begins: `pwd` says nothing about what is printed after it.
    places: bool,
}

/// Lines of the longest column that is not data.
const MAX_COLUMN: usize = 4;

impl Column {
    fn push(&mut self, line: &str, start: usize, found: &mut impl FnMut(Range<usize>)) {
        let values = lone_secrets(line);
        if values.is_empty() && !shape::is_long_word(line) {
            self.end(found);
            self.is_public = line.contains("-----BEGIN ");
            return;
        }
        let places = paths::is_place(line.trim());
        if values.is_empty() && !places && !shape::is_data(line.trim_ascii()) {
            self.end(found);
            return;
        }
        if self.words > 0 && places != self.places {
            let is_public = self.is_public;
            self.end(found);
            self.is_public = is_public;
        }
        self.places = places;
        self.words += 1;
        if self.words <= MAX_COLUMN {
            self.secret += usize::from(!values.is_empty());
            let values = values.into_iter();
            self.values
                .extend(values.map(|value| start + value.start..start + value.end));
        }
    }

    fn end(&mut self, found: &mut impl FnMut(Range<usize>)) {
        let column = std::mem::take(self);
        if column.words == column.secret && !column.is_public {
            column.values.into_iter().for_each(found);
        }
    }
}

fn alone(page: &Page, place: Range<usize>) -> Find {
    let value = page.text[place.clone()].to_owned();
    let word = paths::word_before(&value);
    Find {
        lessons: vec![(Zeroizing::new(value), word)],
        ..Find::known("isolated-random", place)
    }
}

/// A value that another row names. Only its place is sure; it is learned if it
/// looks like nothing else.
fn named_elsewhere(page: &Page, place: Range<usize>) -> Find {
    let value = &page.text[place.clone()];
    Find {
        lessons: worth(value),
        ..Find::known("named-elsewhere", place)
    }
}

/// Values that a program broke over the rows of a column which only blanks set
/// apart.
fn in_columns(
    page: &Page,
    rules: &Rules,
    rows: Range<usize>,
    clean: &mut Clean,
    verdict: &mut Verdict,
) {
    // Whether a row has columns, two more rows on each side tell.
    let first = rows.start.saturating_sub(2);
    let last = (rows.end + 2).min(page.rows.len());
    let about = clean::both((rows.start - first) as u64, (last - rows.end) as u64);
    let key = page.key_of(&(first..last));
    let key = key.map(|key| clean::key(Question::Columns, key, about));
    if key.is_some_and(|key| clean.has(key)) {
        return;
    }
    let before = verdict.finds.len();
    let columns = boxes::columns(page, rows);
    broken(page, rules, &columns, |_| true, verdict);
    if let Some(key) = key.filter(|_| verdict.finds.len() == before) {
        clean.add(key);
    }
}

/// Values that a program broke over rows.
fn broken(
    page: &Page,
    rules: &Rules,
    pieces: &[Piece],
    may: impl Fn(usize) -> bool,
    verdict: &mut Verdict,
) {
    for chain in boxes::chains(page, pieces, may) {
        for span in rules.spans_of(&chain.text) {
            let Some(full) = chain.crosses(&span.range) else {
                continue; // found on its own row
            };
            let places = chain.in_page(&span.range);
            // In a box that is not full, a label is enough when nothing but
            // the rest of a random value stands in the next row.
            let first = places.first().map_or("", |place| &page.text[place.clone()]);
            let rest = || shape::is_no_word(first) && chain.is_whole(&places);
            if full || span.shape == Shape::Known || rest() {
                let parts: Vec<&str> = places
                    .iter()
                    .map(|place| &page.text[place.clone()])
                    .collect();
                let find = Find::new(&chain.text, span, places.clone(), &parts);
                verdict.finds.push(find);
            }
        }
    }
}

/// A value at the end of a line that may still grow.
pub(super) struct Open {
    pub place: Range<usize>,
    /// A prefix or a label says what it is. Otherwise it is only half a word,
    /// and the other half may tell.
    pub is_secret: bool,
    pub draft: Draft,
}

/// Looks at the ends of the lines of `page`. `cursor` is the position in the
/// text right before the cursor. A value ends where its line ends, at the
/// cursor, or before a gap: a clock at the right does not finish it. Lines that
/// `closed` knows are left out.
pub(super) fn unfinished(
    page: &Page,
    rules: &Rules,
    cursor: Option<usize>,
    closed: &[bool],
) -> Vec<Open> {
    let mut open = Vec::new();
    let mut check = |place: Range<usize>| {
        let text = &page.text[place.clone()];
        let typed = cursor == Some(place.end);
        let half = || Some((shape::half_token(text).filter(|_| typed)?, false));
        if let Some((value, is_secret)) = rules.unfinished(text, typed).or_else(half) {
            open.push(Open {
                draft: Draft::new(text, &value, false),
                place: place.start + value.start..place.start + value.end,
                is_secret,
            });
        }
    };
    let mut ends = |place: Range<usize>| {
        let text = &page.text[place.clone()];
        let mut from = 0;
        while let Some(gap) = text[from..].find("  ") {
            let end = from + gap;
            // Far from the cursor only the last word says something.
            let word = text[..end].rfind(' ').map_or(0, |at| at + 1);
            if end > word && cursor != Some(place.start + end) {
                check(place.start + word..place.start + end);
            }
            from = end + text[end..].len() - text[end..].trim_start_matches(' ').len();
        }
        if let Some(cursor) = cursor
            && place.start < cursor
            && cursor < place.end
        {
            check(place.start..cursor);
        }
        check(place);
    };
    let mut pieces = Vec::new();
    for (at, rows) in page.lines().enumerate() {
        if closed.get(at) == Some(&true) {
            continue;
        }
        if rows.len() > 1 {
            let bytes = page.bytes_of(&rows);
            let text = page.text[bytes.clone()].trim_end_matches(|c: char| c == ' ' || is_frame(c));
            ends(bytes.start..bytes.start + text.len());
        } else {
            pieces.clear();
            boxes::pieces(page, rows.start, &mut pieces);
            for piece in &pieces {
                ends(piece.text.clone());
            }
        }
    }
    open
}

#[cfg(test)]
#[path = "judge_tests.rs"]
mod tests;
