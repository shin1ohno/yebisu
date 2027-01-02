import json
from pathlib import Path
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from fixture_host import Log  # noqa: E402
from herdr1_host import BOOT, Herdr1Machine, POPUP  # noqa: E402
import herdr1_wire as wire  # noqa: E402

# Five messages as sheprd-protocol at 23a1c605 (the app's own crate) encodes them.
FROM_THE_APP = bytes.fromhex(
    "3b0000001411656e64706f696e742e68656c6c6f2e7631277b22737572666163655f73697a65223a7b22636f6c73223a3130302c2272"
    "6f7773223a33307d7d080000000c0914fb2c012800790000000d0577313a7032080109e381abe381bbe3829300010000010141000101"
    "fc701101000000010002010141000101fc7011010000000f630200010141000101fc701101000000020401010141000101fc70110100"
    "000010050000010141000101fc70110100000200000101020304010102030400010303610a62400000000f01623c7b226964223a2272"
    "31222c226d6574686f64223a227461622e666f637573222c22706172616d73223a7b227461625f6964223a2277313a7432227d7d0200"
    "00001201")
# A surface that the same crate decoded and validated: 5 by 2 cells, one pane, a popup over it.
SURFACE = bytes.fromhex(
    "4c0300000d016207fb2c010a03e697a50000000000012000000000000161000000000001200000000000012000000000000120000000"
    "000001200000000000012000000000000120000000000001200000000000050201030001020000010577313a7031fb2c010000050200"
    "0005020001000002010000002d2800010274390170000064017800000000000120000000000001200000000000012000000000000120"
    "000000000001200000000000012000000000000120000000000001200000000000012000000000000120000000000001200000000000"
    "012000000000000120000000000001200000000000012000000000000120000000000001200000000000012000000000000120000000"
    "000001200000000000012000000000000120000000000001200000000000012000000000000120000000000001200000000000012000"
    "000000000120000000000001200000000000012000000000000120000000000001200000000000012000000000000120000000000001"
    "200000000000012000000000000120000000000001200000000000012000000000000120000000000001200000000000012000000000"
    "000120000000000001200000000000012000000000000120000000000001200000000000012000000000000120000000000001200000"
    "000000012000000000000120000000000001200000000000012000000000000120000000000001200000000000012000000000000120"
    "000000000001200000000000012000000000000120000000000001200000000000012000000000000120000000000001200000000000"
    "012000000000000120000000000001200000000000012000000000000120000000000001200000000000012000000000000120000000"
    "000001200000000000012000000000000120000000000001200000000000012000000000000120000000000001200000000000012000"
    "000000000120000000000001200000000000012000000000000120000000000001200000000000012000000000000120000000000001"
    "200000000000012000000000000120000000000001200000000000012000000000000120000000000001200000000000012000000000"
    "000120000000000001200000000000012000000000001405010100010200000000b464000000")


class NoMore:
    @staticmethod
    def recv(_):
        return b""


class Line:
    """The app's end of a connection: keeps what the host sent."""

    def __init__(self):
        self.sent = []

    def sendall(self, data):
        self.sent.append(data)


class WireTest(unittest.TestCase):
    def test_it_reads_what_the_apps_crate_writes(self):
        found = [wire.client_message(body) for body in Herdr1Machine._messages(NoMore, FROM_THE_APP)]
        self.assertEqual(found[1:], [
            ("ClientShellResize", (300, 40)),
            ("PaneInput", ("w1:p2", ["にほん".encode(), b"\r", None, b"\x03", b"\x1b[1;3D", b"\x1b[15~", None,
                                     b"\x1b[200~a\nb\x1b[201~"])),
            ("Request", ("b", {"id": "r1", "method": "tab.focus", "params": {"tab_id": "w1:t2"}})),
            ("Focus", None)])
        self.assertEqual(json.loads(found[0][1][1])["surface_size"], {"cols": 100, "rows": 30})

    def test_it_writes_what_the_apps_crate_reads(self):
        made = wire.pane_surface("b", 7, 300, "w1:p1", ["日a"], (5, 2), ("t9", "p", ["x"]))
        self.assertEqual(made.hex(), SURFACE.hex())

    def test_a_cut_message_is_refused(self):
        with self.assertRaises(wire.WireError):
            wire.client_message(b"\x0d\x05w1")


class MachineTest(unittest.TestCase):
    def setUp(self):
        self.log = Log()
        self.machine = Herdr1Machine("qa-one", [("work", ["alpha", "beta"])], self.log, ssh=False)
        self.addCleanup(self.machine.close)
        from herdr1_host import Viewer
        self.viewer = Viewer(Line(), 1)
        self.machine.links.add(self.viewer)

    def request(self, method, **params):
        self.machine.take(self.viewer, "Request", (BOOT, {"id": "1", "method": method, "params": params}))

    def test_input_is_logged_per_terminal(self):
        self.machine.take(self.viewer, "PaneInput", ("w1:p1", [b"a", None, b"\r"]))
        self.request("tab.focus", tab_id="w1:t2")
        self.machine.take(self.viewer, "PaneInput", ("w1:p2", ["に".encode()]))
        self.assertEqual(self.log.bytes_of("qa-one", "t1"), b"a\r")
        self.assertEqual(self.log.bytes_of("qa-one", "t2").decode(), "に")
        self.assertEqual(self.machine.snapshot()["focused_pane_id"], "w1:p2")

    def test_a_popup_takes_its_own_input(self):
        self.machine.set_popup(True)
        self.machine.take(self.viewer, "PopupInput", (POPUP, [b"y"]))
        self.assertEqual(self.log.bytes_of("qa-one", POPUP), b"y")

    def test_a_held_frame_leaves_only_the_state(self):
        self.machine.hold_frames()
        self.viewer.line.sent.clear()
        self.machine.focus("t2")
        self.assertEqual(len(self.viewer.line.sent), 1)
        self.machine.release_frames()
        self.assertEqual(len(self.viewer.line.sent), 2)


if __name__ == "__main__":
    unittest.main()
