"""A machine with Herdr 1: the same fixture host behind the same sshd, speaking Herdr 1's remote bridge.

Herdr 1 sends whole pictures and takes keys and texts by name; the bytes in the log are what Herdr would have written to
the PTY of the pane's program (herdr1_wire.key_bytes).
"""
import json
import struct
import threading

from fixture_host import Machine
import herdr1_wire as wire

BOOT = "boot-one"
METHODS = ["client_shell.surface.set", "pane.close", "pane.copy_search", "pane.focus", "pane.focus_direction",
           "pane.rename", "pane.split", "pane.zoom", "tab.close", "tab.create", "tab.focus", "tab.rename",
           "workspace.focus", "workspace.rename"]
CAPABILITIES = ["surface_interest", "presentation_effects_fence", "health_check"]
STATUS = {"version": "0.9.5", "endpoint_protocol_generation": 1, "endpoint_capabilities": CAPABILITIES}
WELCOME = {"generation": 1, "server_version": "0.9.5", "snapshot_codec": "shell.snapshot.v1",
           "surface_codec": "shell.surface.v1", "input_codec": "shell.input.semantic.v1",
           "blob_codec": "shell.blob.v1", "methods": METHODS, "capabilities": CAPABILITIES}
READY = b"\nherdr-remote-output-ready:1\n"
POPUP = "t9"


class Viewer:
    """One connection of the app."""

    def __init__(self, line, number):
        self.line, self.number = line, number
        self.lock = threading.Lock()
        self.size = (80, 24)
        self.held = False

    def send(self, data):
        with self.lock:
            self.line.sendall(data)


class Herdr1Machine(Machine):
    kind = "herdr1"

    def reset(self, spaces):
        super().reset(spaces)
        with self.lock:
            self.revision, self.serial, self.popup = 7, 0, False
            self.tabs = [tab for _, tabs in spaces for tab in tabs]
            self.space = spaces[0][0]
            self.focused = "t1"

    def run(self, kind):
        if kind == "herdr1-probe":
            server = {**STATUS, "running": True}
            lines = ["herdr-probe:candidate", json.dumps(STATUS), json.dumps(server), "herdr-probe:done"]
            return 0, ("\n".join(lines) + "\n").encode()
        if kind == "discover":
            return 0, b""
        return {"core-probe": (1, b""), "installed": (0, b"")}.get(kind, (1, b""))

    def streams(self):
        return ("herdr1-bridge",)

    # The bridge

    def _connect(self, line, rest):
        with self.lock:
            self.link_count += 1
            viewer = Viewer(line, self.link_count)
        viewer.send(json.dumps(STATUS).encode() + READY)
        while b"\n" not in rest:
            data = line.recv(65536)
            if not data:
                return
            rest += data
        choice, _, rest = rest.partition(b"\n")
        if not choice.startswith(b"accept"):
            return
        with self.lock:
            self.links.add(viewer)
        try:
            for body in self._messages(line, rest):
                self.take(viewer, *wire.client_message(body))
        except wire.WireError as error:
            self.log.note(self.name, f"the bridge ended: {error}")
        finally:
            with self.lock:
                self.links.discard(viewer)

    @staticmethod
    def _messages(line, pending):
        while True:
            while len(pending) >= 4:
                size = struct.unpack_from("<I", pending)[0]
                if size == 0 or size > wire.MAX_MESSAGE:
                    raise wire.WireError(f"a message of {size} bytes")
                if len(pending) < 4 + size:
                    break
                body, pending = pending[4:4 + size], pending[4 + size:]
                yield body
            data = line.recv(65536)
            if not data:
                return
            pending += data

    def take(self, viewer, name, content):
        if name == "Control":
            kind, data = content
            if kind == "endpoint.hello.v1":
                size = json.loads(data)["surface_size"]
                viewer.size = (size["cols"], size["rows"])
                viewer.send(wire.control("endpoint.welcome.v1", WELCOME))
                self.show([viewer])
            elif kind == "endpoint.health.ping.v1":
                viewer.send(wire.control("endpoint.health.pong.v1", {}))
        elif name == "ClientShellResize":
            viewer.size = content
            self.picture([viewer])
        elif name in ("PaneInput", "PopupInput"):
            target, pieces = content
            address = target if name == "PopupInput" else self.address_of(target)
            for piece in filter(None, pieces):
                self.log.add(self.name, address, viewer.number, piece)
                if terminal := self.terminals.get(address):
                    terminal.echo(piece)
            self.picture()
        elif name == "Request":
            self.request(viewer, *content)

    @staticmethod
    def address_of(pane):
        """`w1:p2` is the pane of terminal t2."""
        return pane.replace("w1:p", "t")

    def request(self, viewer, boot, request):
        method, params = request.get("method"), request.get("params") or {}
        result = {}
        if method == "pane.copy_search":
            result = {"type": "pane_copy_search", "pane_id": params["pane_id"],
                      "content_revision": params["content_revision"], "matches": [], "total": 0}
        focused = {"tab.focus": str(params.get("tab_id")).replace("w1:t", "t"),
                   "pane.focus": self.address_of(str(params.get("pane_id")))}.get(method)
        viewer.send(wire.response(boot, request.get("id") or "", result))
        with self.lock:
            changed = focused in self.terminals and focused != self.focused
            if changed:
                self.focused = focused
            if method == "tab.rename":
                self.tabs[int(params["tab_id"].replace("w1:t", "")) - 1] = params["label"]
                changed = True
            elif method == "workspace.rename":
                self.space, changed = params["label"], True
        if changed or method in ("tab.focus", "pane.focus", "workspace.focus"):
            self.show()

    # What the app sees

    def snapshot(self):
        panes = [{"pane_id": f"w1:p{index}", "workspace_id": "w1", "tab_id": f"w1:t{index}", "label": None,
                  "cwd": "/tmp", "foreground_cwd": "/tmp", "focused": self.focused == f"t{index}",
                  "right_click_passthrough": False} for index in range(1, len(self.tabs) + 1)]
        tabs = [{"tab_id": f"w1:t{index}", "workspace_id": "w1", "number": index, "label": label,
                 "custom_label": True, "zoomed": False, "focused": self.focused == f"t{index}",
                 "agent_status": "unknown"} for index, label in enumerate(self.tabs, 1)]
        number = self.focused[1:]
        space = {"workspace_id": "w1", "active_tab_id": f"w1:t{number}", "new_workspace_cwd": "/tmp", "number": 1,
                 "label": self.space, "custom_label": True, "branch": None, "git_ahead_behind": None, "tokens": [],
                 "worktree": None, "focused": True, "agent_status": "unknown"}
        return {"boot_id": BOOT, "revision": self.revision, "config_diagnostic": None, "product_announcement": None,
                "update_available": None, "update_install_command": "", "server_keybindings_toml": None,
                "latest_release_notes_available": False, "integration_updates_available": False,
                "worktree_directory": "", "release_notes": None, "focused_workspace_id": "w1",
                "focused_tab_id": f"w1:t{number}", "focused_pane_id": f"w1:p{number}", "tab_bar_right": [],
                "tab_bar_right_separator": "", "agent_view_label": None, "agent_order": [], "workspaces": [space],
                "tabs": tabs, "panes": panes, "agents": [], "commands": []}

    def show(self, viewers=None):
        """The new state of the host, then a picture of it. While frames are held only the state goes out."""
        with self.lock:
            self.revision += 1
            data = wire.control("shell.snapshot.v1", self.snapshot())
            viewers = viewers or list(self.links)
        self._to(viewers, data)
        self.picture(viewers)

    def picture(self, viewers=None):
        with self.lock:
            viewers = viewers or list(self.links)
            if self.holding:
                for viewer in viewers:
                    viewer.held = True
                return
            pictures = [(viewer, self._surface(viewer.size)) for viewer in viewers]
        for viewer, data in pictures:
            self._to([viewer], data)

    def _surface(self, size):
        self.serial += 1
        popup = (POPUP, "popup", self.lines(POPUP)) if self.popup else None
        return wire.pane_surface(BOOT, self.revision, self.serial, "w1:p" + self.focused[1:],
                                 self.lines(self.focused), size, popup)

    def lines(self, address):
        terminal = self.terminals[address]
        return terminal.text_lines()

    def _to(self, viewers, data):
        for viewer in viewers:
            try:
                viewer.send(data)
            except OSError as error:
                self.log.note(self.name, f"not sent: {error}")

    # What a scenario makes happen

    def release_frames(self):
        with self.lock:
            self.holding = False
            late = [viewer for viewer in self.links if viewer.held]
            for viewer in late:
                viewer.held = False
        if late:
            self.picture(late)

    def focus(self, address):
        """Another client, or a program, moves the focus."""
        with self.lock:
            self.focused = address
        self.show()

    def set_popup(self, shown):
        with self.lock:
            if shown:
                self.terminals[POPUP] = type(self.terminals["t1"])(POPUP, "popup")
            self.popup = shown
        self.picture()

    def print(self, address, text):
        super().print(address, text)
        self.picture()

    def broadcast(self, terminal, output):
        """Herdr 1 sends pictures, not output."""


__all__ = ["Herdr1Machine", "POPUP"]
