#!/usr/bin/env python3
"""Put yebisu's icon into the asset catalogs of the phone app and the watch app.

The artwork is made in assets/app-icon (see its README). iOS takes one 1024 px image per
appearance; watchOS takes the opaque one only and cuts it into a circle.

Usage: python3 -I phone/tools/app-icons.py          write the catalogs
       python3 -I phone/tools/app-icons.py --check  fail when they are out of date
"""
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[2]
ARTWORK = ROOT / "assets/app-icon"
INFO = {"author": "xcode", "version": 1}
CATALOGS = {
    "phone/App/Assets.xcassets": ("ios", ("light", "dark", "tinted")),
    "phone/Watch/Assets.xcassets": ("watchos", ("light",)),
}


def image(platform, appearance):
    entry = {"filename": f"AppIcon-{appearance}.png", "idiom": "universal",
             "platform": platform, "size": "1024x1024"}
    if appearance != "light":
        entry["appearances"] = [{"appearance": "luminosity", "value": appearance}]
    return entry


def text(value):
    return (json.dumps(value, indent=2, sort_keys=True) + "\n").encode()


def wanted():
    """Every file of the catalogs with its content."""
    files = {}
    for catalog, (platform, appearances) in CATALOGS.items():
        folder = ROOT / catalog
        files[folder / "Contents.json"] = text({"info": INFO})
        icons = folder / "AppIcon.appiconset"
        files[icons / "Contents.json"] = text(
            {"images": [image(platform, name) for name in appearances], "info": INFO})
        for name in appearances:
            files[icons / f"AppIcon-{name}.png"] = (ARTWORK / f"AppIcon-{name}.png").read_bytes()
    return files


def main():
    files = wanted()
    if "--check" in sys.argv[1:]:
        old = [path for path, content in files.items()
               if not path.is_file() or path.read_bytes() != content]
        for path in old:
            print(f"FAIL: {path.relative_to(ROOT)} is out of date; run phone/tools/app-icons.py")
        return 1 if old else 0
    for path, content in files.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
    return 0


if __name__ == "__main__":
    sys.exit(main())
