"""Where the phone app's profiles come from: a pretended App Store Connect, and the secret."""
import base64
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import io
import contextlib
import json
import lzma
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import threading
import unittest
from unittest.mock import patch
import urllib.parse

from phone_fixtures import p, profile

ROOT = Path(__file__).resolve().parents[2]
APP = p.BUNDLES[-1]
KEY = {"ASC_KEY_ID": "FIXTUREKEY", "ASC_ISSUER_ID": "12345678-1234-1234-1234-123456789012"}


def encoded(content):
    return base64.b64encode(content).decode()


def secret(**changes):
    values = {bundle.identifier: encoded(profile(bundle)) for bundle in p.BUNDLES}
    return json.dumps({**values, **changes})


def answer(profiles, after=None):
    """The API's shape: profiles name their bundle by a key that `included` explains."""
    bundles = {identifier: f"B{number}" for number, identifier in enumerate(dict.fromkeys(name for name, *_ in profiles))}
    return {"data": [{"type": "profiles", "id": f"P{number}",
                      "attributes": {"profileContent": encoded(content), "expirationDate": expiry},
                      "relationships": {"bundleId": {"data": {"type": "bundleIds", "id": bundles[name]}}}}
                     for number, (name, expiry, content) in enumerate(profiles)],
            "included": [{"type": "bundleIds", "id": key, "attributes": {"identifier": name}}
                         for name, key in bundles.items()],
            "links": {"next": after} if after else {}}


def every(**changes):
    return [(bundle.identifier, "2027-06-01T00:00:00.000+00:00", profile(bundle, **changes)) for bundle in p.BUNDLES]


class ProfileTests(unittest.TestCase):
    def test_the_table_is_what_the_project_declares(self):
        """A capability added to phone/project.yml and not here would be missing in the released app."""
        text = (ROOT / "phone/project.yml").read_text()
        targets = re.split(r"^  (\w+):\n", text.split("\ntargets:\n", 1)[1].split("\nschemes:\n", 1)[0], flags=re.M)
        found = {}
        for name, body in zip(targets[1::2], targets[2::2]):
            identifier = re.search(r"PRODUCT_BUNDLE_IDENTIFIER: (\S+)", body).group(1)
            block = re.search(r"^    entitlements:\n      path: .*\n      properties:\n((?:        .*\n)+)", body, re.M)
            lines = re.findall(r"^        ([\w.-]+): (.*)$", block.group(1), re.M) if block else []
            values = {}
            for key, value in lines:
                value = {"$(APS_ENVIRONMENT)": "production", "true": True}.get(value, value)
                values[key] = re.split(r",\s*", value[1:-1]) if isinstance(value, str) and value[0] == "[" else value
            found[identifier] = (name, values)
        self.assertEqual(found.pop(p.APP + ".uitests")[0], "YebisuPhoneUITests")
        self.assertEqual({name: values for name, (_, values) in found.items()},
                         {bundle.identifier: bundle.declared for bundle in p.BUNDLES})
        for bundle in p.BUNDLES[:-1]:
            self.assertEqual(Path(bundle.path).stem, found[bundle.identifier][0])
        self.assertIn("MARKETING_VERSION", text, "positive control")

    def test_a_bundle_is_signed_with_what_it_declares_and_nothing_more(self):
        signed = p.entitlements(p.peek(profile(APP)), APP)
        self.assertEqual(signed, {
            "application-identifier": f"{p.TEAM}.{p.APP}", "com.apple.developer.team-identifier": p.TEAM,
            "get-task-allow": False, "beta-reports-active": True, "aps-environment": "production",
            "com.apple.developer.usernotifications.time-sensitive": True,
            "com.apple.security.application-groups": ["group.com.shin1ohno.yebisu.phone"]})
        watch = p.BUNDLES[2]
        self.assertEqual(len(p.entitlements(p.peek(profile(watch)), watch)), 4)

    def test_a_profile_that_does_not_fit_says_why(self):
        for expected, content in {
            "does not grant aps-environment": profile(APP, without=["aps-environment"]),
            "does not grant aps-environment,": profile(APP, rights={"aps-environment": "development",
                                                                  "com.apple.security.application-groups": []}),
            "usernotifications.time-sensitive": profile(APP, without=[p.TIME_SENSITIVE]),
            "application-groups": profile(APP, rights={"com.apple.security.application-groups": ["group.other"]}),
            "expired": profile(APP, days=-1),
            "not for this exact identifier": profile(APP, rights={"application-identifier": f"{p.TEAM}.*"}),
            "not for the App Store": profile(APP, ProvisionedDevices=["one"]),
            "is for AL9567565U.com.shin1ohno.yebisu.phone.widgets": profile(p.BUNDLES[1]),
            "belongs to team": profile(APP, rights={"com.apple.developer.team-identifier": "OTHER"}),
        }.items():
            with self.subTest(expected=expected), self.assertRaisesRegex(ValueError, re.escape(expected)):
                p.entitlements(p.peek(content), APP)
        with self.assertRaisesRegex(ValueError, "not for the App Store"):
            p.entitlements(p.peek(profile(APP, rights={"get-task-allow": True})), APP)
        for content in (b"", b"<?xml </plist>", b"<?xml version='1.0'?><plist><array/></plist>", b"x" * (2 << 20)):
            with self.subTest(content=content[:20]), self.assertRaisesRegex(ValueError, "not a provisioning profile"):
                p.peek(content)


class SecretTests(unittest.TestCase):
    def test_a_value_may_be_compressed(self):
        plain = profile(APP)
        found = p.from_secret(secret(**{p.APP: encoded(lzma.compress(plain))}))
        self.assertEqual(found[p.APP], [plain])
        self.assertEqual(set(found), {bundle.identifier for bundle in p.BUNDLES})

    def test_a_malformed_secret_is_refused_without_showing_it(self):
        bomb = encoded(lzma.compress(b"\0" * (64 << 20)))
        for text, expected in ((secret()[:-1], "must be a JSON object"), ("[]", "must be a JSON object"),
                               (secret(**{p.APP: 1}), "must be a JSON object"),
                               (secret(**{"com.example.sensitive": "eA=="}), "exactly the phone app's four"),
                               (secret(**{p.APP: "sensitive!"}), "not valid base64"),
                               (secret(**{p.APP: bomb}), "not valid base64"),
                               (secret(**{p.APP: encoded(lzma.compress(b"x" * 999)[:-9])}), "not valid base64")):
            with self.subTest(text=text[-20:]), self.assertRaisesRegex(ValueError, expected) as caught:
                p.from_secret(text)
            self.assertNotIn("sensitive", str(caught.exception))

    def test_pack_makes_a_secret_that_fits_githubs_limit(self):
        with tempfile.TemporaryDirectory() as temporary:
            paths = []
            for number, bundle in enumerate(p.BUNDLES):
                # Certificates and signatures are the part that does not shrink.
                content = profile(bundle, certificate=os.urandom(1500)) + os.urandom(5000)
                paths.append(Path(temporary) / f"Profile {number}.mobileprovision")
                paths[-1].write_bytes(content)
            stdout, stderr = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr):
                self.assertEqual(p.main(["pack", *map(str, paths)]), 0)
                self.assertEqual(p.main(["pack", *map(str, paths[1:])]), 1)
                self.assertEqual(p.main(["pack", *map(str, paths), str(paths[0])]), 1)
                self.assertEqual(p.main(["pack"]), 2)
            self.assertLess(len(stdout.getvalue()), 48_000)
            self.assertIn("there is no profile for com.shin1ohno.yebisu.phone.notifications", stderr.getvalue())
            self.assertIn("is a second profile for", stderr.getvalue())
            found = p.from_secret(stdout.getvalue())
            self.assertEqual([found[bundle.identifier][0] for bundle in p.BUNDLES], [path.read_bytes() for path in paths])
            paths[0].write_bytes(profile(APP, without=["aps-environment"]))
            with self.assertRaisesRegex(ValueError, "Profile 0.mobileprovision: the profile does not grant aps-env"):
                p.pack(paths[:1])


@unittest.skipUnless(shutil.which("openssl"), "openssl is not installed")
class TokenTests(unittest.TestCase):
    def test_openssl_accepts_the_token_and_no_file_holds_the_key(self):
        with tempfile.TemporaryDirectory() as temporary:
            key = subprocess.run(["openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout"],
                                 capture_output=True, check=True).stdout
            key = subprocess.run(["openssl", "pkcs8", "-topk8", "-nocrypt"], input=key, capture_output=True, check=True).stdout
            public = Path(temporary) / "public.pem"
            public.write_bytes(subprocess.run(["openssl", "pkey", "-pubout"], input=key, capture_output=True, check=True).stdout)
            for now in range(1_800_000_000, 1_800_000_012):
                token = p.token("FIXTUREKEY", KEY["ASC_ISSUER_ID"], key.decode(), now)
                text, signature = token.rsplit(".", 1)
                raw = base64.urlsafe_b64decode(signature + "==")
                self.assertEqual(len(raw), 64)
                # Back to the form openssl reads: two integers with a leading zero, so that none is negative.
                numbers = b"".join(b"\x02\x21\x00" + raw[at:at + 32] for at in (0, 32))
                file = Path(temporary) / "signature"
                file.write_bytes(self.minimal(numbers))
                result = subprocess.run(["openssl", "dgst", "-sha256", "-verify", str(public), "-signature", str(file)],
                                        input=text.encode(), capture_output=True, check=False)
                self.assertEqual(result.returncode, 0, result.stderr)
            claims = json.loads(base64.urlsafe_b64decode(text.split(".")[1] + "=="))
            self.assertEqual(claims["exp"] - claims["iat"], 600)
            self.assertEqual({path.name for path in Path(temporary).iterdir()}, {"public.pem", "signature"})

    @staticmethod
    def minimal(numbers):
        out = b""
        for at in (0, 35):
            value = numbers[at + 2:at + 35].lstrip(b"\0") or b"\0"
            value = (b"\0" if value[0] & 0x80 else b"") + value
            out += b"\x02" + bytes([len(value)]) + value
        return b"\x30" + bytes([len(out)]) + out

    def test_odd_keys_and_signatures(self):
        with self.assertRaisesRegex(p.Refused, "^openssl cannot sign with ASC_KEY_P8$"):
            p.token("FIXTUREKEY", KEY["ASC_ISSUER_ID"], "-----BEGIN PRIVATE KEY-----\nsensitive\n-----END PRIVATE KEY-----\n")
        self.assertEqual(p.raw_signature(b"\x30\x07\x02\x01\x05\x02\x02\x00\x87"), b"\0" * 31 + b"\5" + b"\0" * 31 + b"\x87")
        for der in (b"", b"\x30\x00", b"\x30\x06\x02\x01\x01\x02\x05\x01", b"\x30\x03\x02\x01\x01"):
            with self.subTest(der=der), self.assertRaises(p.Refused):
                p.raw_signature(der)


class ApiTests(unittest.TestCase):
    def setUp(self):
        self.requests, self.answers = [], []
        test = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                test.requests.append((self.path, self.headers.get("Authorization")))
                status, body = test.answers.pop(0) if test.answers else (500, {})
                self.send_response(status)
                if status == 302:
                    self.send_header("Location", body)
                    body = {}
                self.end_headers()
                self.wfile.write(json.dumps(body).encode() if not isinstance(body, bytes) else body)

            def log_message(self, *_):
                pass

        server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.api = f"http://127.0.0.1:{server.server_port}/v1/"
        for change in (patch.object(p, "API", self.api), patch.object(p, "PAUSE", 0),
                       patch.dict(os.environ, {"no_proxy": "127.0.0.1,localhost"})):
            change.start()
            self.addCleanup(change.stop)

    def gather(self, *answers, env=KEY):
        self.answers = list(answers)
        return p.gather(env, "bearer-fixture")

    def test_the_api_is_asked_for_active_app_store_profiles(self):
        source, found = self.gather((200, answer(every())))
        self.assertEqual(source, "App Store Connect")
        self.assertEqual([p.peek(found[bundle.identifier][0])["Entitlements"]["application-identifier"]
                          for bundle in p.BUNDLES], [f"{p.TEAM}.{bundle.identifier}" for bundle in p.BUNDLES])
        path, bearer = self.requests[0]
        query = urllib.parse.parse_qs(urllib.parse.urlsplit(path).query)
        self.assertEqual((query["filter[profileType]"], query["filter[profileState]"]), (["IOS_APP_STORE"], ["ACTIVE"]))
        self.assertEqual(bearer, "Bearer bearer-fixture")

    def test_pages_are_followed_and_the_longest_lasting_profile_comes_first(self):
        late = profile(APP, Name="late")
        first = [(p.APP, "2027-01-01T00:00:00.000+00:00", profile(APP, Name="early")), ("com.example.other", "", b"x")]
        second = [(p.APP, "2027-12-01T00:00:00.000+00:00", late), *every()[:-1]]
        _, found = self.gather((200, answer(first, self.api + "profiles?cursor=2")), (200, answer(second)))
        self.assertEqual(len(found[p.APP]), 2)
        self.assertEqual(found[p.APP][0], late)
        self.assertEqual(len(self.requests), 2)

    def test_the_token_goes_to_one_host_only(self):
        # The same server under another name: a request there would be answered and counted.
        other = self.api.replace("127.0.0.1", "localhost") + "profiles"
        for reply in ((302, other), (200, answer(every()[:1], other))):
            self.requests.clear()
            with self.subTest(reply=reply[0]), self.assertRaisesRegex(ValueError, "no profiles to sign with"):
                self.gather(reply)
            self.assertEqual(len(self.requests), 1)

    def test_a_key_that_may_not_read_falls_back_to_the_secret(self):
        for status in (401, 403):
            source, found = self.gather((status, {"errors": [{"detail": "sensitive"}]}), env={**KEY, p.SECRET: secret()})
            self.assertEqual((source, len(found)), (p.SECRET, 4))
        with self.assertRaises(ValueError) as caught:
            self.gather((403, {"errors": [{"detail": "sensitive"}]}))
        self.assertIn("does not let this API key read here (HTTP 403)", str(caught.exception))
        self.assertIn("there is no secret PHONE_PROFILES_BASE64", str(caught.exception))
        self.assertNotIn("sensitive", str(caught.exception))

    def test_a_missing_or_unusable_profile_is_named(self):
        some = [item for item in every() if item[0] != p.APP] + [
            (p.APP, "2027-06-01T00:00:00.000+00:00", profile(APP, without=[p.TIME_SENSITIVE]))]
        with self.assertRaisesRegex(ValueError, "yebisu.phone: the profile does not grant .*time-sensitive"):
            self.gather((200, answer(some)))
        with self.assertRaisesRegex(ValueError, "yebisu.phone.widgets: there is no profile"):
            self.gather((200, answer([item for item in every() if not item[0].endswith("widgets")])))
        bad = secret(**{p.APP: encoded(profile(APP, days=-1))})
        with self.assertRaisesRegex(ValueError, "PHONE_PROFILES_BASE64: .*expired.*from App Store Connect: .*does not grant"):
            self.gather((200, answer(some)), env={**KEY, p.SECRET: bad})

    def test_short_outages_are_waited_out_and_odd_answers_are_not_trusted(self):
        self.assertEqual(self.gather((500, {}), (503, {}), (200, answer(every())))[0], "App Store Connect")
        for reply in ((200, b"<html>"), (200, []), (200, {"data": [1, {"attributes": 2}], "included": {}}),
                      (200, b"\xff\xfe")):
            with self.subTest(reply=reply), self.assertRaisesRegex(ValueError, "no profiles to sign with"):
                self.gather(reply)

    def test_the_app_record_must_be_this_app(self):
        def problem(status, body):
            self.answers = [(status, body)]
            return p.record_problem("123", "bearer-fixture")

        self.assertIsNone(problem(200, {"data": {"attributes": {"bundleId": p.APP}}}))
        self.assertIn("another app", problem(200, {"data": {"attributes": {"bundleId": "com.shin1ohno.yebisu"}}}))
        self.assertIn("no app record", problem(404, {}))
        # A key that may only upload cannot be asked; the upload itself will tell.
        self.assertIsNone(problem(403, {}))


if __name__ == "__main__":
    unittest.main()
