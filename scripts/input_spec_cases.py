"""Mistakes the search has to see by itself (see input-mutations.py --spec).

Each is one change of the core and one small search of the lab that has to
report a fault with it, and none without it. An independent review found that
the specification was blind to them.
"""
from dataclasses import dataclass

from input_mutation_cases import CORE, NATIVE, PRESS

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
         ((NATIVE, "            document.insert(range, text);\n", "            document.insert(range.or(Some(0..0)), text);\n"),)),
    Spec("field-return-does-nothing", "find keys 20000 ipad", ("lost",),
         ((PRESS, '            "enter" if !repeat => Some(FieldEvent::Submit(mods.has(Mods::SHIFT))),\n', '            "enter" => None,\n'),)),
    Spec("field-return-again-while-held", "find held,keys 20000 ipad", ("doubled",),
         ((PRESS, '            "enter" if !repeat => ', '            "enter" => '),)),
    Spec("field-escape-does-nothing", "find keys 20000 ipad", ("lost",),
         ((PRESS, '            "escape" if !repeat => Some(FieldEvent::Cancel),\n', '            "escape" => None,\n'),)),
    Spec("field-delete-takes-all", "find keys 20000 ipad", ("lost",),
         ((PRESS, '=> document.delete(key == "backspace", step)', '=> document.delete(key == "backspace", Step::Line)'),)),
    Spec("field-delete-does-nothing", "find keys 20000 ipad", ("lost",),
         ((PRESS, '=> document.delete(key == "backspace", step)', "=> false"),)),
    Spec("field-letter-does-not-repeat", "find held 20000 ipad", ("lost",),
         ((PRESS, "                    Place::Field(id) => self.insert_in_field(id, None, &text, out),\n", "                    Place::Field(_) => {}\n"),)),
    Spec("shortcut-does-nothing", "find none 20000 ipad", ("lost",),
         ((PRESS, "                self.hold(&stroke.key, Claim::Spent);\n                out.push(Effect::Run(command, self.place.kind()));\n",
           "                self.hold(&stroke.key, Claim::Spent);\n                let _ = command;\n"),)),
    # Letters for an input source: it gets them, with a hardware keyboard too.
    Spec("no-letter-is-ever-composed", "find compose 20000 ipad", ("raw",),
         ((PRESS, "        self.await_text(None, false);\n        self.ask(&mut out);\n        (true, out)\n", "        (false, out)\n"),)),
    Spec("a-field-composes-nothing", "find compose 20000 mac", ("raw",),
         ((PRESS, "            || keys.armed()\n            || !self.latch.is_empty()\n            || !self.late.is_empty()\n",
           "            || matches!(self.place, Place::Field(_))\n            || keys.armed()\n            || !self.latch.is_empty()\n            || !self.late.is_empty()\n"),)),
    # The state in which every letter is raw until somebody taps.
    Spec("raw-after-the-keyboard-was-lost", "find compose,responder 20000 ipad", ("raw", "dead"),
         ((CORE, "    pub(crate) telling: bool,\n}\n", "    pub(crate) telling: bool,\n    pub(crate) resigned: bool,\n}\n"),
          (CORE, "            telling: false,\n        }\n", "            telling: false,\n            resigned: false,\n        }\n"),
          (CORE, "        self.native = native;\n", "        self.native = native;\n        self.resigned |= !native.responder;\n"),
          (PRESS, "            || keys.armed()\n            || !self.latch.is_empty()\n            || !self.late.is_empty()\n",
           "            || self.resigned\n            || keys.armed()\n            || !self.latch.is_empty()\n            || !self.late.is_empty()\n"))),
)
