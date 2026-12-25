"""Build, sign and upload the phone app for TestFlight (docs/testflight-phone.md).

    validate     check every input and find the profiles; writes nothing
    build        XcodeGen and an unsigned archive; never sees a secret
    materialize  write the .p12, the .p8 and the profiles into a private directory
    package      sign the four bundles from the inside out and make the IPA
    entitlements check each signed bundle and print what it may do, as Markdown
    upload       check again, then hand the IPA to altool

The keychain, the output of tools and the call of altool are those of the iPad
app (distribution.py). What differs is that the app holds two extensions and a
watch app, each with its own identifier, profile and entitlements. Run with
`python3 -I -B`.
"""
import argparse
import contextlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
import uuid
from xml.parsers.expat import ExpatError
import zipfile

ROOT = Path(__file__).resolve().parents[2]


def load_helper(filename):
    spec = importlib.util.spec_from_file_location("ios_" + filename, ROOT / "scripts/ios" / filename)
    helper = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(helper)
    return helper


common = load_helper("distribution.py")
profiles = load_helper("phone_profiles.py")
secrets_file = load_helper("testflight-secrets.py")

SCHEME = "YebisuPhone"
PRODUCT = f"{SCHEME}.app"
PLATFORMS = {"iphoneos": "iPhoneOS", "watchos": "WatchOS"}
VALIDATED = ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_KEY_P8", "PHONE_ASC_APP_ID", "APPLE_TEAM_ID",
             "IOS_P12_BASE64", "IOS_P12_PASSWORD")
# What materialize receives, beside the optional PHONE_PROFILES_BASE64.
MATERIALIZED = ("ASC_KEY_ID", "ASC_ISSUER_ID", "ASC_KEY_P8", "IOS_P12_BASE64")
DIRECTORY = "yebisu-testflight-phone"
# Program files of Apple's systems: 64-bit, 32-bit and several in one, either way round.
MACH_O = {bytes.fromhex(magic) for magic in
          ("cffaedfe", "feedfacf", "cefaedfe", "feedface", "cafebabe", "bebafeca", "cafebabf", "bfbafeca")}
NESTED = {".app", ".appex", ".dylib", ".framework", ".xpc"}


# Inputs.

def run_number(env):
    number = env.get("GITHUB_RUN_NUMBER", "")
    # Apple allows at most four digits in the first component of a build number.
    if not re.fullmatch(r"[1-9][0-9]{0,3}", number):
        raise ValueError("GITHUB_RUN_NUMBER must be 1..9999; migrate the build-number scheme before 10000")
    return number


def marketing_version():
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("TestFlight requires a numeric major.minor.patch Cargo version")
    return version


def private_files(env):
    """The .p12 and the .p8 as the iPad app checks them; its own profile is not needed here."""
    blobs = secrets_file.decode_files({**env, "IOS_PROFILE_BASE64": "eA=="})
    del blobs["app.mobileprovision"]
    return blobs


def validate(env):
    secrets_file.require(env, VALIDATED)
    if env.get("GITHUB_REF") != "refs/heads/main":
        raise ValueError("TestFlight runs only from refs/heads/main")
    if env["APPLE_TEAM_ID"] != profiles.TEAM:
        raise ValueError("APPLE_TEAM_ID must match yebisu's existing signing team")
    if not re.fullmatch(r"[A-Z0-9]+", env["ASC_KEY_ID"]):
        raise ValueError("ASC_KEY_ID must be an alphanumeric key identifier")
    try:
        uuid.UUID(env["ASC_ISSUER_ID"])
    except ValueError:
        raise ValueError("ASC_ISSUER_ID must be a UUID") from None
    if not re.fullmatch(r"[1-9][0-9]*", env["PHONE_ASC_APP_ID"]):
        raise ValueError("PHONE_ASC_APP_ID must be the numeric Apple ID of the phone app's record")
    run_number(env)
    marketing_version()
    private_files(env)
    try:
        bearer = profiles.token(env["ASC_KEY_ID"], env["ASC_ISSUER_ID"], env["ASC_KEY_P8"])
    except profiles.Refused as refusal:
        raise ValueError(str(refusal)) from None
    problem = profiles.record_problem(env["PHONE_ASC_APP_ID"], bearer)
    if problem:
        raise ValueError(problem)
    source, _ = profiles.gather(env, bearer)
    return source


def materialize(env):
    secrets_file.require(env, MATERIALIZED)
    if not env.get("RUNNER_TEMP"):
        raise ValueError("RUNNER_TEMP must name the job's temporary directory")
    blobs = private_files(env)
    source, found = profiles.gather(env)
    for identifier, contents in found.items():
        blobs.update({f"{identifier}.{number}.mobileprovision": content for number, content in enumerate(contents)})
    directory = Path(env["RUNNER_TEMP"]) / DIRECTORY
    # exist_ok=False also refuses a directory or symlink planted by the build.
    directory.mkdir(mode=0o700, exist_ok=False)
    for name, content in blobs.items():
        with (directory / name).open("xb") as stream:
            os.chmod(stream.name, 0o600)
            stream.write(content)
    return source


# The unsigned archive.

def archive_command(output, version, number):
    return ["xcodebuild", "-project", str(ROOT / f"phone/{SCHEME}.xcodeproj"), "-scheme", SCHEME,
            "-configuration", "Release", "-destination", "generic/platform=iOS",
            "-derivedDataPath", str(output / "derived"), "-archivePath", str(output / f"{SCHEME}.xcarchive"),
            "-quiet", "archive", "CODE_SIGNING_ALLOWED=NO", "APS_ENVIRONMENT=production",
            f"MARKETING_VERSION={version}", f"CURRENT_PROJECT_VERSION={number}"]


def archived_app(output):
    return output / f"{SCHEME}.xcarchive/Products/Applications" / PRODUCT


def build(output, env):
    version, number = marketing_version(), run_number(env)
    output.mkdir(parents=True, exist_ok=False)
    # Both print to this step's log; nothing they could reveal exists yet.
    subprocess.run(["xcodegen", "generate", "--spec", str(ROOT / "phone/project.yml")], check=True)
    subprocess.run(archive_command(output, version, number), check=True)
    app = archived_app(output)
    inspect(app, version, number)
    return app


def property_list(path):
    try:
        info = plistlib.loads(path.read_bytes())
    except (OSError, ValueError, plistlib.InvalidFileException, ExpatError):
        raise ValueError(f"{path.parent.name} has no readable Info.plist") from None
    if not isinstance(info, dict):
        raise ValueError(f"{path.parent.name} has no readable Info.plist")
    return info


def inspect_bundle(folder, bundle, version, number):
    """Refuse what App Store Connect refuses, and anything that is not the bundle of this table."""
    info = property_list(folder / "Info.plist")
    expected = {"CFBundleIdentifier": bundle.identifier, "CFBundleShortVersionString": version,
                "CFBundleVersion": number, "CFBundleSupportedPlatforms": [PLATFORMS[bundle.platform]],
                "DTPlatformName": bundle.platform}
    if bundle.platform == "watchos":
        expected.update(WKApplication=True, WKCompanionAppBundleIdentifier=profiles.APP)
    wrong = [key for key, value in expected.items() if info.get(key) != value]
    wrong += [key for key in common.SDK_KEYS if not isinstance(info.get(key), str) or not info[key]]
    if folder.suffix == ".app":
        # Without an icon the upload is refused.
        if not (folder / "Assets.car").is_file():
            wrong.append("Assets.car")
        icon = info.get("CFBundleIconName") or profiles.part(info, "CFBundleIcons", "CFBundlePrimaryIcon",
                                                            "CFBundleIconName")
        if icon != "AppIcon":
            wrong.append("CFBundleIconName")
    if wrong:
        raise ValueError(f"{bundle.identifier} is not as expected: {', '.join(dict.fromkeys(wrong))}")
    if not bundle.path:
        common.require_store_metadata(info)
    executable = info.get("CFBundleExecutable")
    if not isinstance(executable, str) or Path(executable).name != executable or not (folder / executable).is_file():
        raise ValueError(f"{bundle.identifier} has no program")
    return folder / executable


def inspect(app, version, number):
    """The four bundles and nothing else that runs, unsigned, all with one version."""
    if any(path.is_symlink() for path in (app, *app.rglob("*"))):
        raise ValueError("bundle symlinks need an explicit packaging policy")
    known = {app / bundle.path for bundle in profiles.BUNDLES}
    programs = {inspect_bundle(app / bundle.path, bundle, version, number) for bundle in profiles.BUNDLES}
    for path in app.rglob("*"):
        name = path.relative_to(app)
        if path.suffix in NESTED and path not in known:
            raise ValueError(f"nested code without a signing rule: {name}")
        if path.name in ("_CodeSignature", "embedded.mobileprovision"):
            raise ValueError(f"the archive is already signed: {name}")
        if path.is_file() and path not in programs:
            with path.open("rb") as stream:
                if stream.read(4) in MACH_O:
                    raise ValueError(f"a program without a signing rule: {name}")


# Signing.

def signing_choice(directory, helper):
    """Read the profiles; the result picks an identity and its profile for each bundle."""
    decoded = {}
    for bundle in profiles.BUNDLES:
        decoded[bundle.identifier] = kept = []
        reason = "there is no profile"
        # In the order materialize gave them: the one that lasts longest first.
        for path in sorted(directory.glob(f"{bundle.identifier}.[0-9]*.mobileprovision"),
                           key=lambda item: int(item.name.split(".")[-2])):
            try:
                profile = helper.decode(path)
                kept.append((path, profile, profiles.entitlements(profile, bundle)))
            except (ValueError, helper.ProfileError) as error:
                reason = str(error) if isinstance(error, ValueError) else "security could not decode the profile"
        if not kept:
            raise ValueError(f"{bundle.identifier}: {reason}")

    def choose(identities):
        chosen = {}
        for identity in helper.parse_identities(identities):
            chosen = {identifier: next(((path, signed) for path, profile, signed in kept
                                        if identity in helper.certificate_hashes(profile)), None)
                      for identifier, kept in decoded.items()}
            if all(chosen.values()):
                return identity, chosen
        lacking = [identifier for identifier, item in chosen.items() if item is None]
        raise ValueError("no profile holds the certificate of IOS_P12_BASE64 for "
                         + (", ".join(lacking) or "any bundle"))

    return choose


def signed_entitlements(folder):
    try:
        result = common.run(["codesign", "-d", "--entitlements", "-", "--xml", str(folder)],
                            capture_output=True, timeout=120)
    except (OSError, subprocess.SubprocessError) as error:
        raise ValueError("cannot read signed app entitlements with codesign") from error
    return common.parse_signed_entitlements(result.stdout)


def check_signed(app):
    """What each bundle may do according to its signature: exactly what the table says."""
    seen = {}
    for bundle in profiles.BUNDLES:
        signed = signed_entitlements(app / bundle.path)
        expected = {"application-identifier": f"{profiles.TEAM}.{bundle.identifier}",
                    "com.apple.developer.team-identifier": profiles.TEAM, "get-task-allow": False, **bundle.declared}
        if signed.get("beta-reports-active") is True:
            expected["beta-reports-active"] = True
        differing = sorted(key for key in {*signed, *expected}
                           if type(signed.get(key)) is not type(expected.get(key)) or signed.get(key) != expected.get(key))
        if differing:
            raise ValueError(f"{bundle.identifier} is signed with other entitlements: {', '.join(differing)}")
        seen[bundle.identifier] = signed
    return seen


def package(app, output, directory, env):
    password = env.get("IOS_P12_PASSWORD")
    if not password:
        raise ValueError("IOS_P12_PASSWORD is required")
    app = app.resolve()
    inspect(app, marketing_version(), run_number(env))
    if output.exists() or output.is_symlink():
        raise ValueError("output already exists; choose a fresh IPA path")
    certificate = directory / "distribution.p12"
    if not certificate.is_file():
        raise ValueError("the signing files are missing; materialize writes them")
    choose = signing_choice(directory, common.profile_helper())
    with tempfile.TemporaryDirectory(prefix="sign-", dir=directory) as temporary:
        work = Path(temporary)
        staged = work / "Payload" / PRODUCT
        shutil.copytree(app, staged)
        chosen = {}

        def identity_of(identities):
            identity, found = choose(identities)
            chosen.update(found)
            return identity

        with common.signing_keychain(work, certificate, password, identity_of) as signer:
            for number, bundle in enumerate(profiles.BUNDLES):
                path, signed = chosen[bundle.identifier]
                folder = staged / bundle.path
                shutil.copyfile(path, folder / "embedded.mobileprovision")
                rights = work / f"entitlements-{number}.plist"
                rights.write_bytes(plistlib.dumps(signed))
                signer.sign(folder, rights)
            common.shown(["codesign", "--verify", "--strict", "--deep", str(staged)], signer.secrets)
            check_signed(staged)
            archive = work / "signed.ipa"
            common.shown(["ditto", "-c", "-k", "--keepParent", str(staged.parent), str(archive)], signer.secrets)
            archive.chmod(0o600)
        # Published only after the keychain is gone; a link never overwrites.
        os.link(archive, output)


@contextlib.contextmanager
def unpacked(ipa):
    """The app of an IPA, in a private directory for as long as it is looked at."""
    if not ipa.is_file():
        raise ValueError("IPA is missing")
    with tempfile.TemporaryDirectory(prefix="yebisu-phone-ipa-") as temporary:
        work = Path(temporary)
        with zipfile.ZipFile(ipa) as archive:
            for item in archive.infolist():
                path = Path(item.filename)
                if path.is_absolute() or ".." in path.parts or "\\" in item.filename:
                    raise ValueError("IPA contains an unsafe member path")
            archive.extractall(work)
        if [item.name for item in work.iterdir()] != ["Payload"] or \
                [item.name for item in (work / "Payload").iterdir()] != [PRODUCT]:
            raise ValueError(f"IPA must contain Payload/{PRODUCT} and nothing else")
        yield work / "Payload" / PRODUCT


def entitlements_summary(ipa):
    with unpacked(ipa) as app:
        seen = check_signed(app)
    return "".join(common.entitlements_table(signed).replace("## Signed app entitlements", f"## {identifier}")
                   for identifier, signed in seen.items())


def upload(ipa, directory, env):
    with unpacked(ipa) as app:
        check_signed(app)
    key_file = directory / "AuthKey.p8"
    if not key_file.is_file():
        raise ValueError("the upload key is missing; materialize writes it")
    command = common.upload_command(ipa, None, key_file, env.get("ASC_KEY_ID", ""), env.get("ASC_ISSUER_ID", ""),
                                    env.get("PHONE_ASC_APP_ID", ""))
    hidden = common.secret_values(key_file.read_text(errors="replace"), env.get("PHONE_ASC_APP_ID"))
    common.shown(command, hidden, view=common.altool_view)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    stages = parser.add_subparsers(dest="stage", required=True)
    stages.add_parser("validate")
    stages.add_parser("materialize")
    builder = stages.add_parser("build")
    builder.add_argument("--output", type=Path, required=True)
    packer = stages.add_parser("package")
    packer.add_argument("--app", type=Path, required=True)
    for stage in (packer, stages.add_parser("entitlements"), stages.add_parser("upload")):
        stage.add_argument("--ipa", type=Path, required=True)
    args = parser.parse_args(argv)
    env = os.environ
    directory = Path(env.get("RUNNER_TEMP", "")) / DIRECTORY
    start = time.monotonic()
    try:
        if args.stage == "validate":
            print(f"TestFlight inputs validated; profiles from {validate(env)}; no files written")
        elif args.stage == "materialize":
            print(f"TestFlight private files written; profiles from {materialize(env)}")
        elif args.stage == "build":
            print(build(args.output, env))
        elif args.stage == "package":
            package(args.app, args.ipa, directory, env)
            print("IPA packaged; App Store acceptance and delivery remain unverified")
        elif args.stage == "entitlements":
            print(entitlements_summary(args.ipa), end="")
        else:
            upload(args.ipa, directory, env)
            print("Upload accepted by tool; processing, group delivery and device update are pending")
    except subprocess.CalledProcessError as error:
        # Its arguments may contain a password; its redacted output was shown.
        print(f"error: a tool failed with exit status {error.returncode}; its output is above", file=sys.stderr)
        return 1
    except ValueError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    except (OSError, shutil.Error, plistlib.InvalidFileException, zipfile.BadZipFile) as error:
        print(f"error: {args.stage} failed: {type(error).__name__}", file=sys.stderr)
        return 1
    finally:
        print(json.dumps({"stage": args.stage, "elapsed_seconds": round(time.monotonic() - start, 3)}), file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
