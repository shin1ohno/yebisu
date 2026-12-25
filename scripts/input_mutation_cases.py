"""The changes that put past input faults back (see input-mutations.py)."""
from dataclasses import dataclass

CORE = "crates/yebisu-input/src/core.rs"
NATIVE = "crates/yebisu-input/src/native.rs"
FIELD_RS = "crates/yebisu-input/src/field.rs"
OUTBOX = "crates/yebisu-input/src/outbox.rs"
PRESS = "crates/yebisu-input/src/press.rs"
TAPE = "crates/yebisu-input/src/trace/tape.rs"
WORLD = "crates/yebisu-input/src/world.rs"
ADAPTER = "crates/yebisu-input-lab/src/fresh.rs"


@dataclass(frozen=True)
class Case:
    """`fault` and the part of its record: 0 is the record, 1 its first `more`.

    An edit is (file, text that occurs once, what takes its place)."""
    fault: str
    part: int
    edits: tuple

    @property
    def name(self):
        return f"{self.fault}.{self.part}" if self.part else self.fault


ANSWER = "        let answer = if repeat {\n"
RECORDED = "        let known = self.held.iter().any(|held| held.key == stroke.key);\n"
# A repeat of a key without a record is taken for a new press.
UNKNOWN_IS_NEW = (PRESS, ANSWER, RECORDED + "        let answer = if repeat && known {\n")
SPENT = ("        let spent = self\n            .held\n            .iter()\n"
         "            .any(|held| held.key == stroke.key && held.claim == Claim::Spent);\n")
FIELD_SHOWN = "                .map_or(Place::Nowhere, |(_, field)| Place::Field(*field)),\n"
NEW_WORLD = "        self.world = world;\n        for (asked, target)"
RELEASED = ("            for held in std::mem::take(&mut self.held) {\n"
            "                self.lift(held.claim, &mut out);\n            }\n")
# With every callback and frame.
ASKED_AGAIN = ("            self.outbox.flush(&self.world, &mut out);\n        }\n"
               "        self.ask(&mut out);\n        out\n    }\n")
# A trace begins where none of the core's fields holds anything; it names them all.
AT_REST = "            moving,\n        } = self;\n"
# A flag as the old code had one: typed text is dropped while it is up.
FENCE = ((CORE, "    pub(crate) moving: bool,\n}\n", "    pub(crate) moving: bool,\n    pub(crate) fence: bool,\n}\n"),
         (CORE, "            moving: false,\n        }\n", "            moving: false,\n            fence: false,\n        }\n"),
         (TAPE, AT_REST, AT_REST.replace("moving,\n", "moving,\n            fence: _,\n")))
LET_GO = "                    .push(to, Item::Key(stroke, Phase::Release), true);\n            }\n        }\n"
TYPED = ("            let text = text.to_owned();\n            self.hold(\n                &stroke.key,\n"
         "                Claim::Typed {\n                    place: Place::Terminal(to.clone()),\n")

CASES = (
    Case("F01", 0, ((OUTBOX, "                    out.push(Effect::Send(target.clone(), entry.item));\n",
        "                    let now = match &world.dest {\n"
        "                        Dest::Live(now) | Dest::Pending(now) => now,\n"
        "                        _ => target,\n                    };\n"
        "                    out.push(Effect::Send(now.clone(), entry.item));\n"),)),
    Case("F01", 1, ((NATIVE, "            && document.edit_marked(range, text)\n",
        "            && false\n            && document.edit_marked(range, text)\n"),)),
    Case("F02", 0, ((ADAPTER, "        (Link::Up, Some(name), _) => Dest::Expected(request(name)),\n",
        "        (Link::Up, Some(_), Some(term)) => Dest::Live(term),\n"
        "        (Link::Up, Some(name), None) => Dest::Expected(request(name)),\n"),)),
    Case("F03", 0, ((PRESS, ANSWER, SPENT + "        let answer = if repeat && !spent {\n"),)),
    Case("F04", 0, (
        (CORE, RELEASED,
         "            let (spent, held): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)\n"
         "                .into_iter()\n"
         "                .partition(|held| held.claim == crate::press::Claim::Spent);\n"
         "            self.held = spent;\n"
         "            for held in held {\n                self.lift(held.claim, &mut out);\n            }\n"),
        (PRESS, ANSWER, SPENT + "        let answer = if repeat || spent {\n"))),
    # What UIKit still has marked and is over here is never forgotten.
    Case("F06", 0, (
        (NATIVE, "            let text = self.front_text().to_owned();\n"
         "            self.ends(&text);\n"
         "            self.commit(&text, out);\n"
         "            self.stale = true;\n"
         "        }\n"
         "    }\n"
         "\n"
         "    /// The composition `marked` is over",
         "            let text = self.front_text().to_owned();\n"
         "            self.ends(&text);\n"
         "            self.commit(&text, out);\n"
         "            self.over = text;\n"
         "            self.stale = true;\n"
         "        }\n"
         "    }\n"
         "\n"
         "    /// The composition `marked` is over"),
        (CORE, "            self.syllable = false;\n"
         "            self.over.clear();\n"
         "        }\n"
         "        stale\n",
         "            self.syllable = false;\n"
         "        }\n"
         "        stale\n"),
    )),
    Case("F07", 1, (
        (PRESS, "                Late::Paste { id, ready } => {\n"
         "                    self.finish(out);\n",
         "                Late::Paste { id, ready } => {\n"
         "                    self.drop_composition();\n"),
    )),
    Case("F10", 0, (
        (CORE, "        let next = self.shown();\n"
         "        if next != self.place {\n",
         "        let next = self.shown();\n"
         "        if next != self.place && !matches!(self.place, Place::Terminal(Slot::Expected(_))) {\n"),
    )),
    Case("F10", 1, ((WORLD, "            || self.reach.contains(target)\n", ""),)),
    Case("F13", 0, ((CORE, FIELD_SHOWN,
        "                .map(|(_, field)| Place::Field(*field))\n"
        "                .unwrap_or_else(|| match &self.world.dest {\n"
        "                    Dest::Pending(target) | Dest::Live(target) => {\n"
        "                        Place::Terminal(Slot::Known(target.clone()))\n                    }\n"
        "                    _ => Place::Nowhere,\n                }),\n"),)),
    Case("F14", 0, (
        (PRESS, "                        refuse(Why::NoCursor, out);\n                    }\n"
                "                    self.hold(&stroke.key, Claim::Spent);\n",
         "                        refuse(Why::NoCursor, out);\n                    }\n"),
        UNKNOWN_IS_NEW)),
    Case("F14", 1, (
        (CORE, "            Place::Field(id) => self.field(*id),\n"
         "            // UIKit goes on with what it had in the place that is gone.\n",
         "            Place::Field(_) => Some(&self.scratch),\n"
         "            // UIKit goes on with what it had in the place that is gone.\n"),
    )),
    # The place UIKit works on follows the person with the next key, before the late text has come.
    Case("F15", 0, (
        (CORE, "    fn follow(&mut self) {\n",
         "    pub(crate) fn follow(&mut self) {\n"),
        (PRESS, "        let mut stroke = stroke.clone();\n"
         "        if !pressed {\n",
         "        if self.front != self.place {\n"
         "            self.finish(out);\n"
         "            self.follow();\n"
         "        }\n"
         "        let mut stroke = stroke.clone();\n"
         "        if !pressed {\n"),
    )),
    Case("F15", 1, (
        *FENCE,
        (CORE, "            self.let_go(&old);\n",
         "            self.fence = old != Place::Nowhere;\n"
         "            self.let_go(&old);\n"),
        (PRESS, ANSWER, "        self.fence = false;\n" + ANSWER),
        (NATIVE, "        self.busy = true;\n"
         "        self.end_ended(&mut out);\n"
         "        let again = ",
         "        if self.fence {\n"
         "            return out;\n"
         "        }\n"
         "        self.busy = true;\n"
         "        self.end_ended(&mut out);\n"
         "        let again = "),
    )),
    # What is composed goes along to the terminal of the new connection.
    Case("F15", 2, (
        (CORE, NEW_WORLD, "        let appeared = self.world.dest == Dest::Gone && world.dest != Dest::Gone;\n" + NEW_WORLD),
        (CORE, "        self.settle_place(keys);\n"
         "        self.end_in_a_busy_field(&mut out);\n",
         "        self.settle_place(keys);\n"
         "        self.end_in_a_busy_field(&mut out);\n"
         "        if appeared {\n"
         "            self.front = self.place.clone();\n"
         "        }\n"),
    )),
    Case("F18", 0, (
        (CORE, "        self.fields.retain(|(id, _)| world.field(*id).is_some());\n",
         ""),
        (CORE, "        let next = self.shown();\n"
         "        if next != self.place {\n",
         "        let next = self.shown();\n"
         "        if next != self.place\n"
         "            && !matches!(self.place, Place::Field(id) if self.field(id).is_some())\n"
         "        {\n"),
    )),
    Case("F24", 0, ((CORE, "        if !std::mem::take(&mut self.marker) {\n", "        if !self.marker {\n"),)),
    Case("F25", 0, ((PRESS, LET_GO, LET_GO + "        self.held.clear();\n"), UNKNOWN_IS_NEW)),
    Case("F26", 0, (
        (CORE, "        if !self.marker && (self.must_deliver()",
         "        if !self.marker && self.native.keys_down == 0 && (self.must_deliver()"),
        (CORE, ASKED_AGAIN, ASKED_AGAIN.replace("        self.ask(&mut out);\n", "")),
    )),
    Case("F27", 0, (
        (PRESS, "        out.push(Effect::EndSelection);\n"
         "        let claim = match &item {\n",
         "        if matches!(item, Item::Key(..)) {\n"
         "            out.push(Effect::EndSelection);\n"
         "        }\n"
         "        let claim = match &item {\n"),
        (NATIVE, "        if self.front == self.place {\n"
         "            out.push(Effect::EndSelection);\n"
         "        }\n"
         "        self.send(to, Item::Text(text.into()), true, out);\n",
         "        self.send(to, Item::Text(text.into()), true, out);\n"),
    )),
    Case("F30", 0, (UNKNOWN_IS_NEW,)),
    Case("F30", 1, ((CORE, RELEASED, ""), (PRESS, ANSWER, RECORDED + "        let answer = if repeat || known {\n"))),
    # A key that waits is no reason to ask UIKit for what it has.
    Case("F31", 0, (
        (CORE, "            || !self.late.is_empty()\n"
         "            || (self.stale",
         "            || (self.stale"),
    )),
    Case("F31", 1, (
        *FENCE,
        (CORE, "            self.let_go(&old);\n",
         "            self.fence = !matches!(old, Place::Terminal(_));\n"
         "            self.let_go(&old);\n"),
        (PRESS, "        if may_pass && self.goes_to_uikit(&stroke, latched) {\n",
         "        if self.fence && matches!(item, Item::Text(_)) {\n"
         "            return Answer::Taken;\n"
         "        }\n"
         "        if may_pass && self.goes_to_uikit(&stroke, latched) {\n"),
    )),
    Case("F32", 0, (
        (CORE, "        self.settle_place(keys);\n"
         "        self.end_in_a_busy_field(&mut out);\n",
         "        let closed = !matches!(self.place, Place::Terminal(_)) && self.world.layers.is_empty();\n"
         "        if !closed {\n"
         "            self.settle_place(keys);\n"
         "        }\n"
         "        self.end_in_a_busy_field(&mut out);\n"),
        (PRESS, ANSWER, "        self.settle_place(keys);\n" + ANSWER),
    )),
    Case("F33", 0, (
        (CORE, NEW_WORLD, "        let appeared = self.world.dest == Dest::Gone && world.dest != Dest::Gone;\n" + NEW_WORLD),
        (CORE, "        self.settle_place(keys);\n"
         "        self.end_in_a_busy_field(&mut out);\n",
         "        self.settle_place(keys);\n"
         "        self.end_in_a_busy_field(&mut out);\n"
         "        if appeared && let Dest::Live(target) = &self.world.dest {\n"
         "            self.place = Place::Terminal(Slot::Known(target.clone()));\n"
         "            self.front = self.place.clone();\n"
         "        }\n"),
    )),
    Case("F38", 0, ((CORE, "        let open = |id: &LayerId| world.layers.iter().any(|layer| layer.id == *id);\n",
        "        let open = |id: &LayerId| world.layers.last().is_some_and(|layer| layer.id == *id);\n"),)),
    Case("F40", 0, (
        (NATIVE, "                    self.stale |= self.try_insert(id, range, &text, &mut out) != Taken::Whole;\n",
         "                    let _ = (id, Taken::Whole);\n"),
    )),
    Case("F41", 0, ((NATIVE, "            let goes_on = std::mem::take(&mut self.rest) == text;\n",
        "            if self.native.keys_down == 0 && matches!(self.place, Place::Field(_)) {\n"
        "                refuse(Why::FieldRefused, &mut out);\n                return out;\n            }\n"
        "            let goes_on = std::mem::take(&mut self.rest) == text;\n"),)),
    Case("F42", 0, ((PRESS, "                Place::Field(id) => self.press_field(id, stroke, may_pass, out),\n",
        "                Place::Field(id) => match self.world.dest.clone() {\n"
        "                    crate::world::Dest::Live(target) if stroke.mods.has(Mods::CONTROL) => {\n"
        "                        self.press_terminal(Slot::Known(target), stroke, latched, may_pass, out)\n                    }\n"
        "                    _ => self.press_field(id, stroke, may_pass, out),\n                },\n"),)),
    Case("F43", 0, (
        (NATIVE, "        self.end_ended(&mut out);\n"
         "        let text = self.without_old(text);\n",
         "        if let (Place::Field(_), crate::world::Dest::Live(target)) =\n"
         "            (&self.place, &self.world.dest)\n"
         "        {\n"
         "            self.place = Place::Terminal(Slot::Known(target.clone()));\n"
         "            self.front = self.place.clone();\n"
         "        }\n"
         "        self.end_ended(&mut out);\n"
         "        let text = self.without_old(text);\n"),
    )),
    Case("F46", 0, ((PRESS, "        match keys.route(self.place.kind(), &stroke) {\n",
        "        let route = if matches!(self.place, Place::Terminal(_)) {\n            keys.route(self.place.kind(), &stroke)\n"
        "        } else {\n            Route::Type\n        };\n        match route {\n"),)),
    Case("F47", 1, (
        (PRESS, "        let latched = std::mem::take(&mut self.latch);\n"
         "        stroke.mods",
         "        let latched = self.latch;\n"
         "        if stroke.text.is_some() {\n"
         "            self.latch = Mods::NONE;\n"
         "        }\n"
         "        stroke.mods"),
    )),
    Case("F48", 0, (
        (PRESS, "        self.front == self.place && (keys.armed() || !self.latch.is_empty())\n",
         "        let _ = keys;\n"
         "        self.front == self.place && !self.latch.is_empty()\n"),
    )),
    Case("F49", 0, ((CORE, "        self.outbox.answered(asked, target);\n", ""),)),
    Case("F52", 1, ((ADAPTER, "        let hidden = app.small && app.top().is_none();\n", "        let hidden = false;\n"),)),
    Case("F53", 0, ((CORE, NEW_WORLD,
        "        self.world = world;\n        if self.world.dest == Dest::Gone {\n"
        "            self.world.layers.clear();\n        }\n        for (asked, target)"),)),
    Case("F55", 1, ((CORE, "                Dest::Pending(target) | Dest::Live(target) => {\n                    Place::Terminal",
        "                Dest::Pending(_) => Place::Nowhere,\n                Dest::Live(target) => {\n                    Place::Terminal"),)),
    Case("F57", 0, ((ADAPTER, "        app.hardware || hidden || self.core.place().is_text()\n",
        "        app.hardware || hidden || (self.core.place().is_text() && !app.waiting)\n"),)),
    Case("F60", 0, (
        (PRESS, "                || (stroke.key == \"enter\" && self.awaits_text())\n"
         "                || (stroke.interrupts() && matches!(self.place, Place::Terminal(_)));\n",
         "                || (stroke.key == \"enter\" && self.awaits_text());\n"),
    )),
    # Control-C acts before UIKit has delivered the letters typed before it.
    Case("F60", 1, (
        (PRESS, "                || (stroke.key == \"enter\" && self.awaits_text())\n"
         "                || (stroke.interrupts() && matches!(self.place, Place::Terminal(_)));\n",
         "                || (stroke.key == \"enter\" && self.awaits_text());\n"),
        (PRESS, "            if self.composes() && may_pass {\n",
         "            if self.composes() && may_pass && !stroke.interrupts() {\n"),
    )),
    Case("F61", 0, ((CORE, FIELD_SHOWN,
        "                .filter(|(_, field)| self.world.field(*field).is_some_and(|field| field.enabled))\n" + FIELD_SHOWN),)),
)
