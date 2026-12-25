#!/usr/bin/env python3
"""Put the try-it page together in one folder, ready to publish.

    python3 web/recall/site.py NIGHT.bin ABOUT OUT_DIR

NIGHT.bin comes from `pack`, recall.wasm from build.py. ABOUT is the sentence
that says whose work the recording shows.
"""

from __future__ import annotations

import base64
import html
import json
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent


def main() -> None:
    night, about, out = Path(sys.argv[1]), sys.argv[2], Path(sys.argv[3])
    out.mkdir(parents=True, exist_ok=True)
    page = HERE / "page"
    for file in [*page.glob("*.js"), *page.glob("*.css")]:
        shutil.copy(file, out)
    text = (page / "index.html").read_text(encoding="utf-8")
    text = text.replace("<!--SECTIONS-->", (page / "sections.html").read_text(encoding="utf-8"))
    text = text.replace('id="about"></p>', f'id="about">{html.escape(about)}</p>')
    (out / "index.html").write_text(text, encoding="utf-8")
    shutil.copy(HERE / "target/page/recall.wasm", out)
    # Artifacts serve JSON as it is; an unknown kind of file only as a download.
    text = base64.b64encode(night.read_bytes()).decode("ascii")
    (out / "night.json").write_text(json.dumps({"night": text}), encoding="ascii")
    for file in sorted(out.iterdir()):
        print(f"{file.stat().st_size:>10}  {file.name}")


if __name__ == "__main__":
    main()
