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

    def test_review_10035296343_ipados_never_wakes_the_app_in_the_background(self):
        # The only background time is the bounded task of background_grace.rs.
        for key in ("UIBackgroundModes", "BGTaskSchedulerPermittedIdentifiers"):
            self.assertNotIn(key, self.info)


if __name__ == "__main__":
    unittest.main()
