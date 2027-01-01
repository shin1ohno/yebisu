"""How a person's touches are carried out in the app: which control opens, closes and switches what.

This is the only file that knows a build's controls. Controls are found by QA identifier in `qa.state` and touched at
their frame; UIKit's own fields and menus are found in the accessibility tree.
"""
import re
import time

from bench import BenchError  # First: it puts the probe's folder on the path.
from client import ProbeError, SoftTyper
import layouts

# The first keys of the band, from the left.
BAND = ("ctrl", "alt", "esc", "tab")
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
    "search": "qa.search.cancel",
}
FIELDS = {
    "find": ("qa.input.find.field",), "palette": ("qa.palette.field",),
    "hosts": ("qa.hosts.host-field", "qa.hosts.name-field"), "forward": ("qa.forward.field",),
    "settings": ("qa.settings.host-file.path",), "search": ("qa.search.field",), "rename": ("qa.rename.field",),
}
# The name of a surface in `qa.state`'s `texts`.
TEXTS = {"hosts": "add-host"}
# Surfaces whose field was UIKit's own in 2c5fd08: without `texts` of it, its text is in the accessibility tree.
NATIVE = ("search", "rename")
TERMINAL = "qa.terminal.input"
RETURN_LABELS = ("確定", "Return", "return", "改行")
TEXT_FIELDS = (45, 49)  # XCUIElement.ElementType: searchField, textField.
FINGER = 1.0  # Seconds until a menu opens under a finger.


def presses(state, control):
    return (state.get("presses") or {}).get(control, 0)


class Screen:
    def __init__(self, bench):
        self.bench = bench
        self.soft = None
        self.touched = {}

    # Finding and touching

    def touch(self, control, hold=None, sure=True):
        """A touch in the middle of a control. The Simulator loses one now and then: `qa.state` counts what the app
        got, so a lost touch is made once more (`sure`), or found out at the end of the scenario."""
        state = self.bench.wait(f"the control {control}", lambda state: control in state.get("frames", {}), 8.0)
        x, y, width, height = state["frames"][control]
        before = presses(state, control)
        self.touch_at(x + width / 2, y + height / 2, hold)
        if hold:
            return
        self.touched[control] = max(self.touched.get(control, 0), before) + 1
        if not sure:
            return
        for attempt in (1, 2):
            try:
                self.bench.wait(f"the touch on {control} arrives",
                                lambda state: presses(state, control) >= self.touched[control], 3.0)
                return
            except BenchError:
                if attempt == 2:
                    raise
                self.touch_at(x + width / 2, y + height / 2)

    def lost_touch(self):
        """A control whose touches did not all arrive, or None."""
        if not self.touched:
            return None
        state = self.bench.state()
        return next((control for control, count in self.touched.items() if presses(state, control) < count), None)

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

    @staticmethod
    def drawn(surface, state):
        """The texts of a surface whose fields the app draws itself, or None."""
        return (state.get("texts") or {}).get(TEXTS.get(surface, surface))

    def is_open(self, surface, state):
        if self.drawn(surface, state):
            return True
        if surface in NATIVE:
            return self.native_field(surface) is not None
        if surface == "new-space":
            return CLOSE[surface] in state.get("frames", {})
        if surface == "settings":
            return state.get("sheet") == "settings"
        return False

    def wait_open(self, surface, limit=10.0):
        self.bench.wait(f"{surface} is open", lambda state: self.is_open(surface, state), limit)

    def wait_closed(self, surface, limit=10.0):
        self.bench.wait(f"{surface} is closed", lambda state: not self.is_open(surface, state), limit)

    def open(self, surface, sure=True):
        for control in OPEN[surface]:
            if control.startswith("hold:"):
                self.touch(control[5:], hold=FINGER)
            else:
                self.touch(control, sure=sure)

    def close(self, surface, sure=True):
        frames = self.bench.state().get("frames", {})
        if surface not in NATIVE or CLOSE.get(surface) in frames:
            return self.touch(CLOSE[surface], sure=sure)
        # A touch beside a panel or a name that is being edited dismisses it; the app counts it as no press.
        x, y, width, height = frames[TERMINAL]
        return self.touch_at(x + width * 0.7, y + height * 0.7)

    def native_field(self, surface):
        """UIKit's own field. The terminal's text view is one for accessibility too, but no text field."""
        fields = [item for item in self.tree() if item["type"] in TEXT_FIELDS]
        if surface == "rename":
            fields = [item for item in fields if item["id"] == "qa.rename.field"]
        return fields[-1] if fields else None

    def tap_field(self, surface, number, sure=True):
        control = FIELDS[surface][number]
        if surface in NATIVE and control not in self.bench.state().get("frames", {}):
            field = self.native_field(surface)
            if not field:
                raise BenchError(f"{surface} has no field on the screen")
            x, y, width, height = field["frame"]
            return self.touch_at(x + width / 2, y + height / 2)
        return self.touch(control, sure=sure)

    def text_of(self, surface, number):
        """What a field shows now, or None when it is not there."""
        texts = self.drawn(surface, self.bench.state())
        if texts is None and surface in NATIVE:
            field = self.native_field(surface)
            if not field:
                return None
            # UIKit reports the placeholder as the value of an empty field.
            return "" if field["value"] == field["placeholder"] else field["value"]
        return texts[number] if texts and number < len(texts) else None

    # The terminal and its menu

    def tap_terminal(self):
        self.touch(TERMINAL, sure=False)
        self.touched.pop(TERMINAL, None)

    def hold_terminal(self):
        self.touch(TERMINAL, hold=FINGER)

    def menu_item(self, label):
        x, y, width, height = self.element(label)["frame"]
        self.touch_at(x + width / 2, y + height / 2)

    def dismiss_menu(self):
        x, y, width, _ = self.bench.state()["frames"][TERMINAL]
        self.touch_at(x + width * 0.8, y + 30)

    # The software keyboard

    def band_key(self, name):
        """A touch on a key of the band above it. The app draws the band, or UIKit does as an input accessory; that one
        has no `qa` control, and its keys are as wide as `qa.state` says."""
        state = self.bench.state()
        if f"qa.keyband.{name}" in state.get("frames", {}):
            return self.touch(f"qa.keyband.{name}")
        bar = state.get("key_bar") or {}
        found = re.search(r"key_width=([\d.]+) frame=Some\(\(([-\d.]+), ([-\d.]+), ([-\d.]+), ([-\d.]+)\)\)",
                          bar.get("sample") or "")
        if not found or name not in BAND:
            raise BenchError(f"the key band has no {name} to touch")
        width, x, y, _, height = map(float, found.groups())
        self.touch_at(x + 6 + (BAND.index(name) + 0.5) * (width + 6), y + height / 2)
        return self.bench.wait(f"{name} of the key band is latched or used",
                               lambda state: (state.get("key_bar") or {}).get("presses", 0) > bar.get("presses", 0), 4.0)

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
        if not self.soft.frames:
            self.soft = None
            raise BenchError("the software keyboard is not on the screen")
        key = name
        if len(name) == 1 and name not in layouts.SOFT_ONLY.get(language, ""):
            key, _ = layouts.key_for(name, language)
        frame = next((self.soft.frames[label] for label in RETURN_LABELS if label in self.soft.frames), None) \
            if name == "return" else None
        try:
            x, y, width, height = frame or self.soft.find(key)
        except ProbeError as error:
            raise BenchError(str(error)) from error
        self.touch_at(x + width / 2, y + height / 2)

    def band_key(self, name):
        """A key of the band above the software keyboard: UIKit's own bar, so not among the app's controls."""
        x, y, width, height = self.element(name)["frame"]
        self.touch_at(x + width / 2, y + height / 2)

    def hide_keyboard(self):
        x, y, width, height = self.element("Hide keyboard", "Dismiss", "dismiss")["frame"]
        self.touch_at(x + width / 2, y + height / 2)

    def shown_terminal(self, state):
        """The host's address of the terminal that is drawn, or None."""
        if state.get("surface") is None:
            return None
        # Herdr 1 names the pane; its fixture gives pane w1:p2 the terminal t2.
        return str(state.get("pane") or "").replace("w1:p", "t") or None

    def switch_tab(self, name, sure=True):
        self.touch({"A": "qa.input.tab.1", "B": "qa.input.tab.2"}[name], sure=sure)

    def switch_host(self, name, sure=True):
        self.touch({"one": "qa.input.host.one", "two": "qa.input.host.two"}[name], sure=sure)

    def reconnect(self):
        """The button, when the app shows one; it also dials again by itself, and then the button is gone."""
        frame = self.bench.state().get("frames", {}).get("qa.status.reconnect")
        if frame:
            x, y, width, height = frame
            self.touch_at(x + width / 2, y + height / 2)
