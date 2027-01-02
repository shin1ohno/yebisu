"""What the device session takes from reading the pinned herdr-uikit, and not from a press."""
import os
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
# The commit whose two conversions of UIKit's modifier flags were read: fn is in neither.
READ = "70a6c3a1835be0871c73339eef5d2b647c1eface"
CONVERSIONS = ("window/convert.rs", "window/text_input/keymap.rs")


def pinned():
    lock = (ROOT / "Cargo.lock").read_text(encoding="utf-8")
    return re.search(r'github\.com/shin1ohno/herdr-uikit\?rev=\w+#(\w+)"', lock).group(1)


class Function(unittest.TestCase):
    """dc-log-p8/p8mod.6, 24, 39, 40, 57 and 58 are not pressed with fn in the settings they
    name. They rest on presses with fn in two others, and on this: the SDK never tells yebisu
    of fn, so the chord is the plain one under every setting."""

    def test_the_pinned_sdk_is_the_one_that_was_read(self):
        self.assertEqual(
            pinned(), READ,
            f"see whether {' and '.join(CONVERSIONS)} still say `function: false`, then change READ")

    def test_no_conversion_of_modifiers_tells_of_fn(self):
        home = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo")
        sources = list(home.glob(f"git/checkouts/herdr-uikit-*/{pinned()[:7]}/src"))
        if not sources:
            self.skipTest("cargo has not fetched herdr-uikit here")
        for name in CONVERSIONS:
            text = (sources[0] / name).read_text(encoding="utf-8")
            told = re.findall(r"Modifiers \{[^{}]*\bfunction: ([^,\n]+)", text)
            self.assertTrue(told, name)
            self.assertEqual(set(told), {"false"}, name)


if __name__ == "__main__":
    unittest.main()
