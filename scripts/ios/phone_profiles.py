"""The App Store profiles of the phone app's four bundles, and what each must grant.

They come from the App Store Connect API when the stored key may read them, else
from the environment secret PHONE_PROFILES_BASE64: a JSON object from bundle
identifier to profile in base64. GitHub refuses a secret above 48 KB, and four
profiles are near that, so a value may also hold the profile compressed with xz.

    pack FILE...    print that JSON object for four downloaded .mobileprovision files

This only reads from Apple. It changes nothing in the owner's account, and no
message contains a key, a token, a profile or an answer of the API. Standard
library and `openssl`; run with `python3 -I -B`.
"""
import base64
import binascii
import importlib.util
import json
import lzma
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import time
from typing import NamedTuple
import urllib.error
import urllib.parse
import urllib.request
from xml.parsers.expat import ExpatError

ROOT = Path(__file__).resolve().parents[2]
TEAM = "AL9567565U"
APP = "com.shin1ohno.yebisu.phone"
GROUPS = "com.apple.security.application-groups"
TIME_SENSITIVE = "com.apple.developer.usernotifications.time-sensitive"
GROUP = {GROUPS: ["group.com.shin1ohno.yebisu.phone"]}


class Bundle(NamedTuple):
    """`path` is inside the app; `declared` are its entitlements in phone/project.yml, as released."""
    path: str
    identifier: str
    platform: str
    declared: dict


# From the inside out: a signature covers the signatures of the parts within.
BUNDLES = (
    Bundle("PlugIns/YebisuPhoneNotifications.appex", f"{APP}.notifications", "iphoneos", GROUP),
    Bundle("PlugIns/YebisuPhoneWidgets.appex", f"{APP}.widgets", "iphoneos", GROUP),
    Bundle("Watch/YebisuWatch.app", f"{APP}.watchkitapp", "watchos", {}),
    Bundle("", APP, "iphoneos", {"aps-environment": "production", TIME_SENSITIVE: True, **GROUP}),
)
SECRET = "PHONE_PROFILES_BASE64"
API = "https://api.appstoreconnect.apple.com/v1/"
XZ = b"\xfd7zXZ\x00"
PROFILE_LIMIT = 1 << 20
ANSWER_LIMIT = 32 << 20
PAGES = 10
ATTEMPTS = 3
PAUSE = 5


class Refused(Exception):
    """The API did not give what was asked for. The message is safe to print."""

    def __init__(self, message, status=None):
        super().__init__(message)
        self.status = status


def load_helper(filename):
    spec = importlib.util.spec_from_file_location("ios_" + filename, ROOT / "scripts/ios" / filename)
    helper = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(helper)
    return helper


HELPER = load_helper("profile.py")


# What a profile must grant, and what its bundle is signed with.

def grants(granted, wanted):
    if isinstance(wanted, list):
        return isinstance(granted, list) and all(item in granted for item in wanted)
    return type(granted) is type(wanted) and granted == wanted


def entitlements(profile, bundle):
    """What the bundle is signed with; a ValueError says why this profile does not allow it."""
    try:
        base = HELPER.entitlements(profile, bundle.identifier, TEAM)
    except HELPER.ProfileError as error:
        raise ValueError(str(error)) from None
    granted = profile["Entitlements"]
    if granted.get("application-identifier") != f"{TEAM}.{bundle.identifier}":
        raise ValueError("the profile is not for this exact identifier")
    if (base.get("get-task-allow") is not False or profile.get("ProvisionsAllDevices")
            or profile.get("ProvisionedDevices") is not None):
        raise ValueError("the profile is not for the App Store")
    missing = [key for key, value in bundle.declared.items() if not grants(granted.get(key), value)]
    if missing:
        raise ValueError("the profile does not grant " + ", ".join(missing))
    signed = {key: base[key] for key in ("application-identifier", "com.apple.developer.team-identifier",
                                         "get-task-allow")}
    # App Store Connect offers a build to TestFlight only with this one.
    if granted.get("beta-reports-active") is True:
        signed["beta-reports-active"] = True
    return {**signed, **bundle.declared}


def peek(content):
    """The property list inside a profile, without a look at Apple's signature.

    Good enough to fail early. Before signing, `security` decodes the profile.
    """
    start = content.find(b"<?xml")
    end = content.find(b"</plist>", start)
    if len(content) > PROFILE_LIMIT or start < 0 or end < 0:
        raise ValueError("not a provisioning profile")
    try:
        profile = plistlib.loads(content[start:end + len(b"</plist>")])
    except (plistlib.InvalidFileException, ValueError, ExpatError):
        raise ValueError("not a provisioning profile") from None
    if not isinstance(profile, dict):
        raise ValueError("not a provisioning profile")
    return profile


def usable(found):
    """The profiles that can sign, by identifier, and one reason for each bundle that has none."""
    good, reasons = {}, []
    for bundle in BUNDLES:
        kept, why = [], "there is no profile"
        for content in found.get(bundle.identifier, []):
            try:
                entitlements(peek(content), bundle)
                kept.append(content)
            except ValueError as error:
                why = str(error)
        if kept:
            good[bundle.identifier] = kept
        else:
            reasons.append(f"{bundle.identifier}: {why}")
    return good, reasons


# The App Store Connect API.

def base64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def raw_signature(der):
    """ES256 in a token is r and s, 32 bytes each; openssl writes a DER sequence of two integers."""
    values = []
    rest = der[2:] if len(der) >= 2 and der[0] == 0x30 and der[1] == len(der) - 2 else b""
    while rest:
        if len(rest) < 2 or rest[0] != 2 or len(rest) < 2 + rest[1]:
            break
        values.append(rest[2:2 + rest[1]].lstrip(b"\0"))
        rest = rest[2 + rest[1]:]
    if rest or len(values) != 2 or any(len(value) > 32 for value in values):
        raise Refused("openssl made no ES256 signature with ASC_KEY_P8")
    return b"".join(value.rjust(32, b"\0") for value in values)


def token(key_id, issuer, key_pem, now=None):
    """Signed by openssl, which reads the key from a pipe: no file ever holds it here."""
    now = int(time.time() if now is None else now)
    header = {"alg": "ES256", "kid": key_id, "typ": "JWT"}
    claims = {"iss": issuer, "iat": now, "exp": now + 600, "aud": "appstoreconnect-v1"}
    text = ".".join(base64url(json.dumps(part).encode()) for part in (header, claims))
    reader, writer = os.pipe()
    try:
        # A key is far smaller than a pipe's buffer, so this cannot wait.
        with os.fdopen(writer, "wb") as stream:
            stream.write(key_pem.encode()[:4096])
        result = subprocess.run(["openssl", "dgst", "-sha256", "-sign", f"/dev/fd/{reader}"],
                                input=text.encode(), pass_fds=(reader,), capture_output=True, timeout=60, check=False)
    except (OSError, subprocess.SubprocessError):
        raise Refused("openssl could not run") from None
    finally:
        os.close(reader)
    if result.returncode != 0:
        raise Refused("openssl cannot sign with ASC_KEY_P8")
    return f"{text}.{base64url(raw_signature(result.stdout))}"


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """The token is for one host only."""

    def redirect_request(self, *_args, **_kwargs):
        return None


def fetch(url, bearer):
    """One GET. A refusal names the status, never what the answer said."""
    if not url.startswith(API):
        raise Refused("App Store Connect named another host")
    request = urllib.request.Request(url, headers={"Authorization": f"Bearer {bearer}"})
    opener = urllib.request.build_opener(NoRedirect)
    for attempt in range(1, ATTEMPTS + 1):
        try:
            with opener.open(request, timeout=60) as response:
                content = response.read(ANSWER_LIMIT + 1)
            break
        except urllib.error.HTTPError as error:
            error.close()
            if error.code in (401, 403):
                raise Refused(f"App Store Connect does not let this API key read here (HTTP {error.code})",
                              error.code) from None
            if error.code < 500 or attempt == ATTEMPTS:
                raise Refused(f"App Store Connect answered HTTP {error.code}", error.code) from None
        except OSError:
            if attempt == ATTEMPTS:
                raise Refused("App Store Connect could not be reached") from None
        time.sleep(PAUSE)
    try:
        body = json.loads(content) if len(content) <= ANSWER_LIMIT else None
    except ValueError:
        body = None
    if not isinstance(body, dict):
        raise Refused("App Store Connect sent something unexpected")
    return body


def items(body, key):
    value = body.get(key)
    return [item for item in value if isinstance(item, dict)] if isinstance(value, list) else []


def part(item, *path):
    for name in path:
        item = item.get(name) if isinstance(item, dict) else None
    return item


def from_api(bearer):
    """Every active App Store profile of our bundles, the one that lasts longest first."""
    query = {"filter[profileType]": "IOS_APP_STORE", "filter[profileState]": "ACTIVE", "include": "bundleId",
             "fields[profiles]": "profileContent,expirationDate,bundleId", "fields[bundleIds]": "identifier",
             "limit": "200"}
    url = f"{API}profiles?{urllib.parse.urlencode(query)}"
    wanted = {bundle.identifier for bundle in BUNDLES}
    found = {}
    for _ in range(PAGES):
        body = fetch(url, bearer)
        names = {item.get("id"): part(item, "attributes", "identifier") for item in items(body, "included")}
        for item in items(body, "data"):
            identifier = names.get(part(item, "relationships", "bundleId", "data", "id"))
            text = part(item, "attributes", "profileContent")
            if identifier in wanted and isinstance(text, str):
                expiry = part(item, "attributes", "expirationDate")
                found.setdefault(identifier, []).append((expiry if isinstance(expiry, str) else "", text))
        url = part(body, "links", "next")
        if not isinstance(url, str):
            break
    return {identifier: [decode_value(text) for _, text in sorted(profiles, reverse=True)]
            for identifier, profiles in found.items()}


def record_problem(app_id, bearer):
    """What is wrong with PHONE_ASC_APP_ID, or None. An API that refuses to say is no problem here."""
    try:
        body = fetch(f"{API}apps/{app_id}?{urllib.parse.urlencode({'fields[apps]': 'bundleId'})}", bearer)
    except Refused as refusal:
        return "App Store Connect has no app record with PHONE_ASC_APP_ID" if refusal.status == 404 else None
    if part(body, "data", "attributes", "bundleId") != APP:
        return f"PHONE_ASC_APP_ID belongs to another app than {APP}"
    return None


# The secret.

def decode_value(text):
    try:
        content = base64.b64decode("".join(text.split()), validate=True)
        if content.startswith(XZ):
            unpacker = lzma.LZMADecompressor(format=lzma.FORMAT_XZ, memlimit=64 << 20)
            content = unpacker.decompress(content, max_length=PROFILE_LIMIT)
            if not unpacker.eof:
                raise ValueError
    except (ValueError, binascii.Error, lzma.LZMAError):
        raise ValueError("a profile is not valid base64") from None
    return content


def from_secret(text):
    try:
        values = json.loads(text)
    except ValueError:
        values = None
    if not isinstance(values, dict) or not all(isinstance(value, str) for value in values.values()):
        raise ValueError(f"{SECRET} must be a JSON object from bundle identifier to profile in base64")
    if set(values) != {bundle.identifier for bundle in BUNDLES}:
        raise ValueError(f"{SECRET} must name exactly the phone app's four bundle identifiers")
    return {identifier: [decode_value(value)] for identifier, value in values.items()}


def gather(env, bearer=None):
    """Where the profiles came from, and a list of them for each bundle identifier."""
    try:
        bearer = bearer or token(env["ASC_KEY_ID"], env["ASC_ISSUER_ID"], env["ASC_KEY_P8"])
        good, reasons = usable(from_api(bearer))
    except (Refused, ValueError) as error:
        good, reasons = {}, [str(error)]
    if len(good) == len(BUNDLES):
        return "App Store Connect", good
    if not env.get(SECRET):
        raise ValueError(f"no profiles to sign with (docs/testflight-phone.md): {'; '.join(reasons)}; "
                         f"and there is no secret {SECRET}")
    good, wrong = usable(from_secret(env[SECRET]))
    if wrong:
        raise ValueError(f"{SECRET}: {'; '.join(wrong)}; and from App Store Connect: {'; '.join(reasons)}")
    return SECRET, good


def pack(paths):
    """The secret's value for downloaded profiles, whatever the files are called."""
    values = {}
    for path in paths:
        content = path.read_bytes()
        pattern = part(peek(content), "Entitlements", "application-identifier")
        bundle = next((item for item in BUNDLES if pattern == f"{TEAM}.{item.identifier}"), None)
        if bundle is None:
            raise ValueError(f"{path.name} is for none of the phone app's bundles")
        if bundle.identifier in values:
            raise ValueError(f"{path.name} is a second profile for {bundle.identifier}")
        try:
            entitlements(peek(content), bundle)
        except ValueError as error:
            raise ValueError(f"{path.name}: {error}") from None
        values[bundle.identifier] = base64.b64encode(lzma.compress(content)).decode()
    missing = [bundle.identifier for bundle in BUNDLES if bundle.identifier not in values]
    if missing:
        raise ValueError("there is no profile for " + ", ".join(missing))
    return json.dumps(values, indent=1)


def main(argv=None):
    args = sys.argv[1:] if argv is None else argv
    if len(args) < 2 or args[0] != "pack":
        print("usage: phone_profiles.py pack FILE...", file=sys.stderr)
        return 2
    try:
        print(pack([Path(name) for name in args[1:]]))
    except (ValueError, OSError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
