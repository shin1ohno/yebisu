"""The stages of the phone app's TestFlight run, each through main(), with stand-ins for Apple's tools."""
import base64
import contextlib
import io
import json
import os
from pathlib import Path
import plistlib
import tempfile
import unittest
from unittest.mock import patch
import zipfile

from phone_fixtures import CERTIFICATE, IDENTITY, KEYCHAINS, calls, d, info, make_app, p, profile, tools

APP = p.BUNDLES[-1]
PASSWORD = "fixture-password"
KEY_TEXT = "-----BEGIN PRIVATE KEY-----\ninert-fixture-key-text\n-----END PRIVATE KEY-----\n"


class PhoneCase(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.home = self.root / "home"
        self.home.mkdir()
        self.state()
        self.directory = self.root / d.DIRECTORY
        self.ipa = self.directory / "YebisuPhone.ipa"
        self.env = {
            "PATH": f"{tools(self.root / 'tools')}:{os.environ['PATH']}", "FIXTURE_HOME": str(self.home),
            "TMPDIR": str(self.root), "RUNNER_TEMP": str(self.root), "GITHUB_RUN_NUMBER": "42",
            "GITHUB_REF": "refs/heads/main", "ASC_KEY_ID": "FIXTUREKEY",
            "ASC_ISSUER_ID": "12345678-1234-1234-1234-123456789012", "ASC_KEY_P8": KEY_TEXT,
            "PHONE_ASC_APP_ID": "1234567890", "APPLE_TEAM_ID": p.TEAM,
            "IOS_P12_BASE64": base64.b64encode(b"fixture-p12").decode(), "IOS_P12_PASSWORD": PASSWORD,
        }
        self.found = {bundle.identifier: [profile(bundle)] for bundle in p.BUNDLES}
        self.refusal = None
        for change in (patch.object(p, "from_api", side_effect=self.api), patch.object(p, "token", return_value="bearer"),
                       patch.object(p, "record_problem", side_effect=lambda *_: self.refusal),
                       patch.object(d, "marketing_version", return_value="1.2.3")):
            change.start()
            self.addCleanup(change.stop)

    def api(self, _bearer):
        return self.found

    def state(self, **changes):
        state = {"identities": ["F" * 40, IDENTITY], "keychains": KEYCHAINS, **changes}
        (self.home / "state.json").write_text(json.dumps(state))

    def run_stage(self, *args, **changes):
        env = {key: value for key, value in {**self.env, **changes}.items() if value is not None}
        output, errors = io.StringIO(), io.StringIO()
        # tempfile remembers the first directory it was told.
        with patch.dict(os.environ, env, clear=True), patch.object(tempfile, "tempdir", None), \
                contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors):
            status = d.main([str(arg) for arg in args])
        text = output.getvalue() + errors.getvalue()
        for private in (KEY_TEXT.splitlines()[1], PASSWORD, self.env["IOS_P12_BASE64"], "bearer"):
            self.assertNotIn(private, text)
        return status, text

    def ready(self):
        self.app = make_app(self.root / "archive/YebisuPhone.app")
        self.assertEqual(self.run_stage("materialize")[0], 0)

    def package(self, **changes):
        return self.run_stage("package", "--app", self.app, "--ipa", self.ipa, **changes)


class InputTests(PhoneCase):
    def test_validate_writes_nothing_and_says_where_the_profiles_are(self):
        before = sorted(self.root.rglob("*"))
        status, text = self.run_stage("validate")
        self.assertEqual(status, 0, text)
        self.assertIn("profiles from App Store Connect; no files written", text)
        self.assertEqual(sorted(self.root.rglob("*")), before)

    def test_each_missing_secret_is_named(self):
        for name in d.VALIDATED:
            with self.subTest(name=name):
                self.assertIn("missing secrets: " + name, self.run_stage("validate", **{name: None})[1])
        for name in d.MATERIALIZED:
            with self.subTest(materialize=name):
                self.assertIn("missing secrets: " + name, self.run_stage("materialize", **{name: ""})[1])
        self.assertFalse(self.directory.exists())

    def test_malformed_inputs_are_refused_without_showing_them(self):
        for name in (*d.VALIDATED, "GITHUB_REF", "GITHUB_RUN_NUMBER"):
            if name == "IOS_P12_PASSWORD":
                continue
            with self.subTest(name=name):
                status, text = self.run_stage("validate", **{name: "sensitive-invalid!"})
                self.assertEqual(status, 1)
                self.assertNotIn("sensitive", text)
                self.assertRegex(text, r"error: .*" + ("TestFlight runs only from" if name == "GITHUB_REF" else name))
        for number in ("0", "10000", "01", ""):
            self.assertEqual(self.run_stage("validate", GITHUB_RUN_NUMBER=number)[0], 1, number)

    def test_a_missing_profile_or_a_wrong_record_stops_before_the_build(self):
        del self.found[APP.identifier]
        status, text = self.run_stage("validate")
        self.assertEqual(status, 1)
        self.assertIn("com.shin1ohno.yebisu.phone: there is no profile; and there is no secret", text)
        self.refusal = "PHONE_ASC_APP_ID belongs to another app"
        self.assertIn(self.refusal, self.run_stage("validate")[1])

    def test_materialize_writes_only_private_files(self):
        early = profile(APP, Name="early")
        self.found[APP.identifier].append(early)
        only = dict.fromkeys(("PHONE_ASC_APP_ID", "APPLE_TEAM_ID", "IOS_P12_PASSWORD"))
        status, text = self.run_stage("materialize", **only)
        self.assertEqual(status, 0, text)
        self.assertEqual(self.directory.stat().st_mode & 0o777, 0o700)
        files = {path.name: path for path in self.directory.iterdir()}
        self.assertEqual(sorted(files), sorted(["AuthKey.p8", "distribution.p12", f"{p.APP}.1.mobileprovision",
                                                *(f"{bundle.identifier}.0.mobileprovision" for bundle in p.BUNDLES)]))
        self.assertEqual({path.stat().st_mode & 0o777 for path in files.values()}, {0o600})
        self.assertEqual(files[f"{p.APP}.1.mobileprovision"].read_bytes(), early)

    def test_materialize_refuses_a_directory_planted_before_it(self):
        elsewhere = self.root / "elsewhere"
        elsewhere.mkdir()
        self.directory.symlink_to(elsewhere)
        status, text = self.run_stage("materialize")
        self.assertEqual(status, 1)
        self.assertIn("materialize failed: FileExistsError", text)
        self.assertEqual(list(elsewhere.iterdir()), [])


class BuildTests(PhoneCase):
    def build(self):
        output = self.root / "phone"
        return output, *self.run_stage("build", "--output", output)

    def test_the_archive_is_unsigned_and_has_one_version_everywhere(self):
        make_app(self.home / "product.app", "0.1.0", "1")
        output, status, text = self.build()
        self.assertEqual(status, 0, text)
        app = output / "YebisuPhone.xcarchive/Products/Applications/YebisuPhone.app"
        self.assertIn(str(app), text)
        generate, archive = calls(self.home)
        self.assertEqual(generate, ["xcodegen", "generate", "--spec", str(d.ROOT / "phone/project.yml")])
        for word in ("archive", "Release", "generic/platform=iOS", "CODE_SIGNING_ALLOWED=NO", "MARKETING_VERSION=1.2.3",
                     "CURRENT_PROJECT_VERSION=42", "APS_ENVIRONMENT=production"):
            self.assertIn(word, archive)
        self.assertNotIn("-allowProvisioningUpdates", archive)

    def test_a_failed_or_odd_archive_stops_here(self):
        make_app(self.home / "product.app")
        self.state(failing="xcodebuild")
        self.assertEqual(self.build()[1], 1)
        (self.home / "product.app/Extra.framework").mkdir()
        self.state()
        output = self.root / "second"
        status, text = self.run_stage("build", "--output", output)
        self.assertEqual(status, 1)
        self.assertIn("nested code without a signing rule: Extra.framework", text)


class InspectTests(PhoneCase):
    def refused(self, change):
        app = make_app(self.root / f"case-{len(list(self.root.glob('case-*')))}/YebisuPhone.app")
        d.inspect(app, "1.2.3", "42")
        change(app)
        with self.assertRaises(ValueError) as caught:
            d.inspect(app, "1.2.3", "42")
        return str(caught.exception)

    def test_every_value_app_store_connect_or_ios_checks_is_checked_first(self):
        for bundle in p.BUNDLES:
            keys = [key for key in info(bundle, "1.2.3", "42")]
            for key in keys:
                def drop(app, key=key, bundle=bundle):
                    path = app / bundle.path / "Info.plist"
                    values = plistlib.loads(path.read_bytes())
                    del values[key]
                    path.write_bytes(plistlib.dumps(values))
                if key == "CFBundleIconName" and bundle.path.endswith(".appex"):
                    continue
                with self.subTest(bundle=bundle.identifier, key=key):
                    self.assertRegex(self.refused(drop), f"{key}|has no program")

    def test_parts_of_two_versions_are_refused(self):
        def older(app):
            path = app / p.BUNDLES[0].path / "Info.plist"
            path.write_bytes(plistlib.dumps(info(p.BUNDLES[0], "1.2.3", "41")))
        self.assertIn("phone.notifications is not as expected: CFBundleVersion", self.refused(older))

    def test_code_that_no_rule_signs_is_refused(self):
        self.assertIn("Debug.dylib", self.refused(lambda app: (app / "Debug.dylib").touch()))
        self.assertIn("a program without a signing rule: Watch/YebisuWatch.app/helper", self.refused(
            lambda app: (app / "Watch/YebisuWatch.app/helper").write_bytes(bytes.fromhex("cafebabe0000"))))
        self.assertIn("nested code", self.refused(lambda app: (app / "PlugIns/Third.appex").mkdir()))
        self.assertIn("already signed", self.refused(lambda app: (app / "_CodeSignature").mkdir()))
        self.assertIn("symlinks", self.refused(lambda app: (app / "link").symlink_to("Assets.car")))
        self.assertIn("Assets.car", self.refused(lambda app: (app / "Watch/YebisuWatch.app/Assets.car").unlink()))
        self.assertIn("Info.plist", self.refused(lambda app: (app / "Info.plist").write_bytes(b"no plist")))


class PackageTests(PhoneCase):
    def test_parts_are_signed_from_the_inside_out_with_their_own_profile(self):
        self.ready()
        before = sorted(path for path in self.app.rglob("*"))
        status, text = self.package()
        self.assertEqual(status, 0, text)
        self.assertEqual(sorted(path for path in self.app.rglob("*")), before, "the archive stays as it was")
        done = calls(self.home)
        signed = [call for call in done if call[0] == "codesign" and "--sign" in call]
        self.assertEqual([Path(call[-1]).name for call in signed],
                         ["YebisuPhoneNotifications.appex", "YebisuPhoneWidgets.appex", "YebisuWatch.app", "YebisuPhone.app"])
        keychain = next(call for call in done if call[:2] == ["security", "create-keychain"])[-1]
        for call in signed:
            self.assertEqual((call[call.index("--sign") + 1], call[call.index("--keychain") + 1]), (IDENTITY, keychain))
        self.assertEqual(done[-2:], [["security", "delete-keychain", keychain],
                                     ["security", "list-keychains", "-d", "user", "-s", *KEYCHAINS]])
        self.assertFalse(Path(keychain).parent.exists())
        self.assertEqual(self.ipa.stat().st_mode & 0o777, 0o600)
        with zipfile.ZipFile(self.ipa) as archive:
            for bundle in p.BUNDLES:
                prefix = "Payload/YebisuPhone.app/" + (bundle.path + "/" if bundle.path else "")
                self.assertEqual(archive.read(prefix + "embedded.mobileprovision"), self.found[bundle.identifier][0])

    def test_the_summary_shows_the_rights_of_all_four(self):
        self.ready()
        self.package()
        status, text = self.run_stage("entitlements", "--ipa", self.ipa)
        self.assertEqual(status, 0, text)
        for bundle in p.BUNDLES:
            self.assertIn(f"## {bundle.identifier}\n", text)
        self.assertEqual(text.count("group.com.shin1ohno.yebisu.phone"), 3)
        self.assertEqual(text.count('` "aps-environment" ` | ` "production" `'), 1)
        self.assertEqual(text.count("time-sensitive"), 1)

    def test_a_signature_with_other_rights_is_never_uploaded(self):
        self.ready()
        self.package()
        for altered, key in (({p.APP: {"aps-environment": "development"}}, "aps-environment"),
                             ({p.APP: {p.TIME_SENSITIVE: "dropped"}}, "time-sensitive"),
                             ({p.APP + ".widgets": {p.GROUPS: "dropped"}}, "application-groups"),
                             ({p.APP: {"get-task-allow": 0}}, "get-task-allow"),
                             ({p.APP + ".watchkitapp": {"com.apple.developer.healthkit": True}}, "healthkit")):
            self.state(altered=altered)
            for stage in ("entitlements", "upload"):
                with self.subTest(key=key, stage=stage):
                    status, text = self.run_stage(stage, "--ipa", self.ipa)
                    self.assertEqual(status, 1)
                    self.assertRegex(text, f"{next(iter(altered))} is signed with other entitlements: .*{key}")
        self.assertFalse([call for call in calls(self.home) if call[0] == "xcrun"])
        self.ipa.unlink()
        self.assertEqual(self.package()[0], 1)
        self.assertFalse(self.ipa.exists())

    def test_every_failure_removes_the_keychain_and_leaves_no_ipa(self):
        self.ready()
        for label in ("create-keychain", "unlock-keychain", "import", "set-key-partition-list", "find-identity",
                      "register", "sign", "verify", "display", "ditto", "delete-keychain"):
            with self.subTest(failing=label):
                (self.home / "calls.jsonl").unlink(missing_ok=True)
                self.state(failing=label)
                status, text = self.package()
                self.assertEqual(status, 1)
                self.assertFalse(self.ipa.exists())
                self.assertEqual(list(self.directory.glob("sign-*")), [])
                self.assertEqual([call[1] for call in calls(self.home)[-2:]], ["delete-keychain", "list-keychains"])
                self.assertIn("[redacted]" if label != "display" else "cannot read signed", text)

    def test_the_profile_that_holds_the_certificate_is_chosen(self):
        other = [profile(bundle, certificate=b"of another certificate", days=900) for bundle in p.BUNDLES]
        for bundle, content in zip(p.BUNDLES, other):
            self.found[bundle.identifier].insert(0, content)
        self.ready()
        self.assertEqual(self.package()[0], 0)
        with zipfile.ZipFile(self.ipa) as archive:
            self.assertIn(CERTIFICATE, plistlib.loads(self.inner(archive.read(
                "Payload/YebisuPhone.app/embedded.mobileprovision")))["DeveloperCertificates"])

    @staticmethod
    def inner(content):
        return content[content.index(b"<?xml"):content.index(b"</plist>") + 8]

    def test_a_certificate_that_one_profile_lacks_is_explained(self):
        self.found[p.APP + ".widgets"] = [profile(p.BUNDLES[1], certificate=b"another")]
        self.ready()
        status, text = self.package()
        self.assertEqual(status, 1)
        self.assertIn("no profile holds the certificate of IOS_P12_BASE64 for com.shin1ohno.yebisu.phone.widgets\n", text)
        self.state(identities=[])
        self.assertIn("IOS_P12_BASE64 for any bundle", self.package()[1])
        self.assertFalse(self.ipa.exists())

    def test_nothing_is_overwritten_or_packed_without_its_inputs(self):
        self.app = make_app(self.root / "archive/YebisuPhone.app")
        self.assertIn("signing files are missing", self.package()[1])
        self.ready()
        self.assertIn("IOS_P12_PASSWORD is required", self.package(IOS_P12_PASSWORD=None)[1])
        self.assertIn("CFBundleVersion", self.package(GITHUB_RUN_NUMBER="43")[1])
        self.ipa.write_bytes(b"other")
        self.assertIn("output already exists", self.package()[1])
        self.assertEqual(self.ipa.read_bytes(), b"other")
        self.assertFalse(calls(self.home))


class UploadTests(PhoneCase):
    def setUp(self):
        super().setUp()
        self.ready()
        self.assertEqual(self.package()[0], 0)
        (self.home / "calls.jsonl").unlink()

    def test_altool_gets_the_key_as_a_file_and_its_output_is_filtered(self):
        status, text = self.run_stage("upload", "--ipa", self.ipa)
        self.assertEqual(status, 0, text)
        upload = calls(self.home)[-1]
        self.assertEqual(upload, ["xcrun", "altool", "--upload-package", str(self.ipa), "--api-key", "FIXTUREKEY",
                                  "--api-issuer", self.env["ASC_ISSUER_ID"], "--p8-file-path",
                                  str(self.directory / "AuthKey.p8"), "--output-format", "json"])
        self.assertIn("No errors uploading", text)
        self.assertNotIn("FIXTUREKEY", text)

    def test_only_the_phone_app_is_uploaded(self):
        for names in (["Payload/Other.app/Info.plist"], ["Payload/YebisuPhone.app/Info.plist", "Other/file"],
                      ["../escape"], ["Payload/YebisuPhone.app/Info.plist", "Payload/Other.app/Info.plist"]):
            self.ipa.unlink()
            with zipfile.ZipFile(self.ipa, "w") as archive:
                for name in names:
                    archive.writestr(name, b"x")
            with self.subTest(names=names):
                self.assertEqual(self.run_stage("upload", "--ipa", self.ipa)[0], 1)
        self.ipa.write_bytes(b"no archive")
        self.assertIn("upload failed: BadZipFile", self.run_stage("upload", "--ipa", self.ipa)[1])
        self.ipa.unlink()
        self.assertIn("IPA is missing", self.run_stage("upload", "--ipa", self.ipa)[1])
        self.assertFalse([call for call in calls(self.home) if call[0] == "xcrun"])

    def test_a_bad_identifier_or_a_missing_key_sends_nothing(self):
        for name in ("ASC_KEY_ID", "ASC_ISSUER_ID", "PHONE_ASC_APP_ID"):
            self.assertEqual(self.run_stage("upload", "--ipa", self.ipa, **{name: None})[0], 1, name)
        (self.directory / "AuthKey.p8").unlink()
        self.assertIn("upload key is missing", self.run_stage("upload", "--ipa", self.ipa)[1])
        self.assertFalse([call for call in calls(self.home) if call[0] == "xcrun"])

    def test_a_refused_upload_fails(self):
        self.state(failing="xcrun")
        status, text = self.run_stage("upload", "--ipa", self.ipa)
        self.assertEqual(status, 1)
        self.assertIn("a tool failed with exit status 7", text)


if __name__ == "__main__":
    unittest.main()
