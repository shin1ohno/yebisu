"""Mistakes the search has to see by itself (see input-mutations.py --spec).

Each is one change of the core and one small search of the lab that has to
report a fault with it, and none without it. An independent review found that
the specification was blind to them.
"""
from dataclasses import dataclass

from input_mutation_cases import (
    ACCENT,
    AT_REST,
    CORE,
    FIELD_RS,
    LET_GO,
    NATIVE,
    OUTBOX,
    PRESS,
    RELEASED,
    SYLLABLE,
    TAPE,
)

__all__ = ["CORE", "SPECS", "Spec"]


@dataclass(frozen=True)
class Spec:
    name: str
    # Arguments of bin/explore: surfaces, groups, limit, timing.
    search: str
    # The faults of which the search has to report at least one.
    faults: tuple
    edits: tuple


SPECS = (
    # Fields: the order of the text, one letter for one Delete, repeats, and
    # an event or a command for every key that is no text.
    Spec("field-text-at-the-front", "find none 20000 ipad", ("overtaken",),
         ((FIELD_RS, "            document.insert(range, text);\n", "            document.insert(range.or(Some(0..0)), text);\n"),)),
    Spec("field-return-does-nothing", "find keys 20000 ipad", ("lost",),
         ((FIELD_RS, '            "enter" if !repeat => Some(FieldEvent::Submit(mods.has(Mods::SHIFT))),\n', '            "enter" => None,\n'),)),
    Spec("field-return-again-while-held", "find held,keys 20000 ipad", ("doubled",),
         ((FIELD_RS, '            "enter" if !repeat => ', '            "enter" => '),)),
    Spec("field-escape-does-nothing", "find keys 20000 ipad", ("lost",),
         ((FIELD_RS, '            "escape" if !repeat => Some(FieldEvent::Cancel),\n', '            "escape" => None,\n'),)),
    Spec("field-delete-takes-all", "find keys 20000 ipad", ("lost",),
         ((FIELD_RS, '=> document.delete(key == "backspace", step)', '=> document.delete(key == "backspace", Step::Line)'),)),
    Spec("field-delete-does-nothing", "find keys 20000 ipad", ("lost",),
         ((FIELD_RS, '=> document.delete(key == "backspace", step)', "=> false"),)),
    Spec("field-letter-does-not-repeat", "find held 20000 ipad", ("lost",),
         ((PRESS, "                    Place::Field(id) => self.insert_in_field(id, None, &text, out),\n", "                    Place::Field(_) => {}\n"),)),
    Spec("shortcut-does-nothing", "find none 20000 ipad", ("lost",),
         ((PRESS, "                self.hold(&stroke.key, claim);\n                out.push(Effect::Run(command, self.place.kind()));\n",
           "                self.hold(&stroke.key, claim);\n                let _ = command;\n"),)),
    # Letters for an input source: it gets them, with a hardware keyboard too.
    Spec("no-letter-is-ever-composed", "find compose 20000 ipad", ("raw",),
         ((PRESS, "        self.ask(&mut out);\n"
           "        (self.late.is_empty(), out)\n",
           "        self.ask(&mut out);\n"
           "        (false, out)\n"),)),
    Spec("a-field-composes-nothing", "find compose 20000 mac", ("raw",),
         ((PRESS, "            || !self.native.responder\n"
           "            || self.takes_keys(keys)\n",
           "            || !self.native.responder\n"
           "            || matches!(self.place, Place::Field(_))\n"
           "            || self.takes_keys(keys)\n"),)),
    # The state in which every letter is raw until somebody taps.
    Spec("raw-after-the-keyboard-was-lost", "find compose,responder 20000 ipad", ("raw", "dead"),
         ((CORE, "    pub(crate) moving: bool,\n}\n", "    pub(crate) moving: bool,\n    pub(crate) resigned: bool,\n}\n"),
          (CORE, "            moving: false,\n        }\n", "            moving: false,\n            resigned: false,\n        }\n"),
          (TAPE, AT_REST, AT_REST.replace("moving,\n", "moving,\n            resigned: _,\n")),
          (CORE, "        self.native = native;\n", "        self.native = native;\n        self.resigned |= !native.responder;\n"),
          (PRESS, "            || self.takes_keys(keys)\n            || !self.late.is_empty()\n",
           "            || self.resigned\n            || self.takes_keys(keys)\n            || !self.late.is_empty()\n"))),
    # Releases: the program that asked for them gets each one, once.
    Spec("no-release-when-a-key-goes-up", "find releases,keys 20000 ipad", ("stuck",),
         ((PRESS, "            self.send(to, Item::Key(stroke, Phase::Release), true, out);\n        }\n    }\n\n    /// The place changes",
           "            let _ = (to, stroke);\n        }\n    }\n\n    /// The place changes"),)),
    Spec("no-release-when-the-place-changes", "find releases,keys 20000 ipad", ("stuck",),
         ((PRESS, LET_GO, LET_GO.replace("                    .push(to, Item::Key(stroke, Phase::Release), true);\n", "                    .retain_nothing(to, stroke);\n")),
          (OUTBOX, "    pub(crate) fn len(&self) -> usize {\n", "    pub(crate) fn retain_nothing(&self, _: Slot<T>, _: crate::key::Stroke) {}\n    pub(crate) fn len(&self) -> usize {\n"))),
    Spec("a-release-twice", "find releases,keys 20000 ipad", ("doubled",),
         ((PRESS, "            self.send(to, Item::Key(stroke, Phase::Release), true, out);\n        }\n    }\n\n    /// The place changes",
           "            self.send(to.clone(), Item::Key(stroke.clone(), Phase::Release), true, out);\n"
           "            self.send(to, Item::Key(stroke, Phase::Release), true, out);\n        }\n    }\n\n    /// The place changes"),)),
    Spec("a-release-nobody-asked-for", "find keys 20000 ipad", ("doubled",),
         ((PRESS, "                release: self.world.options.report_all,\n",
           "                release: true,\n"),)),
    Spec("a-release-for-the-terminal-shown-now", "find releases,keys,host 20000 ipad", ("misrouted",),
         ((PRESS, LET_GO, LET_GO.replace("push(to,", "push(self.world.reach.first().cloned().map_or(to, Slot::Known),")),)),
    # What can no longer arrive is refused aloud.
    Spec("nothing-is-ever-refused-aloud", "find connection 20000 ipad", ("silent",),
         ((OUTBOX, "        out.push(Effect::Refused(why));\n", "        let _ = why;\n"),)),
    Spec("a-composition-goes-with-its-terminal", "find compose,connection 20000 mac", ("silent",),
         ((CORE, "                refuse(why, out);\n                self.refused = ", "                let _ = why;\n                self.refused = "),)),
    Spec("an-accent-goes-with-its-terminal", "find accent,connection 20000 ipad", ("lost",),
         ((CORE, "            refuse(why, out);\n        }\n", "            let _ = why;\n        }\n"),)),
    Spec("a-failed-switch-takes-its-text-along", "find switch 20000 ipad", ("silent",),
         ((OUTBOX, "Slot::Expected(_) => Some(Why::SwitchFailed),", "Slot::Expected(_) => { continue; }"),)),
    Spec("no-word-when-there-is-no-cursor", "find connection 20000 ipad", ("silent",),
         ((PRESS, "                        refuse(Why::NoCursor, out);\n", ""),)),
    # Command-V in a field.
    Spec("field-paste-at-the-front", "find paste 20000 ipad", ("overtaken",),
         ((FIELD_RS, "            self.insert_in_field(id, None, &text, &mut out);\n"
           "        }\n"
           "        self.ask",
           "            self.insert_in_field(id, Some(0..0), &text, &mut out);\n"
           "        }\n"
           "        self.ask"),)),
    Spec("field-paste-does-nothing", "find paste 20000 ipad", ("lost",),
         ((FIELD_RS, '            "v" if command && !repeat => Some(FieldEvent::Paste),\n', '            "v" if command && !repeat => None,\n'),)),
    Spec("a-paste-behind-a-composition-is-lost", "find paste,compose 20000 ipad", ("lost",),
         ((PRESS, "                || stroke.mods.has(Mods::COMMAND)\n", ""),)),
    # A menu or a button pastes. No key has ended the word or the accent.
    Spec("a-tapped-paste-replaces-the-word", "find paste,compose 40000 ipad", ("lost",),
         ((PRESS, "                Late::Insert(text) => {\n                    self.finish(out);\n", "                Late::Insert(text) => {\n"),)),
    Spec("a-tapped-paste-that-fails-holds-all-back", "find paste,compose 40000 ipad", ("lost", "dead"),
         ((CORE, "        self.late.retain(|late| !late.pastes(id));\n", ""),)),
    Spec("a-failed-paste-keeps-a-word-that-is-over", "find paste,compose,responder 80000 ipad", ("lost", "overtaken"),
         ((CORE, "            // Only the paste kept the word here that UIKit has ended.\n            self.finish(&mut out);\n", ""),)),
    Spec("a-tapped-paste-overtakes-the-accent", "find paste,accent 20000 ipad", ("overtaken",),
         ((FIELD_RS, "        self.leave_accent(&mut out);\n        let waits = ", "        let waits = "),)),
    # Tab and a function key.
    Spec("tab-stays-in-its-field", "hosts others 20000 ipad", ("lost",),
         ((FIELD_RS, "                self.next_field(id, mods.has(Mods::SHIFT));\n", ""),)),
    Spec("tab-in-a-field-goes-to-the-terminal", "find others 20000 ipad", ("doubled",),
         ((PRESS, "                Place::Field(id) => self.press_field(id, stroke, may_pass, out),\n",
           "                Place::Field(id) => match self.world.dest.clone() {\n"
           '                    crate::world::Dest::Live(target) if stroke.key == "tab" => {\n'
           "                        self.press_terminal(Slot::Known(target), stroke, latched, may_pass, out)\n                    }\n"
           "                    _ => self.press_field(id, stroke, may_pass, out),\n                },\n"),)),
    Spec("a-function-key-is-lost", "find others 20000 ipad", ("lost",),
         ((PRESS, "        let mut stroke = stroke.clone();\n"
           "        if !pressed {\n",
           "        if stroke.key == \"f1\" {\n"
           "            return Answer::Taken;\n"
           "        }\n"
           "        let mut stroke = stroke.clone();\n"
           "        if !pressed {\n"),)),
    # Orders the search did not offer before.
    Spec("late-text-goes-to-the-place-shown-now", "find compose,host 40000 mac", ("misrouted",),
         ((CORE, "        if self.moving || self.is_clean() {\n",
           "        if true {\n"),)),
    Spec("an-answer-counts-only-with-its-frame", "find switch 20000 ipad", ("lost", "silent"),
         ((CORE, "            self.answered(asked, &target);\n",
           "            if matches!(self.world.dest, Dest::Live(_)) {\n                self.answered(asked, &target);\n            }\n"),)),
    Spec("keys-of-a-lost-keyboard-stay-down", "find keyboard,releases,keys 20000 ipad", ("stuck",),
         ((CORE, RELEASED, ""),)),
    Spec("a-held-key-makes-the-next-place-deaf", "find held,compose 60000 mac", ("lost", "raw", "misrouted", "dead"),
         ((CORE, "            self.busy = false;\n"
           "            self.deaf = false;\n",
           "            self.busy = false;\n"),
          (PRESS, "        self.owed = None;\n"
           "        self.deaf = false;\n",
           "        self.owed = None;\n"),)),
    # A prefix chord, a plain quote, and Option as Alt.
    Spec("a-composing-letter-misses-its-chord", "find prefix,compose,soft 20000 ipad", ("lost",),
         ((NATIVE, "Stroke::from_text(text).filter(|_| self.takes_keys(keys))",
           "Stroke::from_text(text).filter(|_| !self.latch.is_empty())"),)),
    Spec("a-chord-outlives-its-place", "find prefix,switch 20000 ipad", ("lost",),
         ((CORE, "        keys.disarm();\n", ""),)),
    Spec("a-plain-quote-waits-for-uikit", "find accent,keys 20000 ipad", ("lost", "overtaken"),
         ((ACCENT, "        self.world.options.arrival == Arrival::NextTurn\n            && self.place.is_text()\n",
           "        self.place.is_text()\n"),)),
    Spec("an-input-source-takes-alt-b", "find option,compose 20000 ipad", ("lost",),
         ((PRESS, "        if alt_key\n            || digits\n", "        if digits\n"),)),
    Spec("option-types-its-symbol-at-the-terminal", "find option 20000 ipad", ("lost", "doubled"),
         ((PRESS, "        Some(match stroke.plain_text(option_is_alt) {\n",
           "        Some(match stroke.plain_text(option_is_alt && latched.has(Mods::ALT)) {\n"),)),
    # What the model learned from the recordings.
    Spec("zhuyin-loses-its-word-to-escape", "find zhuyin,keys 20000 ipad", ("lost",),
         ((PRESS, '"escape" if plain && !is_zhuyin(self.front_text()) => self.drop_composition(),',
           '"escape" if plain => self.drop_composition(),'),)),
    Spec("pinyin-keeps-its-gaps", "find pinyin 20000 ipad", ("doubled",),
         ((CORE, '        let text = &text.replace(GAP, "");\n        match place {\n', "        let text = &text.to_owned();\n        match place {\n"),)),
    Spec("a-second-key-overtakes-the-front", "hosts filled,korean 20000 ipad", ("lost", "misrouted", "doubled"),
         ((CORE, "        if self.moving || self.is_clean() {\n", "        if true {\n"),)),
    Spec("command-stays-command", "find command 20000 ipad", ("lost",),
         ((PRESS, "        if options.command_is_control && stroke.mods.has(Mods::COMMAND) {\n", "        if false {\n"),)),
    Spec("a-job-reads-another-text", "hosts job,compose 20000 ipad", ("misrouted", "lost", "doubled"),
         ((CORE, "        self.end_in_a_busy_field(&mut out);\n", ""),)),
    # UIKit is told while the next letter is still to come.
    Spec("a-syllable-falls-apart", "find korean 40000 fast", ("raw",),
         ((CORE, "            || (self.recount && !self.front_composing())\n",
           "            || (self.recount && !self.front_composing())\n            || (self.syllable && self.awaits_text())\n"),)),
)
