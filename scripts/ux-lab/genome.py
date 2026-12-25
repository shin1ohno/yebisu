"""What a design is, and how a night proposes a thousand of them.

A design is a JSON object of the fields of `shell/design.rs` that differ from
`Design::default()`. The lab prints the defaults (`describe`), so a field that
another branch adds is searched as soon as `space.json` names its values; a
switch (true or false) needs no entry at all.
"""
import hashlib
import json
from pathlib import Path


class BadDesign(ValueError):
    """A design that names something the lab does not have."""


def number(value):
    """One spelling for equal numbers: 44.0 is 44, an f32's 0.3499999940 is 0.35."""
    if isinstance(value, float):
        value = round(value, 4)
        return int(value) if value == int(value) else value
    if isinstance(value, dict):
        return {key: number(part) for key, part in value.items()}
    if isinstance(value, list):
        return [number(part) for part in value]
    return value


def canonical(design):
    return json.dumps(number(design), sort_keys=True, separators=(',', ':'), ensure_ascii=True)


def design_id(design):
    return 'd-' + hashlib.sha256(canonical(design).encode()).hexdigest()[:10]


class Space:
    """The genome of one lab: `space.json` narrowed to the fields it has."""

    def __init__(self, space, defaults):
        self.defaults = {name: number(value) for name, value in defaults.items()}
        self.values, self.needs = {}, {}
        #: Fields of space.json this lab does not have (yet).
        self.absent = []
        #: Fields of the lab nobody gave values for: they stay at the default.
        self.unsearched = []
        entries = space.get('fields', {})
        for name, entry in entries.items():
            if name not in self.defaults:
                self.absent.append(name)
                continue
            values = [number(value) for value in entry['values']]
            if self.defaults[name] not in values:
                values.insert(0, self.defaults[name])
            self.values[name] = values
            needs = entry.get('needs', [])
            self.needs[name] = [needs] if isinstance(needs, dict) else needs
        for name, value in self.defaults.items():
            if name in entries:
                continue
            if name in space.get('never', []) or name in space.get('idle', {}):
                continue
            if isinstance(value, bool):
                self.values[name], self.needs[name] = [value, not value], []
            else:
                self.unsearched.append(name)

    def active(self, name, design):
        """Whether the field changes anything: one of its `needs` holds. What
        they say of fields this lab does not have is left out."""
        needs = [{field: allowed for field, allowed in need.items() if field in self.defaults}
                 for need in self.needs.get(name, [])]
        needs = [need for need in needs if need]
        return not needs or any(all(design.get(field, self.defaults[field]) in [number(value) for value in allowed]
                                    for field, allowed in need.items()) for need in needs)

    def clean(self, design):
        """The design without defaults and without fields that change nothing,
        so that designs that draw the same have the same id."""
        design = number(design or {})
        unknown = sorted(set(design) - set(self.defaults))
        if unknown:
            raise BadDesign('the lab has no field ' + ', '.join(unknown))
        design = {name: value for name, value in design.items() if value != self.defaults[name]}
        while True:
            idle = [name for name in design if not self.active(name, design)]
            if not idle:
                return design
            for name in idle:
                del design[name]

    def random(self, rng, keep_default=0.45):
        design = {}
        for name, values in self.values.items():
            if rng.random() >= keep_default:
                design[name] = rng.choice(values)
        return self.clean(design)

    def mutate(self, rng, design, changes=None):
        design = dict(design)
        searched = [name for name in self.values if self.active(name, design)]
        for name in rng.sample(searched, min(changes or rng.choice((1, 1, 2, 3)), len(searched))):
            now = design.get(name, self.defaults[name])
            design[name] = rng.choice([value for value in self.values[name] if value != now])
        return self.clean(design)

    def cross(self, rng, one, other):
        """Each field from either parent."""
        both = {**self.defaults, **one}, {**self.defaults, **other}
        return self.clean({name: rng.choice(both)[name] for name in self.values})

    def without_each(self, design):
        """The design with each of its fields put back to the default: which
        parts a winner needs."""
        return {name: self.clean({key: value for key, value in design.items() if key != name})
                for name in sorted(design)}


def load_named(folder):
    """The designs people wrote down: `{"about", "design", "role"}` by file name."""
    named = {}
    for path in sorted(Path(folder).glob('*.json')):
        entry = json.loads(path.read_text(encoding='utf-8'))
        if 'design' not in entry:
            entry = {'design': entry}
        named[path.stem] = {'design': entry['design'], 'about': entry.get('about', ''),
                            'role': entry.get('role', 'idea')}
    return named


def propose(space, count, named, previous, rng, notes):
    """`count` different designs: today's app, the named ones, last night's
    best with changes and mixtures of them, and fresh random ones.

    Returns `{id: {"design", "name", "origin", "role"}}` in order.
    """
    designs = {}

    def add(design, origin, name=None, role='design'):
        key = design_id(design)
        if key in designs:
            if name and not designs[key]['name']:
                designs[key].update(name=name, role=role)
            return False
        designs[key] = {'design': design, 'name': name, 'origin': origin, 'role': role}
        return True

    add({}, 'default', 'today', 'today')
    parents = []
    for name, entry in named.items():
        try:
            design = space.clean(entry['design'])
        except BadDesign as error:
            notes.append(f'design "{name}" was not run: {error}')
            continue
        if not design:
            notes.append(f'design "{name}" is today\'s app in this lab: none of its fields changes anything')
            continue
        add(design, 'written down', name, entry['role'])
        if entry['role'] != 'control':
            parents.append(design)
    best = []
    for entry in previous:
        try:
            design = space.clean(entry)
        except BadDesign as error:
            notes.append(f'a design of the last night was dropped: {error}')
            continue
        if design:
            best.append(design)
            add(design, 'best of the last night')
    parents = best + parents
    left = count - len(designs)
    bred = {'mutation': left * 40 // 100, 'mixture': left * 15 // 100} if parents else {}
    for kind, wanted in bred.items():
        tries = 0
        while wanted > 0 and tries < count * 20:
            tries += 1
            if kind == 'mixture':
                one = rng.choice(parents)
                # Now and then with a stranger, so that few parents do not breed only themselves.
                other = rng.choice(parents) if len(parents) > 2 and rng.random() < 0.7 else space.random(rng)
                made = add(space.cross(rng, one, other), f'mixture of {design_id(one)} and {design_id(other)}')
            else:
                one = rng.choice(parents)
                made = add(space.mutate(rng, one), f'mutation of {design_id(one)}')
            wanted -= made
    tries = 0
    while len(designs) < count and tries < count * 50:
        tries += 1
        add(space.random(rng), 'random')
    if len(designs) < count:
        notes.append(f'the space holds too few different designs: {len(designs)} of the {count} asked for')
    return designs
