"""An inert phone app, its profiles, and stand-ins for Apple's tools, for the offline phone tests.

The tools are programs found through PATH, as on the runner. They write down how they were called,
keep a signature as a file that names its entitlements, and refuse what the real ones would refuse:
an outer bundle signed before an inner one, or a certificate that a profile does not hold.
"""
from datetime import datetime, timedelta, timezone
import hashlib
import importlib.util
import json
from pathlib import Path
import plistlib
import sys

SPEC = importlib.util.spec_from_file_location("phone_distribution", Path(__file__).with_name("phone_distribution.py"))
d = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(d)
p = d.profiles

CERTIFICATE = b"fixture certificate, not DER"
IDENTITY = hashlib.sha1(CERTIFICATE).hexdigest().upper()
KEYCHAINS = ["/fixture/login keychain-db", "/fixture/other.keychain-db"]

TOOL = r'''
import hashlib, json, os, plistlib, sys, zipfile
from pathlib import Path
home = Path(os.environ["FIXTURE_HOME"])
name, args = Path(sys.argv[0]).name, sys.argv[1:]
with (home / "calls.jsonl").open("a") as log:
    log.write(json.dumps([name, *args]) + "\n")
state = json.loads((home / "state.json").read_text())
label = args[0] if name == "security" else name
if name == "codesign":
    label = "sign" if "--sign" in args else "verify" if "--verify" in args else "display"
if name == "security" and "-s" in args and args[0] == "list-keychains":
    label = "restore" if args[4:] == state["keychains"] else "register"
if state.get("failing") == label:
    # The output of xcodebuild goes straight to the log of a step that has no secret.
    if name != "xcodebuild":
        print("fixture failure of", label, *args, os.environ.get("IOS_P12_PASSWORD", ""), file=sys.stderr)
    sys.exit(7)
def bundle_id(folder):
    return plistlib.loads((folder / "Info.plist").read_bytes())["CFBundleIdentifier"]
if name == "security":
    if args[0] == "cms":
        content = Path(args[-1]).read_bytes()
        sys.stdout.buffer.write(content[content.index(b"<?xml"):content.index(b"</plist>") + 8])
    elif args[0] == "find-identity":
        for number, sha in enumerate(state["identities"], 1):
            print(f'  {number}) {sha} "Apple Distribution: Fixture"')
    elif label == "list-keychains":
        print(*(f'    "{path}"' for path in state["keychains"]), sep="\n")
elif name == "codesign":
    folder = Path(args[-1])
    signature = folder / "_CodeSignature/CodeResources"
    if label == "sign":
        for inner in folder.rglob("Info.plist"):
            if inner.parent != folder and not (inner.parent / "_CodeSignature/CodeResources").is_file():
                sys.exit("code object is not signed at all: " + str(inner.parent))
        profile = (folder / "embedded.mobileprovision").read_bytes()
        profile = plistlib.loads(profile[profile.index(b"<?xml"):profile.index(b"</plist>") + 8])
        held = [hashlib.sha1(item).hexdigest().upper() for item in profile["DeveloperCertificates"]]
        if args[args.index("--sign") + 1] not in held:
            sys.exit("the profile does not hold this certificate")
        signature.parent.mkdir()
        signature.write_bytes(Path(args[args.index("--entitlements") + 1]).read_bytes())
    elif label == "display":
        rights = plistlib.loads(signature.read_bytes())
        rights.update(state.get("altered", {}).get(bundle_id(folder), {}))
        sys.stdout.buffer.write(plistlib.dumps({key: value for key, value in rights.items() if value != "dropped"}))
    elif not signature.is_file():
        sys.exit("not signed")
elif name == "ditto":
    source = Path(args[-2])
    with zipfile.ZipFile(args[-1], "w") as archive:
        for path in sorted(source.rglob("*")):
            if path.is_file():
                archive.write(path, path.relative_to(source.parent))
elif name == "xcodebuild":
    import shutil
    settings = dict(word.split("=", 1) for word in args if "=" in word and not word.startswith("generic/"))
    app = Path(args[args.index("-archivePath") + 1]) / "Products/Applications/YebisuPhone.app"
    shutil.copytree(home / "product.app", app)
    for path in app.rglob("Info.plist"):
        info = plistlib.loads(path.read_bytes())
        info.update(CFBundleShortVersionString=settings["MARKETING_VERSION"],
                    CFBundleVersion=settings["CURRENT_PROJECT_VERSION"])
        path.write_bytes(plistlib.dumps(info))
elif name == "xcrun":
    print(json.dumps({"success-message": "No errors uploading", "leak": os.environ.get("ASC_KEY_ID")}))
'''


def tools(folder):
    folder.mkdir()
    for name in ("codesign", "ditto", "security", "xcodebuild", "xcodegen", "xcrun"):
        path = folder / name
        path.write_text(f"#!{sys.executable} -IB\n{TOOL}")
        path.chmod(0o755)
    return folder


def info(bundle, version, number):
    sdk = "27.2"
    values = {"CFBundleIdentifier": bundle.identifier, "CFBundleExecutable": bundle.identifier.rsplit(".", 1)[-1],
              "CFBundleShortVersionString": version, "CFBundleVersion": number,
              "CFBundleSupportedPlatforms": [d.PLATFORMS[bundle.platform]], "CFBundleIconName": "AppIcon",
              "BuildMachineOSBuild": "26B5091g", "DTCompiler": "com.apple.compilers.llvm.clang.1_0",
              "DTPlatformBuild": "24B8118", "DTPlatformName": bundle.platform, "DTPlatformVersion": sdk,
              "DTSDKBuild": "24B8118", "DTSDKName": bundle.platform + sdk, "DTXcode": "2720", "DTXcodeBuild": "27B52"}
    if bundle.platform == "watchos":
        values.update(WKApplication=True, WKCompanionAppBundleIdentifier=p.APP)
    if not bundle.path:
        values["UIRequiredDeviceCapabilities"] = ["arm64"]
    return values


def make_app(app, version="1.2.3", number="42"):
    for bundle in p.BUNDLES:
        folder = app / bundle.path
        folder.mkdir(parents=True, exist_ok=True)
        values = info(bundle, version, number)
        (folder / "Info.plist").write_bytes(plistlib.dumps(values))
        (folder / values["CFBundleExecutable"]).write_bytes(bytes.fromhex("cffaedfe") + b" inert")
        if folder.suffix == ".app":
            (folder / "Assets.car").write_bytes(b"fixture catalog, not compiled")
    return app


def profile(bundle, *, certificate=CERTIFICATE, days=300, without=(), **changes):
    """The bytes of a profile as Apple makes one: a property list inside a signed message."""
    rights = {"application-identifier": f"{p.TEAM}.{bundle.identifier}", "beta-reports-active": True,
              "com.apple.developer.team-identifier": p.TEAM, "get-task-allow": False,
              "keychain-access-groups": [f"{p.TEAM}.*", "com.apple.token"], **bundle.declared}
    rights.update(changes.pop("rights", {}))
    values = {"AppIDName": "fixture", "ApplicationIdentifierPrefix": [p.TEAM], "TeamIdentifier": [p.TEAM],
              "Platform": ["iOS", "xrOS", "visionOS"], "DeveloperCertificates": [certificate],
              "Entitlements": {key: value for key, value in rights.items() if key not in without},
              "ExpirationDate": (datetime.now(timezone.utc) + timedelta(days=days)).replace(tzinfo=None), **changes}
    return b"\x30\x82 signed " + plistlib.dumps(values) + b" signature"


def calls(home):
    path = home / "calls.jsonl"
    return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []
