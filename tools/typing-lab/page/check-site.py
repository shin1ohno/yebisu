"""Refuses a site that is not whole or could not be published.

    check-site.py SITE_DIR
"""
import json
from pathlib import Path
import re
import sys

MIB = 1 << 20
site = Path(sys.argv[1])
problems = []

files = [path for path in site.rglob("*") if path.is_file()]
for path in files:
    if path.stat().st_size == 0:
        problems.append(f"{path.relative_to(site)} is empty")
    if path.stat().st_size > 32 * MIB:
        problems.append(f"{path.relative_to(site)} is over 32 MiB")
if sum(path.stat().st_size for path in files) > 60 * MIB:
    problems.append("the site is over 60 MiB")

wanted = {"LICENSES.txt", "css/page.css", "data/asks.json", "data/numbers.json", "data/sealed.json", "term/term.js", "term/term_bg.wasm"}
manifest = json.loads((site / "manifest.json").read_text())
wanted |= {manifest["script"], manifest["v86"]["path"], manifest["state"]["path"]}
for part in ("v86", "state"):
    if (site / manifest[part]["path"]).stat().st_size != manifest[part]["size"]:
        problems.append(f"manifest.json gives a wrong size for {part}")
sessions = json.loads((site / "sessions/index.json").read_text())["sessions"]
for session in sessions:
    wanted.add(session["file"])
    path = site / session["file"]
    if path.is_file() and path.stat().st_size != session["size"]:
        problems.append(f"sessions/index.json gives a wrong size for {session['file']}")
for script in (site / "js").glob("*.js"):
    for name in re.findall(r'^import .* from "(\.[^"]+)";', script.read_text(), re.MULTILINE):
        wanted.add(str((script.parent / name).resolve().relative_to(site.resolve())))
problems += [f"{name} is missing" for name in sorted(wanted) if not (site / name).is_file()]
json.loads((site / "data/numbers.json").read_text())
json.loads((site / "data/sealed.json").read_text())
json.loads((site / "data/asks.json").read_text())

if problems:
    sys.exit("the site is not whole:\n  " + "\n  ".join(problems))
