//! Form, order and secrecy of all lines.

use serde_json::Value;

use crate::evidence::{Finding, Line};
use crate::wire::frame::unhex;

use super::Book;

#[derive(Clone, Copy, PartialEq)]
enum Is {
    /// 16 bytes.
    Id,
    /// The same, or `null`.
    MaybeId,
    /// 32 bytes.
    Hash,
    Word,
    MaybeWord,
    Number,
    Signed,
    Flag,
    /// An object, checked where it is used.
    Any,
}

use Is::{Any, Flag, Hash, Id, MaybeId, MaybeWord, Number, Signed, Word};

/// The fields of each event besides the five that every line has.
fn fields(event: &str) -> Option<&'static [(&'static str, Is)]> {
    Some(match event {
        // keep-sorted start
        "answer_decided" => &[
            ("question", Id),
            ("device", Id),
            ("request", Id),
            ("content", Hash),
            ("outcome", Any),
        ],
        "answer_received" => &[
            ("question", Id),
            ("device", Id),
            ("request", Id),
            ("level", Word),
            ("surface", Word),
            ("sent_ms", Number),
        ],
        "committed" => &[
            ("question", Id),
            ("device", Id),
            ("request", Id),
            ("content", Hash),
        ],
        "device_paired" => &[("device", Id), ("kind", Word)],
        "device_revoked" => &[("device", Id)],
        "gap" => &[("source", Word)],
        "handed_over" => &[("question", Id), ("request", Id), ("result", Word)],
        "link_down" | "link_up" => &[("host", Hash)],
        "proved" => &[("question", Id), ("request", Id), ("result", Word)],
        "push_result" => &[
            ("push", Id),
            ("device", Id),
            ("attempt", Number),
            ("status", Word),
            ("reason", MaybeWord),
            ("took_ms", Number),
        ],
        "push_sent" => &[
            ("push", Id),
            ("purpose", Word),
            ("question", MaybeId),
            ("device", Id),
            ("attempt", Number),
        ],
        "receipt" => &[
            ("push", Id),
            ("question", MaybeId),
            ("device", Id),
            ("seen", Word),
            ("device_ms", Number),
            ("offset_ms", Signed),
            ("error_ms", Number),
            ("opened", Flag),
            ("surface", Word),
        ],
        "refused_unsigned" => &[("count", Number)],
        "resolved" => &[("question", Id), ("by", Word), ("reason", Word)],
        "resumed" => &[("question", Id), ("seen_ms", Number)],
        "start" => &[("host", Hash), ("version", Word)],
        "stop" => &[],
        "wait" => &[
            ("question", Id),
            ("host", Hash),
            ("agent", Word),
            ("source", Word),
            ("kind", Word),
            ("answerable", Flag),
            ("seen_ms", Number),
            ("expires_ms", Number),
        ],
        // keep-sorted end
        _ => return None,
    })
}

fn fits(value: Option<&Value>, is: Is) -> bool {
    let Some(value) = value else {
        return false;
    };
    let is_word = value.as_str().is_some_and(|text| !text.is_empty());
    match is {
        Id => value
            .as_str()
            .is_some_and(|text| unhex::<16>(text).is_some()),
        Hash => value
            .as_str()
            .is_some_and(|text| unhex::<32>(text).is_some()),
        MaybeId => value.is_null() || fits(Some(value), Id),
        Word => is_word,
        MaybeWord => value.is_null() || is_word,
        Number => value.is_u64(),
        Signed => value.is_i64(),
        Flag => value.is_boolean(),
        Any => value.is_object(),
    }
}

/// Bytes of a line.
const LONGEST: usize = 16 * 1024;

impl Book<'_> {
    pub(super) fn lines(&mut self) {
        let evidence = self.evidence;
        for line in &evidence.record {
            self.form(line);
        }
        let mut lines: Vec<&Line> = evidence.record.iter().collect();
        lines.sort_by_key(|line| line.number("seq"));
        for (at, line) in lines.iter().enumerate() {
            let expected = u64::try_from(at + 1).unwrap_or(u64::MAX);
            if line.number("seq") != Some(expected) {
                let text = format!("a hole or a repetition in seq near {expected}");
                self.fault("record_order", None, text);
                break;
            }
        }
        for (one, next) in lines.iter().zip(lines.iter().skip(1)) {
            let same = one.text("epoch") == next.text("epoch");
            if same && next.number("mono_ms") < one.number("mono_ms") {
                let text = format!("{}: the monotonic clock went back", place(next));
                self.fault("record_order", None, text);
            }
        }
        for (one, next) in evidence.record.iter().zip(evidence.record.iter().skip(1)) {
            if one.file == next.file && one.number("seq") >= next.number("seq") {
                let text = format!("{}: not in the order of seq", place(next));
                self.fault("record_order", None, text);
            }
        }
    }

    fn form(&mut self, line: &Line) {
        let place = place(line);
        let common = [
            ("seq", Number),
            ("at_ms", Number),
            ("mono_ms", Number),
            ("epoch", Id),
        ];
        let Some(own) = fields(line.event()) else {
            let text = format!("{place} has an event the contract does not name");
            self.findings
                .push(Finding::note("record_event", None, text));
            return;
        };
        for (name, is) in common.iter().chain(own) {
            if !fits(line.fields.get(*name), *is) {
                let text = format!("{place}: {} without a right {name}", line.event());
                self.fault("record_shape", None, text);
            }
        }
        let text = line.fields.to_string();
        if text.len() > LONGEST {
            self.fault("record_shape", None, format!("{place} is too long"));
        }
        let marks = &self.evidence.marks;
        if marks.iter().any(|mark| text.contains(mark)) {
            let text = format!("{place} contains text of a question or an answer");
            self.fault("record_leak", None, text);
        }
    }
}

fn place(line: &Line) -> String {
    format!("{}:{}", line.file, line.number)
}
