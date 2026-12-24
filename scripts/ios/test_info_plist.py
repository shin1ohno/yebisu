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


class Permissions(unittest.TestCase):
    def test_issue_90_every_prompt_says_why(self):
        # iPadOS ends an app that asks for one of these without a text.
        info = plistlib.loads(PLIST.read_bytes())
        for key in ("NSLocalNetworkUsageDescription", "NSMicrophoneUsageDescription",
                    "NSSpeechRecognitionUsageDescription"):
            self.assertTrue(info.get(key, "").strip(), key)


if __name__ == "__main__":
    unittest.main()
