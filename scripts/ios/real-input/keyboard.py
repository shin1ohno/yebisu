"""The hardware keyboard: a scenario's key names as lines for simkeys, with the timing of a person or none."""
from bench import BenchError, MODIFIERS, ProbeError, usage
import layouts
from suite import ALIASES, split_chord

SHORTCUT_KEYS = {"find": "command-f", "palette": "command-shift-p", "settings": "command-,"}
# The keys beside the space bar of a Japanese keyboard, as HID usages: 英数 and かな.
JAPANESE = {"eisu": 145, "kana": 144}
# Milliseconds. A practised typist: seven keys a second, each down for a third of the time or more.
PERSON = {"held": 60, "between": 80}
FAST = {"held": 0, "between": 0}


class Keyboard:
    """Which keys are down, and what the keys mean in the input source that is in use."""

    def __init__(self, typer, language, pace):
        self.typer, self.language = typer, language
        self.pace = PERSON if pace == "person" else FAST
        self.down = []
        self.sent = 0
        # Steps that belong together, as one block for simkeys; None when every step is sent at once.
        self.block = None

    def resolve(self, name):
        """The HID usages to hold for `name`, the key itself last."""
        name = ALIASES.get(name, name)
        if name.startswith("open:"):
            name = SHORTCUT_KEYS[name[5:]]
        held, key = split_chord(name)
        if key in MODIFIERS:
            return [MODIFIERS[key]]
        shift = False
        if len(key) == 1:
            # A shortcut is the same key in every source, so its letter is the US key cap.
            table = "en" if {"control", "command"} & set(held) else self.language
            key, shift = layouts.key_for(key, table) or layouts.key_for(key, "en")
        if shift and "shift" not in held:
            held = [*held, "shift"]
        return [*(MODIFIERS[modifier] for modifier in held), JAPANESE.get(key) or usage(key)]

    def collect(self):
        """What comes next is sent by `flush`, so that nothing of the runner comes between two steps."""
        if self.block is None:
            self.block = []

    def flush(self):
        lines, self.block = self.block, None
        self._send(lines)

    def wait(self, milliseconds):
        self._send([f"sleep {milliseconds}"])

    def _send(self, lines):
        if self.block is not None:
            self.block += lines
        elif lines:
            try:
                self.typer._send(*lines)
            except ProbeError as error:
                raise BenchError(str(error)) from error

    def _pause(self, name):
        return [f"sleep {self.pace[name]}"] if self.pace[name] else []

    def press(self, name):
        codes = self.resolve(name)
        self.down.append((name, codes))
        self.sent += 1
        self._send([f"down {code}" for code in codes] + self._pause("held"))

    def lift(self, name):
        for index, (known, codes) in enumerate(self.down):
            if known == name:
                del self.down[index]
                self._send([f"up {code}" for code in reversed(codes)] + self._pause("between"))
                return True
        return False

    def lift_all(self):
        """What a failed scenario left down must not reach the next one."""
        self.block = None
        for name, _ in list(self.down):
            self.lift(name)

    def stroke(self, name):
        codes = self.resolve(name)
        self.sent += 1
        return ([f"down {code}" for code in codes] + self._pause("held")
                + [f"up {code}" for code in reversed(codes)] + self._pause("between"))

    def key(self, name):
        self._send(self.stroke(name))

    def type(self, text):
        """Every letter of `text`, sent as one block so that nothing of the runner comes between two keys."""
        lines = []
        for letter in text:
            lines += self.stroke("space" if letter == " " else letter)
        self._send(lines)
