"""The parts of scripts/bell/phone_simulator.py that need no Mac."""
import importlib.util
from pathlib import Path
import unittest

PATH = Path(__file__).resolve().parents[1] / "bell/phone_simulator.py"
SPEC = importlib.util.spec_from_file_location("phone_simulator", PATH)
SIMULATOR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SIMULATOR)

RUNTIME = "com.apple.CoreSimulator.SimRuntime."


def device(name, udid):
    return {"name": name, "udid": udid, "isAvailable": True}


class ChooseTests(unittest.TestCase):
    DEVICES = {
        RUNTIME + "iOS-27-1": [device("iPhone 18 Pro", "old"), device("iPad Air 11-inch (M4)", "old-pad")],
        RUNTIME + "iOS-27-2": [device("iPhone Air", "air"), device("iPhone 17", "17"), device("iPad mini", "mini")],
        RUNTIME + "watchOS-27-2": [device("Apple Watch SE 3 (40mm)", "se")],
    }

    def test_the_newest_system_wins_over_a_wanted_name(self):
        self.assertEqual(SIMULATOR.choose(self.DEVICES, "iphone")["udid"], "17")

    def test_any_device_of_the_kind_is_better_than_none(self):
        self.assertEqual(SIMULATOR.choose(self.DEVICES, "ipad")["udid"], "mini")
        self.assertEqual(SIMULATOR.choose(self.DEVICES, "watch")["udid"], "se")
        self.assertIsNone(SIMULATOR.choose({}, "watch"))

    def test_unavailable_devices_are_left_out(self):
        gone = {RUNTIME + "iOS-27-2": [{**device("iPhone 17", "x"), "isAvailable": False}]}
        self.assertIsNone(SIMULATOR.choose(gone, "iphone"))


class PictureTests(unittest.TestCase):
    def test_names_lose_what_xcode_added_and_other_attachments_are_left_out(self):
        manifest = [{"attachments": [
            {"exportedFileName": "A.png",
             "suggestedHumanReadableName": "iphone-list_0_12345678-ABCD-4ABC-8ABC-1234567890AB.png"},
            {"exportedFileName": "B.png", "suggestedHumanReadableName": "ipad-detail-approval.png"},
            {"exportedFileName": "C.txt", "suggestedHumanReadableName": "Debug description_0.txt"},
        ]}, {}]
        self.assertEqual(list(SIMULATOR.pictures(manifest)), [("A.png", "iphone-list.png"), ("B.png", "ipad-detail-approval.png")])


if __name__ == "__main__":
    unittest.main()
