"""Plays one scenario on a running bench and says what arrived where."""
import time

import layouts
import received
from bench import BenchError, say
from keyboard import Keyboard
from screen import Screen
from suite import languages_of

SPACES = {"one": [("work", ["alpha", "beta"])], "two": [("home", ["gamma"])]}
# After a touch a person looks before typing on.
LOOK = 0.25
QUIET = 0.8     # Seconds without a new byte at the host: nothing more is on its way.
PATIENCE = 6.0  # The longest wait for that, and for a field to show what it should.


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
        self.notes = []
        self.step = "launch"

    # Before and after

    def terminal(self, name):
        """(machine, address) of a terminal as scenarios name it."""
        return {"A": (self.one, "t1"), "B": (self.one, "t2"), "other": (self.two, "t1"),
                "popup": (self.one, "popup")}[name]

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
        self.bench.launch()
        start = self.scenario.get("start", "A")
        self.bench.wait("terminal A is on the screen", lambda state: self.shows("A", state), limit=45)
        if start != "A":
            self.screen.switch_tab(start)
            self.bench.wait(f"terminal {start} is on the screen", lambda state: self.shows(start, state))
        time.sleep(1.0)
        self.log.clear()

    def shows(self, name, state):
        machine, address = self.terminal(name)
        return bool(state.get("connected")) and state.get("host") == machine.target \
            and self.screen.shown_terminal(state) == address

    def play(self):
        for number, step in enumerate(self.scenario["steps"], 1):
            self.step = f"step {number}, {step}"
            if isinstance(step, dict):
                self.look_at_field(step["field"], step["shows"])
                continue
            verb, _, rest = step.partition(":")
            getattr(self, "do_" + verb.replace("-", "_"))(*([rest] if rest else []))
        self.step = "the end"
        self.settle()
        for name, text in self.scenario["expect"].get("fields", {}).items():
            self.look_at_field(name, text)

    def look_at_field(self, name, wanted):
        """What the field shows, given time to get there."""
        surface, number = name.split(":")
        end = time.monotonic() + PATIENCE
        while True:
            text = self.screen.text_of(surface, int(number))
            if text == wanted or time.monotonic() > end:
                break
            time.sleep(0.2)
        self.fields.append({"field": name, "expected": wanted, "shows": text, "at": self.step})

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
        problems = []
        arrived = self.arrived()
        expected = {name: received.joined(items) for name, items
                    in self.scenario["expect"].get("terminals", {}).items()}
        for name in sorted(set(arrived) | set(expected)):
            wanted, got = expected.get(name, []), arrived.get(name, [])
            if wanted != got:
                problems.append(f"{name} received {received.shown(got)}, expected {received.shown(wanted)}")
        for look in self.fields:
            if look["shows"] != look["expected"]:
                shown = "is not there" if look["shows"] is None else f"shows {look['shows']!r}"
                problems.append(f"{look['field']} {shown}, expected {look['expected']!r} ({look['at']})")
        return problems

    # The hardware keyboard

    def do_press(self, name):
        self.keyboard.press(name)
        self.opened_by_key(name)

    def do_lift(self, name):
        if not self.keyboard.lift(name):
            raise BenchError(f"{name} is not down")

    def do_key(self, name):
        self.keyboard.key(name)
        self.opened_by_key(name)

    def do_type(self, text):
        self.keyboard.type(text)

    def opened_by_key(self, name):
        if name.startswith("open:"):
            self.open.append(name[5:])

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
        self.screen.open(surface)
        self.open.append(surface)
        if self.pace == "person":
            self.screen.wait_open(surface)
            self.look()

    def do_close(self):
        if not self.open:
            raise BenchError("nothing is open")
        surface = self.open.pop()
        self.screen.close(surface)
        if self.pace == "person":
            self.screen.wait_closed(surface)
            self.look()

    def do_tap_field(self, number):
        if not self.open:
            raise BenchError("nothing is open")
        self.screen.tap_field(self.open[-1], int(number))
        self.look()

    def do_tap_terminal(self):
        self.screen.tap_terminal()
        self.look()

    def do_switch_tab(self, name):
        self.screen.switch_tab(name)
        if self.pace == "person" and not self.one.holding:
            self.bench.wait(f"terminal {name} is on the screen", lambda state: self.shows(name, state))
            self.look()

    def do_switch_host(self):
        state = self.bench.state()
        name = "one" if state.get("host") == self.two.target else "two"
        self.screen.switch_host(name)
        if self.pace == "person":
            shown = "other" if name == "two" else "A"
            self.bench.wait(f"host {name} is on the screen", lambda state: self.shows(shown, state))
            self.look()

    def do_clipboard(self, text):
        self.bench.hands.ask("pasteboard", text=text)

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

    # The app as a whole

    def do_background(self):
        self.bench.hands.ask("home")
        time.sleep(1.0)

    def do_foreground(self):
        self.bench.hands.ask("activate")
        self.bench.wait("the app is in front again", lambda state: bool(state.get("active")))

    # Time

    def do_wait(self, milliseconds):
        time.sleep(int(milliseconds) / 1000)

    def do_settle(self):
        self.settle()


def play(bench, machines, log, scenario):
    """One result: `pass`, `fail` with what went wrong, or `blocked` when the bench could not carry it out."""
    started = time.monotonic()
    player = Player(bench, machines, log, scenario)
    result = {"id": scenario["id"], "language": languages_of(scenario)[0], "surface": scenario["surface"],
              "pace": player.pace}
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
    result.update({"arrived": player.arrived(), "fields": player.fields,
                   "seconds": round(time.monotonic() - started, 1)})
    return result
