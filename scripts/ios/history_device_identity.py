"""Source and Cargo artifact checks for the opt-in physical history build."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import subprocess
import sys
import tomllib
from urllib.parse import unquote, urlparse


def git(source, *args):
    return subprocess.check_output(
        ["git", "-C", str(source), *args], text=True, timeout=30
    ).strip()


def source_snapshot(source):
    """Bind the build to committed source, including untracked input rejection."""
    source = Path(source).resolve(strict=True)
    if git(source, "status", "--porcelain", "--untracked-files=all"):
        raise ValueError("source is dirty or contains untracked inputs")
    raw = subprocess.check_output(["git", "-C", str(source), "ls-files", "--stage", "-z"], timeout=30)
    entries = [item.split(b"\t", 1) for item in raw.split(b"\0") if item]
    paths = [Path(os.fsdecode(name)) for _, name in entries]
    inputs = {}
    for (metadata, _), path in zip(entries, paths, strict=True):
        mode, _, stage = metadata.split(b" ")
        target = source / path
        if (mode not in (b"100644", b"100755") or stage != b"0" or "\n" in str(path)
                or target.is_symlink() or not target.is_file()):
            raise ValueError(f"unsupported tracked source: {path}")
        inputs[str(path)] = hashlib.sha256(target.read_bytes()).hexdigest()
    hashes = subprocess.check_output(
        ["git", "-C", str(source), "hash-object", "--stdin-paths"],
        input="".join(f"{path}\n" for path in paths).encode(), timeout=120,
    ).splitlines()
    if len(hashes) != len(entries) or any(
            actual != metadata.split(b" ")[1]
            for actual, (metadata, _) in zip(hashes, entries, strict=True)):
        raise ValueError("source content differs from the git index")
    return {"source": str(source), "head": git(source, "rev-parse", "HEAD"), "inputs": inputs}


def check_source(snapshot):
    if source_snapshot(snapshot["source"]) != snapshot:
        raise ValueError("source changed during build")


def fork_revision(source):
    """Require the manifest and locked core client to resolve to the same fork."""
    source = Path(source)
    with (source / "Cargo.toml").open("rb") as stream:
        manifest = tomllib.load(stream)
    with (source / "Cargo.lock").open("rb") as stream:
        lock = tomllib.load(stream)
    dependency = manifest["workspace"]["dependencies"]["sheprd-core-client"]
    url, revision = dependency["git"], dependency["rev"]
    expected = f"git+{url}?rev={revision}#{revision}"
    packages = [item for item in lock["package"] if item["name"] == "sheprd-core-client"]
    if len(packages) != 1 or packages[0].get("source") != expected:
        raise ValueError("core client manifest and lock resolution differ")
    return revision


def begin_build(source):
    """Capture source and locked fork before the actual release Cargo process."""
    snapshot = source_snapshot(source)
    revision = fork_revision(source)
    check_source(snapshot)
    return {"source_snapshot": snapshot, "app_sha": snapshot["head"],
            "fork_revision": revision, "target": "aarch64-apple-ios"}


def finish_build(binding, messages, selected):
    """Recheck the build source and bind the exact compiler-reported executable."""
    snapshot = binding["source_snapshot"]
    check_source(snapshot)
    if (binding["app_sha"] != snapshot["head"]
            or binding["fork_revision"] != fork_revision(snapshot["source"])
            or binding["target"] != "aarch64-apple-ios"):
        raise ValueError("build binding changed")
    artifact = select_artifact(messages, snapshot["source"], selected)
    check_source(snapshot)
    return {**binding, **artifact}


def select_artifact(lines, source, selected):
    """Select the actual yebisu compiler artifact, not a caller-supplied binary."""
    source = Path(source).resolve(strict=True)
    selected = Path(selected).resolve(strict=True)
    candidates = []
    for line in lines:
        if not line.startswith("{"):
            continue
        message = json.loads(line)
        target = message.get("target", {})
        if (message.get("reason") == "compiler-artifact"
                and message.get("executable") and target.get("name") == "yebisu"
                and "bin" in target.get("kind", [])):
            candidates.append(message)
    if len(candidates) != 1:
        raise ValueError("expected exactly one yebisu executable artifact")
    item = candidates[0]
    package = item.get("package_id", "").split("#", 1)[0]
    if not package.startswith("path+file:"):
        raise ValueError("foreign package identity")
    package_path = Path(unquote(urlparse(package[5:]).path)).resolve()
    if (package_path != source / "crates/yebisu"
            or Path(item["manifest_path"]).resolve() != source / "crates/yebisu/Cargo.toml"
            or Path(item["target"]["src_path"]).resolve() != source / "crates/yebisu/src/main.rs"):
        raise ValueError("foreign source identity")
    executable = Path(item["executable"]).resolve(strict=True)
    if (executable != selected or len(executable.parts) < 3
            or executable.parts[-3:-1] != ("aarch64-apple-ios", "release")):
        raise ValueError("selected executable is not the release device artifact")
    if item.get("profile", {}).get("test") is not False:
        raise ValueError("test or unknown build profile")
    digest = hashlib.sha256()
    with executable.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return {"artifact": item, "executable": str(executable), "sha256": digest.hexdigest()}


def verify_runtime(binding, installed, runtime):
    """Join runtime claims to the selected build and installation receipts."""
    for field in ("app_sha", "fork_revision", "bundle_id"):
        value = binding.get(field)
        if not isinstance(value, str) or not value:
            raise ValueError(f"build receipt missing {field}")
        if installed.get(field) != value or runtime.get(field) != value:
            raise ValueError(f"installed/runtime {field} mismatch")
    for field in ("executable_sha256", "macho_uuid"):
        value = binding.get(field)
        if not isinstance(value, str) or not value or installed.get(field) != value:
            raise ValueError(f"installed {field} mismatch")
    if runtime.get("target") != "aarch64-apple-ios":
        raise ValueError("runtime is not a physical device build")
    if binding["bundle_id"] != "com.shin1ohno.yebisu":
        raise ValueError("unexpected application bundle identifier")


def macho_uuid(executable):
    output = subprocess.check_output(
        ["xcrun", "dwarfdump", "--uuid", str(executable)], text=True, timeout=30
    )
    values = re.findall(r"UUID: ([0-9A-Fa-f-]{36}) \(([^)]+)\)", output)
    arm64 = [value.upper() for value, arch in values if arch == "arm64"]
    if len(arm64) != 1 or len(values) != 1:
        raise ValueError("expected one ARM64 Mach-O UUID")
    return arm64[0]


def stamp_plist(path, binding):
    """Stamp the actual bundle before signing, using captured build identity."""
    path = Path(path)
    with path.open("rb") as stream:
        data = plistlib.load(stream)
    if data.get("CFBundleIdentifier") != "com.shin1ohno.yebisu":
        raise ValueError("unexpected bundle identifier")
    data.update(YebisuHistoryGitSHA=binding["app_sha"],
                YebisuHistoryForkRevision=binding["fork_revision"],
                YebisuHistoryBuildTarget=binding["target"])
    with path.open("wb") as stream:
        plistlib.dump(data, stream)


def write_new(path, value):
    with Path(path).open("x", encoding="utf-8") as stream:
        json.dump(value, stream, sort_keys=True, indent=2)
        stream.write("\n")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", choices=("init", "artifact", "signed"))
    parser.add_argument("--directory", type=Path, required=True)
    parser.add_argument("--source", type=Path)
    parser.add_argument("--messages", type=Path)
    parser.add_argument("--executable", type=Path)
    parser.add_argument("--app", type=Path)
    args = parser.parse_args(argv)
    directory = args.directory.resolve(strict=True)
    if not directory.is_dir() or args.directory.is_symlink():
        raise ValueError("build receipt directory must be an existing directory")
    if args.phase == "init":
        if args.source is None:
            raise ValueError("source is required")
        write_new(directory / "build-start.json", begin_build(args.source))
    elif args.phase == "artifact":
        if args.messages is None or args.executable is None or args.app is None:
            raise ValueError("Cargo messages, executable and app are required")
        binding = json.loads((directory / "build-start.json").read_text())
        with args.messages.open(encoding="utf-8") as stream:
            result = finish_build(binding, stream, args.executable)
        copied = args.app / "yebisu"
        if hashlib.sha256(copied.read_bytes()).hexdigest() != result["sha256"]:
            raise ValueError("bundle executable differs from Cargo artifact")
        result.update(macho_uuid=macho_uuid(copied), bundle_id="com.shin1ohno.yebisu",
                      app=str(args.app.resolve(strict=True)))
        stamp_plist(args.app / "Info.plist", result)
        write_new(directory / "build-artifact.json", result)
    else:
        if args.app is None:
            raise ValueError("signed app is required")
        binding = json.loads((directory / "build-artifact.json").read_text())
        app = args.app.resolve(strict=True)
        if str(app) != binding["app"]:
            raise ValueError("signed app differs from compiled bundle")
        check_source(binding["source_snapshot"])
        with (app / "Info.plist").open("rb") as stream:
            data = plistlib.load(stream)
        for key, expected in (("CFBundleIdentifier", binding["bundle_id"]),
                              ("YebisuHistoryGitSHA", binding["app_sha"]),
                              ("YebisuHistoryForkRevision", binding["fork_revision"]),
                              ("YebisuHistoryBuildTarget", binding["target"])):
            if data.get(key) != expected:
                raise ValueError(f"signed bundle metadata differs: {key}")
        executable = app / "yebisu"
        if macho_uuid(executable) != binding["macho_uuid"]:
            raise ValueError("signed executable UUID differs")
        subprocess.run(["codesign", "--verify", "--strict", str(app)], check=True, timeout=60)
        check_source(binding["source_snapshot"])
        write_new(directory / "build-signed.json", {
            **binding, "executable_sha256": hashlib.sha256(executable.read_bytes()).hexdigest(),
            "plist_sha256": hashlib.sha256((app / "Info.plist").read_bytes()).hexdigest(),
        })
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        print(f"error: {error}", file=sys.stderr)
        sys.exit(1)
