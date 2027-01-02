"""Plays one scenario on a running bench and says what arrived where."""
import time

import layouts
import received
from bench import BenchError, say
from herdr1_host import POPUP
from keyboard import Keyboard
from screen import Screen
from suite import by_touch, languages_of

SPACES = {"one": [("work", ["alpha", "beta"])], "two": [("home", ["gamma"])]}
# After a touch a person looks before typing on.
LOOK = 0.25
QUIET = 0.8     # Seconds without a new byte at the host: nothing more is on its way.
REPORT_ALL = "\x1b[>11u"
PATIENCE = 6.0  # The longest wait for that, and for a field to show what it should.


def is_typing(step):
    """Whether the step is only keys or time. The key sender carries out a row of those by itself: its pauses are exact,
    the runner's are not. A shortcut that opens something ends the row, because the runner looks what it did."""
    if isinstance(step, dict):
        return False
    verb, _, rest = step.partition(":")
    return verb in ("type", "key", "press", "lift") and not rest.startswith("open:") \
        or verb == "wait" and int(rest) <= 10_000


class Player:
    def __init__(self, bench, machines, log, scenario):
        self.bench, self.log, self.scenario = bench, log, scenario
        self.one, self.two = machines
        self.screen = Screen(bench)
        self.languages = languages_of(scenario)
        self.pace = scenario.get("pace", "person")
        self.keyboard = Keyboard(bench.keys, self.languages[0], self.pace)
        self.open = []
        self.fields = []
        self.faults = []
        self.step = "launch"

    # Before and after

    def terminal(self, name):
        """(machine, address) of a terminal as scenarios name it."""
        return {"A": (self.one, "t1"), "B": (self.one, "t2"), "other": (self.two, "t1"),
                "popup": (self.one, POPUP)}[name]

    def name_of(self, machine, address):
        for name in ("A", "B", "other", "popup"):
            known, wanted = self.terminal(name)
            if (known.name, wanted) == (machine, address):
                return name
        return f"{machine}/{address}"

    def prepare(self):
        """The app as a person left it: connected, terminal A or B on the screen, the first language in use."""
        self.bench.terminate()
        for machine in (self.one, self.two):
            machine.gate.join()
            machine.reset(SPACES[machine.name.removeprefix("qa-")])
        self.bench.write_state([self.one, self.two])
        self.bench.set_sources([layouts.SOURCES[language][0] for language in self.languages])
        self.bench.launch(self.environment())
        start = self.scenario.get("start", "A")
        self.bench.wait("terminal A is on the screen", lambda state: self.shows("A", state), limit=45)
        if start != "A":
            self.screen.switch_tab(start)
            self.bench.wait(f"terminal {start} is on the screen", lambda state: self.shows(start, state))
        time.sleep(1.0)
        self.use_first_language()
        self.log.clear()

    def use_first_language(self):
        """iPadOS goes on in the source that was used last, and that can be what the scenario before switched to."""
        wanted = layouts.SOURCES[self.languages[0]][1]
        for _ in range(len(self.languages) + 1):
            used = (self.bench.state().get("key_bar") or {}).get("language")
            if len(self.languages) == 1 or not used or used == wanted:
                return
            self.keyboard.key("control-space")
            time.sleep(0.8)
        raise BenchError(f"the input source in use is {used}, not {wanted}")

    def environment(self):
        """What the app is told beyond the usual. iPadOS asks before it hands over what another app copied, and the
        Simulator never shows the question; what the app itself copied needs none (test_build.py)."""
        more = {step.partition(":")[2] for step in self.scenario["steps"]
                if isinstance(step, str) and step.startswith("clipboard:")}
        found = {"YEBISU_REAL_INPUT_COPY": text for text in more}
        if by_touch(self.scenario):
            # The Simulator counts the Mac's keyboard as attached, and the key band then stays away.
            found["YEBISU_QA_KEY_BAND_SOFTWARE_ONLY"] = "1"
        return found

    def shows(self, name, state):
        machine, address = self.terminal(name)
        return bool(state.get("connected")) and state.get("host") == machine.target \
            and self.screen.shown_terminal(state) == address

    def play(self):
        steps = self.scenario["steps"]
        for number, step in enumerate(steps, 1):
            self.step = f"step {number}, {step}"
            if is_typing(step):
                self.keyboard.collect()
                self.carry_out(step)
                if number == len(steps) or not is_typing(steps[number]):
                    self.keyboard.flush()
                continue
            if isinstance(step, dict):
                self.look_at_field(step["field"], step["shows"])
                continue
            self.carry_out(step)
        self.step = "the end"
        self.settle()
        if lost := self.screen.lost_touch():
            raise BenchError(f"the Simulator lost the touch on {lost}")
        for name, text in self.scenario["expect"].get("fields", {}).items():
            self.look_at_field(name, text)

    def carry_out(self, step):
        verb, _, rest = step.partition(":")
        getattr(self, "do_" + verb.replace("-", "_"))(*([rest] if rest else []))

    def look_at_field(self, name, wanted):
        """What the field shows, given time to get there."""
        surface, number = name.split(":")
        right = wanted if isinstance(wanted, list) else [wanted]
        end = time.monotonic() + PATIENCE
        while True:
            text = self.screen.text_of(surface, int(number))
            if text in right or time.monotonic() > end:
                break
            time.sleep(0.2)
        self.fields.append({"field": name, "expected": wanted, "shows": text, "right": text in right,
                            "at": self.step})

    def settle(self):
        """Until nothing has arrived for a while."""
        start = time.monotonic()
        while time.monotonic() - max(start, self.log.last) < QUIET and time.monotonic() - start < PATIENCE:
            time.sleep(0.05)

    def finish(self):
        self.keyboard.lift_all()
        for machine in (self.one, self.two):
            machine.release_frames()

    def arrived(self):
        """{terminal: items} for every terminal that received something."""
        pieces = {}
        for entry in self.log.entries:
            pieces.setdefault(self.name_of(entry["machine"], entry["terminal"]), []).append(
                bytes.fromhex(entry["bytes"]))
        return {name: received.items_of(parts) for name, parts in sorted(pieces.items())}

    def verdict(self):
        """What is wrong, in words; empty when the scenario passed."""
        problems = list(self.faults)
        arrived = self.arrived()
        expected = self.scenario["expect"].get("terminals", {})
        for name in sorted(set(arrived) | set(expected)):
            wanted, got = received.joined(expected.get(name, [])), arrived.get(name, [])
            if not received.allows(wanted, got):
                settled = received.settled(got)
                right = got and any(settled == received.settled(one) for one in received.choices(wanted))
                problems.append(f"{name} received {received.shown(got)}, expected {received.shown(wanted)}"
                                + ("; a line editor would show it right" if right else ""))
        for look in self.fields:
            if not look["right"]:
                shown = "is not there" if look["shows"] is None else f"shows {look['shows']!r}"
                problems.append(f"{look['field']} {shown}, expected {look['expected']!r} ({look['at']})")
        return problems

    # The hardware keyboard

    def do_press(self, name):
        self.keyboard.press(name)
        self.acted_by_key(name)

    def do_lift(self, name):
        if not self.keyboard.lift(name):
            raise BenchError(f"{name} is not down")

    def do_key(self, name):
        self.keyboard.key(name)
        self.acted_by_key(name)

    def do_type(self, text):
        self.keyboard.type(text)

    def acted_by_key(self, name):
        if name.startswith("open:"):
            self.opened_by_shortcut(name[5:])

    def opened(self, surface):
        self.open.append(surface)
        if self.pace == "person":
            self.screen.wait_open(surface)
            self.look()

    def opened_by_shortcut(self, surface):
        """A shortcut that opens nothing is a fault of the app: the scenario goes on, as the person's fingers do."""
        try:
            self.opened(surface)
        except BenchError:
            self.open.remove(surface)
            self.faults.append(f"the shortcut opened no {surface} ({self.step})")

    def top(self):
        """The surface on top: the one opened last that a key has not closed since."""
        state = self.bench.state()
        while self.open and not self.screen.is_open(self.open[-1], state):
            self.open.pop()
        if not self.open:
            raise BenchError("nothing is open")
        return self.open[-1]

    def do_switch_source(self, language=None):
        """Control-Space, as a person does it, until the wanted source is in use."""
        order = self.languages
        wanted = language or order[(order.index(self.keyboard.language) + 1) % len(order)]
        turns = (order.index(wanted) - order.index(self.keyboard.language)) % len(order)
        for _ in range(turns):
            self.keyboard.key("control-space")
            time.sleep(0.5)
        self.keyboard.language = wanted

    # Touches

    def look(self):
        if self.pace == "person":
            time.sleep(LOOK)

    def do_open(self, surface):
        self.screen.open(surface, self.pace == "person")
        self.opened(surface)

    def do_close(self):
        surface = self.top()
        self.open.pop()
        self.screen.close(surface, self.pace == "person")
        if self.pace == "person":
            self.screen.wait_closed(surface)
            self.look()

    def do_tap_field(self, number):
        self.screen.tap_field(self.top(), int(number), self.pace == "person")
        self.look()

    def do_tap_terminal(self):
        self.screen.tap_terminal()
        self.look()

    def do_switch_tab(self, name):
        self.screen.switch_tab(name, self.pace == "person")
        if self.pace == "person" and not self.one.holding:
            self.bench.wait(f"terminal {name} is on the screen", lambda state: self.shows(name, state))
            self.look()

    def do_switch_host(self):
        state = self.bench.state()
        name = "one" if state.get("host") == self.two.target else "two"
        self.screen.switch_host(name, self.pace == "person")
        if self.pace == "person":
            shown = "other" if name == "two" else "A"
            self.bench.wait(f"host {name} is on the screen", lambda state: self.shows(shown, state))
            self.look()

    def do_clipboard(self, _):
        """The app put the text there when it started (`prepare`)."""

    def do_menu(self):
        """The menu of the terminal, by a finger that stays."""
        self.screen.hold_terminal()
        self.look()

    def do_menu_gone(self):
        self.screen.dismiss_menu()
        self.look()

    def do_menu_paste(self):
        self.screen.menu_item("Paste")
        self.look()

    # The software keyboard

    def do_soft(self, text):
        for letter in text:
            self.screen.soft_key(letter, self.keyboard.language)

    def do_soft_return(self):
        self.screen.soft_key("return", self.keyboard.language)

    def do_soft_delete(self):
        self.screen.soft_key("delete", self.keyboard.language)

    def do_soft_space(self):
        self.screen.soft_key("space", self.keyboard.language)

    def do_band_control(self):
        self.screen.band_key("ctrl")
        self.look()

    def do_hide_keyboard(self):
        self.screen.hide_keyboard()

    # The host

    def do_drop(self):
        self.one.gate.cut()
        self.bench.wait("the app knows that the connection is gone", lambda state: not state.get("connected"))

    def do_redial(self):
        self.one.gate.join()
        self.screen.reconnect()
        self.bench.wait("the app is connected again", lambda state: bool(state.get("connected")), limit=45)

    def do_hold_frames(self):
        self.one.hold_frames()

    def do_frame(self):
        self.one.release_frames()

    def do_output(self, text):
        self.one.print("t1", text)

    def do_report_all(self):
        """The program asks to be told of every key and its release (the kitty keyboard protocol)."""
        self.one.print("t1", REPORT_ALL)

    def do_remote_focus(self, name):
        self.one.focus(self.terminal(name)[1])
        if self.pace == "person" and not self.one.holding:
            self.bench.wait(f"terminal {name} is on the screen", lambda state: self.shows(name, state))
            self.look()

    def do_popup(self):
        self.one.set_popup(True)
        self.look()

    def do_popup_gone(self):
        self.one.set_popup(False)
        self.look()

    # The app as a whole

    def do_background(self):
        self.bench.hands.ask("home")
        time.sleep(1.0)

    def do_foreground(self):
        self.bench.hands.ask("activate")
        self.bench.wait("the app is in front again", lambda state: bool(state.get("active")))

    def do_resize(self):
        """The iPad is turned; the host hears of the new size and draws again."""
        self.bench.hands.ask("turn")
        if self.pace == "person":
            time.sleep(1.5)

    # Time

    def do_wait(self, milliseconds):
        if self.keyboard.block is None:
            time.sleep(int(milliseconds) / 1000)
        else:
            self.keyboard.wait(int(milliseconds))

    def do_settle(self):
        self.settle()


def pair_for(scenario, machines):
    """The two hosts of a scenario: the first has the Herdr it asks for, the second is the other host."""
    return machines[scenario.get("host", "herdr2")], machines["other"]


def play(bench, machines, log, scenario):
    """One result: `pass`, `fail` with what went wrong, or `blocked` when the bench could not carry it out."""
    started = time.monotonic()
    player = Player(bench, pair_for(scenario, machines), log, scenario)
    result = {"id": scenario["id"], "language": languages_of(scenario)[0], "surface": scenario["surface"],
              "pace": player.pace, "host": player.one.kind}
    try:
        player.prepare()
        player.play()
        problems = player.verdict()
        result["verdict"] = "fail" if problems else "pass"
        result["problems"] = problems
    except BenchError as error:
        result["verdict"] = "blocked"
        result["problems"] = [f"{player.step}: {error}"]
    finally:
        try:
            player.finish()
        except BenchError as error:
            say("after", scenario["id"], error)
    result.update({"at": player.step, "arrived": player.arrived(), "fields": player.fields,
                   "seconds": round(time.monotonic() - started, 1)})
    return result
