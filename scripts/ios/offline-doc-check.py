#!/usr/bin/env python3
"""Run the isolated offline document-space XCTest and check its receipts."""
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
_spec = importlib.util.spec_from_file_location("p9_check", Path(__file__).with_name("p9-check.py"))
p9 = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(p9)
IDS = ["default\0sp00000000000000000000000000000015", "default\0sp00000000000000000000000000000016"]


def offline(state):
    value = state.get("offline_doc")
    if not isinstance(value, dict):
        raise ValueError("missing offline_doc state")
    return value


def spaces(state):
    rows = offline(state).get("rows")
    if not isinstance(rows, dict):
        raise ValueError("missing projected rows")
    return [row for row in rows.get("spaces", []) if row.get("host") == "qa-alpha"]


def wire(state, host, terminal=None):
    receipts = offline(state).get("receipts")
    if not isinstance(receipts, list) or len(receipts) != 2:
        raise ValueError("missing host wire receipts")
    result = bytearray()
    target = terminal
    for terminal, data in receipts[host]:
        if target is None or terminal == target:
            result.extend(data)
    return bytes(result)


def validate(beta, before, away, reopened, received):
    for state in (before, away, reopened):
        rows = spaces(state)
        if [(r.get("id"), r.get("name"), r.get("tabs")) for r in rows] != list(zip(IDS, ["Build", "beta"], [2, 1])):
            raise ValueError("incorrect alpha document rows")
    if [r.get("detail") for r in spaces(away)] != ["Not connected", "Not connected"]:
        raise ValueError("alpha rows are not offline")
    if any(r.get("current") for r in spaces(away)):
        raise ValueError("hidden alpha remains current")
    if offline(away).get("selected_host") != "qa-beta" or offline(away).get("selected_kind") != ("Herdr1" if beta == "herdr1" else "Herdr2"):
        raise ValueError("wrong beta destination")
    for state in (before, reopened, received):
        if offline(state).get("selected_host") != "qa-alpha" or offline(state).get("surface_terminal") != "t30":
            raise ValueError("wrong alpha surface")
        if offline(state).get("selected_document") != IDS[1].split("\0")[1]:
            raise ValueError("wrong alpha document")
    marker = ("offline-doc-marker-" + beta).encode()
    alpha = wire(received, 0, "t30")[len(wire(reopened, 0, "t30")):]
    alpha_all = wire(received, 0)[len(wire(reopened, 0)):]
    beta_wire = wire(received, 1)[len(wire(reopened, 1)):]
    if alpha.count(marker) != 1 or alpha_all.count(marker) != 1 or marker in beta_wire:
        raise ValueError("wrong receiving terminal or duplicate marker")
    if beta == "herdr1":
        peers = [state.get("peer") for state in (reopened, received)]
        if any(
            not isinstance(peer, dict)
            or not isinstance(peer.get("inputs"), int)
            or isinstance(peer.get("inputs"), bool)
            or not isinstance(peer.get("keys"), list)
            or not isinstance(peer.get("pastes"), list)
            for peer in peers
        ):
            raise ValueError("invalid Herdr 1 peer state")
        if any(peers[0][key] != peers[1][key] for key in ("inputs", "keys", "pastes")):
            raise ValueError("Herdr 1 received input after reopening alpha")


def required_attachments(attachments, beta):
    for stage in ("before", "away", "received"):
        if not any(name.startswith(f"offline-doc-screen-{beta}-{stage}") for name in attachments):
            raise ValueError("required screenshot missing")
    snapshots = []
    for stage in ("before", "away", "reopened", "received"):
        name = f"offline-doc-{beta}-{stage}"
        matching = [path for key, path in attachments.items() if key.startswith(name)]
        if len(matching) != 1:
            raise ValueError(f"missing or duplicate attachment: {name}")
        snapshots.append(json.loads(matching[0].read_text()))
    return snapshots


def main():
    os.chdir(ROOT)
    directory = ROOT / "target/ios-offline-doc" / time.strftime("%Y%m%d-%H%M%S")
    directory.mkdir(parents=True)
    bundle = p9.run("bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu", "--features", "test-support", capture_output=True)
    device = subprocess.check_output(["bash", "-c", 'source scripts/ios/lib.sh; ios_sim_resolve "$HERDR_IOS_SIMULATOR"'], text=True).split()[0]
    p9.run("xcrun", "simctl", "install", device, bundle.stdout.strip().splitlines()[-1])
    p9.terminate(device)
    project = ROOT / "scripts/ios/smoke-qa"
    p9.run("xcodegen", "generate", "--spec", str(project / "project.yml"), "--project", str(project))
    p9.sim_ready.wait_for_destination(project / "SmokeOracle.xcodeproj", "SmokeOracle", device)
    result = directory / "result.xcresult"
    export = directory / "attachments"
    try:
        p9.run("xcodebuild", "test", "-project", str(project / "SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle", "-test-timeouts-enabled", "YES", "-only-testing:SmokeOracle/SmokeQA/testOfflineDocHerdr1()", "-only-testing:SmokeOracle/SmokeQA/testOfflineDocHerdr2()", "-destination", "id=" + device, "-derivedDataPath", str(ROOT / "target/ios-smoke/build"), "-resultBundlePath", str(result), "CODE_SIGNING_ALLOWED=NO")
    finally:
        p9.terminate(device)
        if result.is_dir():
            p9.run("xcrun", "xcresulttool", "export", "attachments", "--path", str(result), "--output-path", str(export))
    entries = json.loads((export / "manifest.json").read_text())
    attachments = {attachment["suggestedHumanReadableName"]: export / attachment["exportedFileName"] for test in entries for attachment in test["attachments"]}
    for beta in ("herdr1", "herdr2"):
        snapshots = required_attachments(attachments, beta)
        validate(beta, *snapshots)
    print("offline document Simulator receiving-system PASS", directory)


if __name__ == "__main__":
    main()
