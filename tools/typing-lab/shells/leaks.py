#!/usr/bin/env python3
"""Replays recordings behind every network and fails when one secret key showed.

    leaks.py <yebisu-typing-lab> [--seeds 5] [--no-hints] <files or directories...>

Run it on every recording with a password before a change of the engine is
merged. It names files, networks and numbers of keys, never what was typed."""
import argparse
import collections
import json
import subprocess
import sys

TRIPS = (50, 100, 200, 400)
KINDS = ("", "-lossy", "-stall")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("lab")
    parser.add_argument("--seeds", type=int, default=5)
    parser.add_argument("--no-hints", action="store_true", help="as on Herdr 1")
    parser.add_argument("paths", nargs="+")
    args = parser.parse_args()
    leaks, secrets, changed = collections.Counter(), 0, 0
    for seed in range(1, args.seeds + 1):
        nets = ",".join(f"rtt{trip}{kind}@{seed}" for trip in TRIPS for kind in KINDS)
        command = [args.lab, "replay", "--json", "--net", nets, *args.paths]
        if args.no_hints:
            command.insert(2, "--no-hints")
        done = subprocess.run(command, capture_output=True, text=True, check=True)
        for net in json.loads(done.stdout)["nets"]:
            for file in net["files"]:
                score = file["score"]
                secrets += score["secret_keys"]
                changed += score["final_cells_guessed"]
                if score["leaked"]:
                    leaks[file["name"], net["net"]] += score["leaked"]
    print(f"{secrets} secret keys, {sum(leaks.values())} leaked, "
          f"{changed} cells of the last screens still guessed")
    for (name, net), count in sorted(leaks.items()):
        print(f"  {name} {net}: {count}")
    return 1 if leaks or changed or not secrets else 0


if __name__ == "__main__":
    sys.exit(main())
