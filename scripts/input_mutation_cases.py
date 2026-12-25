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
PLACE_SHOWN = "        let next = self.shown();\n        if next == self.place {\n"
FIELD_SHOWN = "                .map_or(Place::Nowhere, |(_, field)| Place::Field(*field)),\n"
NEW_WORLD = "        self.world = world;\n        for (asked, target)"
SETTLED_PLACE = "        self.settle_place(keys, &mut out);\n        let world = &self.world;\n"
SYNC_END = ("        self.outbox.flush(&self.world, &mut out);\n        self.run_late(keys, &mut out);\n"
            "        self.ask(&mut out);\n        out\n    }\n\n    /// Text on its way")
RELEASED = ("            for held in std::mem::take(&mut self.held) {\n"
            "                self.lift(held.claim, &mut out);\n            }\n")
# With every callback and frame.
ASKED_AGAIN = ("            self.outbox.flush(&self.world, &mut out);\n        }\n"
               "        self.ask(&mut out);\n        out\n    }\n")
QUIET_FORGETS = "            self.settled = None;\n            self.prefix.clear();\n            // A syllable whose text"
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
    Case("F06", 0, ((CORE, QUIET_FORGETS, QUIET_FORGETS.replace("            self.settled = None;\n", "")),)),
    Case("F07", 1, (
        (CORE, "        self.finish(&mut out);\n        out.push(Effect::EndSelection);\n",
         "        self.drop_composition();\n        out.push(Effect::EndSelection);\n"),
        (PRESS, "                age: Age::Fresh,\n                drop,\n", "                age: Age::Fresh,\n                drop: true,\n"))),
    Case("F10", 0, ((CORE, PLACE_SHOWN,
        "        let next = self.shown();\n"
        "        if next == self.place || matches!(self.place, Place::Terminal(Slot::Expected(_))) {\n"),)),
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
    Case("F14", 1, ((CORE, "            Place::Field(id) => self.field(*id),\n            Place::Nowhere => None,\n",
        "            Place::Field(_) => Some(&self.terminal),\n            Place::Nowhere => None,\n"),)),
    Case("F15", 0, ((PRESS, ANSWER, "        self.settled = None;\n" + ANSWER),)),
    Case("F15", 1, (*FENCE,
        (CORE, "        self.let_go(&old);\n", "        self.fence = old != Place::Nowhere;\n        self.let_go(&old);\n"),
        (PRESS, ANSWER, "        self.fence = false;\n" + ANSWER),
        (NATIVE, "        self.syllable = ends_in_syllable(text);\n",
         "        if self.fence {\n            return out;\n        }\n        self.syllable = ends_in_syllable(text);\n"))),
    Case("F15", 2, ((CORE, NEW_WORLD,
        "        if self.world.dest == Dest::Gone && world.dest != Dest::Gone {\n            self.settled = None;\n        }\n" + NEW_WORLD),)),
    Case("F18", 0, ((CORE, PLACE_SHOWN,
        "        let next = self.shown();\n"
        "        if next == self.place\n"
        "            || matches!(self.place, Place::Field(id) if self.field(id).is_some())\n        {\n"),)),
    Case("F24", 0, ((CORE, "        if !std::mem::take(&mut self.marker) {\n", "        if !self.marker {\n"),)),
    Case("F25", 0, ((PRESS, LET_GO, LET_GO + "        self.held.clear();\n"), UNKNOWN_IS_NEW)),
    Case("F26", 0, (
        (CORE, "        let echo = self.settled.as_ref().map(|settled| settled.echo);\n",
         "        if self.native.keys_down > 0 {\n            return;\n        }\n"
         "        let echo = self.settled.as_ref().map(|settled| settled.echo);\n"),
        (CORE, ASKED_AGAIN, ASKED_AGAIN.replace("        self.ask(&mut out);\n", "")))),
    Case("F27", 0, (
        (PRESS, "        out.push(Effect::EndSelection);\n"
                "        if let Some(text) = stroke.plain_text(option_is_alt) {\n",
         "        if stroke.plain_text(option_is_alt).is_none() {\n"
         "            out.push(Effect::EndSelection);\n        }\n"
         "        if let Some(text) = stroke.plain_text(option_is_alt) {\n"),
        (NATIVE, "        out.push(Effect::EndSelection);\n        self.send(to, Item::Text(text.into()), true, out);\n",
         "        self.send(to, Item::Text(text.into()), true, out);\n"))),
    Case("F30", 0, (UNKNOWN_IS_NEW,)),
    Case("F30", 1, ((CORE, RELEASED, ""), (PRESS, ANSWER, RECORDED + "        let answer = if repeat || known {\n"))),
    Case("F31", 0, ((PRESS, "            || self.leaving.is_some()\n    }\n",
        "            || self.leaving.is_some()\n            || self.settled.is_some()\n    }\n"),)),
    Case("F31", 1, (*FENCE,
        (CORE, "        self.let_go(&old);\n",
         "        self.fence = !matches!(old, Place::Terminal(_));\n        self.let_go(&old);\n"),
        (PRESS, TYPED, "            if self.fence {\n                return Answer::Taken;\n            }\n" + TYPED))),
    Case("F32", 0, (
        (CORE, SETTLED_PLACE,
         "        let closed = !matches!(self.place, Place::Terminal(_)) && self.world.layers.is_empty();\n"
         "        if !closed {\n            self.settle_place(keys, &mut out);\n        }\n"
         "        let world = &self.world;\n"),
        (PRESS, ANSWER, "        self.settle_place(keys, &mut out);\n" + ANSWER))),
    Case("F33", 0, (
        (CORE, NEW_WORLD,
         "        let appeared = self.world.dest == Dest::Gone && world.dest != Dest::Gone;\n" + NEW_WORLD),
        (CORE, SETTLED_PLACE,
         "        self.settle_place(keys, &mut out);\n"
         "        if appeared && let Dest::Live(target) = &self.world.dest {\n"
         "            self.place = Place::Terminal(Slot::Known(target.clone()));\n        }\n"
         "        let world = &self.world;\n"))),
    Case("F38", 0, ((CORE, "        let open = |id: &LayerId| world.layers.iter().any(|layer| layer.id == *id);\n",
        "        let open = |id: &LayerId| world.layers.last().is_some_and(|layer| layer.id == *id);\n"),)),
    Case("F40", 0, ((NATIVE, "                Place::Field(id) => self.insert_in_field(id, range, &text, &mut out),\n",
        "                Place::Field(_) => {}\n"),)),
    Case("F41", 0, ((NATIVE, "            let goes_on = std::mem::take(&mut self.rest) == text;\n",
        "            if self.awaited.is_empty() && matches!(self.place, Place::Field(_)) {\n"
        "                refuse(Why::FieldRefused, &mut out);\n                self.remember(&text);\n                return out;\n            }\n"
        "            let goes_on = std::mem::take(&mut self.rest) == text;\n"),)),
    Case("F42", 0, ((PRESS, "                Place::Field(id) => self.press_field(id, stroke, may_pass, out),\n",
        "                Place::Field(id) => match self.world.dest.clone() {\n"
        "                    crate::world::Dest::Live(target) if stroke.mods.has(Mods::CONTROL) => {\n"
        "                        self.press_terminal(Slot::Known(target), stroke, latched, may_pass, out)\n                    }\n"
        "                    _ => self.press_field(id, stroke, may_pass, out),\n                },\n"),)),
    Case("F43", 0, ((NATIVE, "        let text = if self.composing() {\n",
        "        if let (Place::Field(_), crate::world::Dest::Live(target)) =\n"
        "            (&self.place, &self.world.dest)\n        {\n"
        "            self.place = Place::Terminal(Slot::Known(target.clone()));\n        }\n"
        "        let text = if self.composing() {\n"),)),
    Case("F46", 0, ((PRESS, "        match keys.route(self.place.kind(), &stroke) {\n",
        "        let route = if at_terminal {\n            keys.route(self.place.kind(), &stroke)\n"
        "        } else {\n            Route::Type\n        };\n        match route {\n"),)),
    Case("F47", 1, ((PRESS, "            latched = std::mem::take(&mut self.latch);\n",
        "            latched = self.latch;\n"
        "            if stroke.text.is_some() {\n                self.latch = Mods::NONE;\n            }\n"),)),
    Case("F48", 0, ((NATIVE, "        if keys.armed() || !self.latch.is_empty() {\n            if let Some(stroke)",
        "        if !self.latch.is_empty() {\n            if let Some(stroke)"),)),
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
        (PRESS, "            } else if at_terminal && stroke.interrupts() {\n", "            } else if false {\n"),
        (PRESS, "        let drop = matches!(self.place, Place::Terminal(_)) && stroke.interrupts();\n", "        let drop = false;\n"))),
    Case("F60", 1, ((NATIVE, "        self.muted = self.typing.take().or(self.muted.take());\n        self.remember(&text);\n",
        "        self.muted = self.typing.take().or(self.muted.take());\n        let _ = text;\n"),)),
    Case("F61", 0, ((CORE, FIELD_SHOWN,
        "                .filter(|(_, field)| self.world.field(*field).is_some_and(|field| field.enabled))\n" + FIELD_SHOWN),)),
)
