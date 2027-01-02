"""The bundle's Info.plist lets iPadOS resize yebisu's scene instead of scaling its picture.

Apple TN3192, "Determine if your app should update": a resizable app provides a launch
screen, supports all orientations and doesn't include the UIRequiresFullScreen key.
"""
import os
import plistlib
import unittest
from pathlib import Path

PLIST = Path(os.environ.get("YEBISU_INFO_PLIST", Path(__file__).with_name("Info.plist")))


class ResizableScene(unittest.TestCase):
    def setUp(self):
        self.info = plistlib.loads(PLIST.read_bytes())

    def test_no_full_screen_key(self):
        # Present with the value false still counts as included.
        self.assertNotIn("UIRequiresFullScreen", self.info)

    def test_launch_screen_is_configured(self):
        self.assertTrue(self.info.get("UILaunchScreen"), "UILaunchScreen is missing or empty")

    def test_all_orientations(self):
        self.assertEqual(len(set(self.info["UISupportedInterfaceOrientations~ipad"])), 4)


class Documents(unittest.TestCase):
    """The Files app shows an app's Documents only with both keys: the owner takes the files of Measure out there
    (crates/yebisu/src/measure.rs)."""

    def test_the_files_app_shows_them(self):
        info = plistlib.loads(PLIST.read_bytes())
        self.assertIs(info.get("UIFileSharingEnabled"), True)
        self.assertIs(info.get("LSSupportsOpeningDocumentsInPlace"), True)


if __name__ == "__main__":
    unittest.main()
