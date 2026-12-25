"""How a person's touches are carried out in the app: which control opens, closes and switches what.

This is the only file that knows a build's controls. Controls are found by QA identifier in `qa.state` and touched at
their frame; UIKit's own fields and menus are found in the accessibility tree.
"""
import time

from bench import BenchError  # First: it puts the probe's folder on the path.
from client import ProbeError, SoftTyper
import layouts

# Surface -> the controls to touch one after the other; "hold:" keeps the finger down for a menu.
OPEN = {
    "find": ("qa.tabs.more", "qa.menu.find"),
    "palette": ("qa.tabs.more", "qa.menu.command-palette"),
    "search": ("qa.sidebar.search",),
    "hosts": ("qa.footer.hosts", "qa.hosts.add"),
    "forward": ("hold:qa.input.host.one", "qa.host-menu.forward"),
    "new-space": ("qa.input.new-space",),
    "rename": ("hold:qa.input.tab.1", "qa.tab.menu-rename"),
    "settings": ("qa.footer.settings", "qa.settings.page.theme"),
}
CLOSE = {
    "find": "qa.input.find.close", "palette": "qa.palette.close", "hosts": "qa.input.hosts.cancel",
    "forward": "qa.forward.close", "new-space": "qa.input.new-space.cancel", "settings": "qa.settings.close",
}
FIELDS = {
    "find": ("qa.input.find.field",), "palette": ("qa.palette.field",),
    "hosts": ("qa.hosts.host-field", "qa.hosts.name-field"), "forward": ("qa.forward.field",),
    "settings": ("qa.settings.host-file.path",),
}
# The name of a surface in `qa.state`'s `texts`.
TEXTS = {"hosts": "add-host"}
# Surfaces whose field is UIKit's own: their text is in the accessibility tree.
NATIVE = ("search", "rename")
TERMINAL = "qa.terminal.input"
FINGER = 1.0  # Seconds until a menu opens under a finger.


class Screen:
    def __init__(self, bench):
        self.bench = bench
        self.soft = None

    # Finding and touching

    def frame(self, control, limit=8.0):
        state = self.bench.wait(f"the control {control}", lambda state: control in state.get("frames", {}), limit)
        return state["frames"][control]

    def touch(self, control, hold=None):
        x, y, width, height = self.frame(control)
        self.touch_at(x + width / 2, y + height / 2, hold)

    def touch_at(self, x, y, hold=None):
        if hold:
            self.bench.hands.ask("press", x=x, y=y, hold=hold)
        else:
            self.bench.hands.ask("tap", x=x, y=y)

    def tree(self, **more):
        reply = self.bench.hands.ask("tree", **more)
        return reply.get("elements", [])

    def element(self, *names, limit=6.0):
        """An element of the tree by label or identifier, the last one: what lies on top comes last."""
        end = time.monotonic() + limit
        while True:
            found = [item for item in self.tree() if item["label"] in names or item["id"] in names]
            if found:
                return found[-1]
            if time.monotonic() > end:
                raise BenchError(f"no element {' or '.join(names)}")
            time.sleep(0.2)

    # Surfaces

    def is_open(self, surface, state):
        if surface in NATIVE:
            return self.native_field(surface) is not None
        if surface == "new-space":
            return CLOSE[surface] in state.get("frames", {})
        return bool((state.get("texts") or {}).get(TEXTS.get(surface, surface)))

    def wait_open(self, surface, limit=10.0):
        self.bench.wait(f"{surface} is open", lambda state: self.is_open(surface, state), limit)

    def wait_closed(self, surface, limit=10.0):
        self.bench.wait(f"{surface} is closed", lambda state: not self.is_open(surface, state), limit)

    def open(self, surface):
        for control in OPEN[surface]:
            if control.startswith("hold:"):
                self.touch(control[5:], hold=FINGER)
            else:
                self.touch(control)

    def close(self, surface):
        if surface in CLOSE:
            return self.touch(CLOSE[surface])
        if surface == "search":
            # A touch beside the panel dismisses it, as with every popover.
            return self.touch(TERMINAL)
        return self.touch(TERMINAL)

    def native_field(self, surface):
        fields = [item for item in self.tree() if item["field"]]
        if surface == "rename":
            fields = [item for item in fields if item["id"] == "qa.rename.field"]
        return fields[-1] if fields else None

    def tap_field(self, surface, number):
        if surface in NATIVE:
            field = self.native_field(surface)
            if not field:
                raise BenchError(f"{surface} has no field on the screen")
            x, y, width, height = field["frame"]
            return self.touch_at(x + width / 2, y + height / 2)
        return self.touch(FIELDS[surface][number])

    def text_of(self, surface, number):
        """What a field shows now, or None when it is not there."""
        if surface in NATIVE:
            field = self.native_field(surface)
            if not field:
                return None
            # UIKit reports the placeholder as the value of an empty field.
            return "" if field["value"] == field["placeholder"] else field["value"]
        texts = (self.bench.state().get("texts") or {}).get(TEXTS.get(surface, surface)) or []
        return texts[number] if number < len(texts) else None

    # The terminal and its menu

    def tap_terminal(self):
        self.touch(TERMINAL)

    def hold_terminal(self):
        self.touch(TERMINAL, hold=FINGER)

    def menu_item(self, label):
        x, y, width, height = self.element(label)["frame"]
        self.touch_at(x + width / 2, y + height / 2)

    def allow_paste(self):
        """The first time iPadOS asks whether the app may read what another app copied; a person allows it."""
        answer = self.bench.hands.ask("allow", labels=["Allow Paste", "Allow"], limit=1.5)
        if answer.get("alert"):
            raise BenchError(f"an alert nobody expected: {answer['alert']}")
        return bool(answer.get("answered"))

    def dismiss_menu(self):
        x, y, width, _ = self.frame(TERMINAL)
        self.touch_at(x + width * 0.8, y + 30)

    # The software keyboard

    def soft_key(self, name, language):
        """A touch on a key of the software keyboard; its keys are read again whenever the source changed."""
        if self.soft is None or self.soft.language != language:
            self.soft = SoftTyper(None)
            self.soft.language = language
            self.soft.mode = layouts.SOURCES[language][0]
            for item in self.tree(keyboard=True):
                for text in (item["label"], item["id"]):
                    if text and item["frame"][2] < 700:
                        self.soft.frames.setdefault(text, item["frame"])
        key, _ = layouts.key_for(name, language) or (name, False)
        try:
            x, y, width, height = self.soft.find(key if key in self.soft.names(key) or len(name) > 1 else name)
        except ProbeError as error:
            raise BenchError(str(error)) from error
        self.touch_at(x + width / 2, y + height / 2)

    def hide_keyboard(self):
        x, y, width, height = self.element("Hide keyboard", "Dismiss", "dismiss")["frame"]
        self.touch_at(x + width / 2, y + height / 2)

    def shown_terminal(self, state):
        """The host's address of the terminal that is drawn, or None."""
        if state.get("surface") is None:
            return None
        core = state.get("core") or {}
        terminals = core.get("terminals") or []
        active = core.get("active") or 0
        if active < len(terminals):
            return terminals[active]
        # Herdr 1 names the pane; its fixture gives pane w1:p2 the terminal t2.
        return str(state.get("pane") or "").replace("w1:p", "t") or None

    def switch_tab(self, name):
        self.touch({"A": "qa.input.tab.1", "B": "qa.input.tab.2"}[name])

    def switch_host(self, name):
        self.touch({"one": "qa.input.host.one", "two": "qa.input.host.two"}[name])

    def reconnect(self):
        """The button, when the app shows one; it also dials again by itself."""
        frames = self.bench.state().get("frames", {})
        if "qa.status.reconnect" in frames:
            self.touch("qa.status.reconnect")
