//! Whether what is painted of a composition is what is marked. yebisu may hold
//! a marked text and paint none, or paint one that is long gone.
use super::{Lack, Pattern, Seen, Verdict, composition::slice};
use crate::event::{Event, Field, Stamped, WITHHELD};

/// The paint follows the mark within a few frames.
const PAINT_MS: u64 = 100;

/// What should be painted and what is.
#[derive(Default)]
struct Picture<'a> {
    /// The marked text and its clause.
    marked: Option<(&'a str, Option<(usize, usize)>)>,
    composition: Painted<'a>,
    clause: Painted<'a>,
    /// A marked text was painted as it was.
    proved: bool,
    /// `gone_after` came over marked text, or over its picture.
    crossed: bool,
    /// Since when the two differ.
    wrong: Option<(u64, u64, String)>,
    /// The text of a painted part was withheld.
    unknown: bool,
    /// The field lets a clause stand out. yebisu's do not: one line runs under
    /// the whole composition, and no item asks for more.
    stands_out: bool,
}

#[derive(Clone, Copy, Default)]
struct Painted<'a> {
    text: Option<&'a str>,
    there: bool,
    covered: bool,
}

impl<'a> Picture<'a> {
    fn take(&mut self, event: &'a Event, wanted: Field) {
        match event {
            _ if event.is_refused_leftover() => {}
            Event::Mark {
                field,
                text,
                selected,
                accepted: true,
                ..
            } if *field == wanted => {
                self.marked = Some((text.as_str(), *selected)).filter(|(text, _)| !text.is_empty());
            }
            Event::Commit {
                field,
                composing: true,
                ..
            }
            | Event::Discard { field, .. }
                if *field == wanted =>
            {
                self.marked = None;
            }
            Event::Drawn {
                part,
                field,
                text,
                rect,
                covered,
                ..
            } if field.unwrap_or(Field::Terminal) == wanted => {
                let painted = Painted {
                    text: text.as_deref().filter(|text| *text != WITHHELD),
                    there: rect.is_some_and(|rect| !rect.is_empty()),
                    covered: *covered,
                };
                match part.as_str() {
                    "composition" => self.composition = painted,
                    "clause" => {
                        self.clause = painted;
                        self.stands_out |= painted.there;
                    }
                    _ => return,
                }
                self.unknown |= painted.there && painted.text.is_none();
            }
            _ => {}
        }
    }

    /// How the painted text differs from the marked one.
    fn difference(&self) -> Option<String> {
        let Some((text, selected)) = self.marked else {
            let left = [self.composition, self.clause]
                .into_iter()
                .find(|p| p.there)?;
            return Some(format!(
                "{:?} is still painted",
                left.text.unwrap_or_default()
            ));
        };
        if !self.composition.there {
            return Some(format!("{text:?} is marked, and nothing is painted"));
        }
        if self.composition.covered {
            return Some(format!("{text:?} is painted under something else"));
        }
        if self.unknown {
            return None;
        }
        if self.composition.text != Some(text) {
            return Some(format!(
                "{text:?} is marked, {:?} is painted",
                self.composition.text.unwrap_or_default()
            ));
        }
        if !self.stands_out {
            return None;
        }
        let clause = selected
            .and_then(|(start, end)| slice(text, start, end))
            .filter(|clause| !clause.is_empty());
        let painted = self.clause.text.filter(|_| self.clause.there);
        // One clause that is all of the text need not stand out.
        let fits = painted == clause || (painted.is_none() && clause == Some(text));
        (!fits).then(|| {
            format!(
                "the clause {:?} is selected, {:?} is painted as it",
                clause.unwrap_or_default(),
                painted.unwrap_or_default()
            )
        })
    }

    /// Takes the difference down at `stamped`, and fails on one that stood too
    /// long before it.
    fn look(&mut self, ms: u64, seq: u64) {
        match self.difference() {
            Some(why) => {
                // A new difference is as old as the first one: the picture
                // never caught up.
                if self.wrong.is_none() {
                    self.wrong = Some((ms, seq, why));
                }
            }
            None => {
                self.proved |= self.marked.is_some();
                self.wrong = None;
            }
        }
    }

    fn too_late(&self, now: u64) -> Option<Verdict> {
        let (since, seq, why) = self.wrong.as_ref()?;
        (now > since + PAINT_MS).then(|| Verdict::fail(why.clone(), [*seq]))
    }
}

/// Goes through the gesture; the picture at its end, or why it failed.
fn watch<'a>(
    seen: &Seen<'a>,
    field: Field,
    gone_after: Option<&Pattern>,
) -> Result<Picture<'a>, Verdict> {
    let gone = gone_after.map(|gone| seen.hits(gone)).unwrap_or_default();
    let mut picture = Picture::default();
    for event in seen.before {
        picture.take(&event.event, field);
    }
    // Of what was painted before only what is still there matters.
    let now = [picture.composition, picture.clause];
    picture.unknown = now.iter().any(|now| now.there && now.text.is_none());
    for (index, Stamped { ms, seq, event }) in seen.events.iter().enumerate() {
        if let Some(wrong) = picture.too_late(*ms) {
            return Err(wrong);
        }
        // yebisu may have dropped the text just before, and not painted since.
        let there = picture.marked.is_some() || picture.composition.there;
        picture.take(event, field);
        if gone.contains(&index) {
            picture.crossed |= there;
            picture.marked = None;
        }
        picture.look(*ms, *seq);
    }
    picture.too_late(seen.now).map_or(Ok(picture), Err)
}

pub(super) fn as_marked(seen: &Seen<'_>, field: Field, gone_after: Option<&Pattern>) -> Verdict {
    let picture = match watch(seen, field, gone_after) {
        Ok(picture) => picture,
        Err(wrong) => return wrong,
    };
    let over = picture.marked.is_none() && (gone_after.is_none() || picture.crossed);
    if picture.proved && over && picture.wrong.is_none() && !picture.unknown {
        Verdict::Pass
    } else {
        Verdict::Pending
    }
}

/// Whether yebisu refused marked text that the client of now handed over.
fn refused(seen: &Seen<'_>, wanted: Field) -> bool {
    seen.events.iter().any(|event| {
        !event.event.is_refused_leftover()
            && matches!(&event.event, Event::Mark { field, accepted: false, .. } if *field == wanted)
    })
}

pub(super) fn lack(seen: &Seen<'_>, field: Field, gone_after: Option<&Pattern>) -> Lack {
    match (watch(seen, field, gone_after), gone_after) {
        (Ok(picture), _) if picture.unknown => Lack::Unknown,
        (_, Some(gone)) if seen.first(gone).is_none() => Lack::of(gone),
        (Ok(picture), _) if picture.marked.is_none() && !picture.proved && refused(seen, field) => {
            Lack::Effect("yebisu refused the marked text".into())
        }
        // Nothing was marked, or it still is.
        _ => Lack::Hand,
    }
}
