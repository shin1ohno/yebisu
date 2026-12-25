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

    def test_issue_84_system_parts_stay_dark_like_the_app(self):
        # yebisu draws dark colours only (shell/style.rs). Without this key the
        # keyboard, menus and native search panel follow a light iPad.
        self.assertEqual(self.info.get("UIUserInterfaceStyle"), "Dark")

    def test_review_10035296343_ipados_never_wakes_the_app_in_the_background(self):
        # The only background time is the bounded task of background_grace.rs.
        for key in ("UIBackgroundModes", "BGTaskSchedulerPermittedIdentifiers"):
            self.assertNotIn(key, self.info)


class Permissions(unittest.TestCase):
    """iPadOS ends an app that asks for a permission without its text (issue 90)."""

    def setUp(self):
        self.info = plistlib.loads(PLIST.read_bytes())

    def test_issue_90_every_permission_that_is_asked_for_has_a_text(self):
        for key in ("NSMicrophoneUsageDescription",
                    "NSSpeechRecognitionUsageDescription",
                    "NSLocalNetworkUsageDescription"):
            text = self.info.get(key)
            self.assertIsInstance(text, str, key)
            self.assertGreater(len(text.strip()), 20, key)

    def test_the_speech_text_says_where_the_speech_can_go(self):
        self.assertIn("Apple", self.info["NSSpeechRecognitionUsageDescription"])

    def test_photos_need_no_permission(self):
        """The picker runs outside the app; asking for the library would be more than it needs."""
        for key in ("NSPhotoLibraryUsageDescription",
                    "NSPhotoLibraryAddUsageDescription",
                    "NSCameraUsageDescription"):
            self.assertNotIn(key, self.info)


class PermissionTexts(unittest.TestCase):
    def test_issue_90_every_prompt_says_why(self):
        # iPadOS ends an app that asks for one of these without a text.
        info = plistlib.loads(PLIST.read_bytes())
        for key in ("NSLocalNetworkUsageDescription", "NSMicrophoneUsageDescription",
                    "NSSpeechRecognitionUsageDescription"):
            self.assertTrue(info.get(key, "").strip(), key)


if __name__ == "__main__":
    unittest.main()
