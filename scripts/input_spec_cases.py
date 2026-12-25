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
)
