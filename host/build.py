#!/usr/bin/env python3
"""Packs host/yebisu_ask into one executable file: python3 host/build.py OUT (default target/yebisu-ask).

The same sources always give the same bytes, so two builds can be compared.
"""

import os
from pathlib import Path
import sys
import zipfile

HOST = Path(__file__).resolve().parent
MAIN = "import sys\nfrom yebisu_ask.__main__ import main\nsys.exit(main(sys.argv[1:]))\n"


def build(out):
    out.parent.mkdir(parents=True, exist_ok=True)
    with open(out, "wb") as raw:
        raw.write(b"#!/usr/bin/env python3\n")
        with zipfile.ZipFile(raw, "w", zipfile.ZIP_DEFLATED) as archive:
            files = {f"yebisu_ask/{p.name}": p.read_text(encoding="utf-8") for p in sorted((HOST / "yebisu_ask").glob("*.py"))}
            for name, text in {"__main__.py": MAIN, **files}.items():
                entry = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
                entry.external_attr, entry.compress_type = 0o644 << 16, zipfile.ZIP_DEFLATED
                archive.writestr(entry, text)
    os.chmod(out, 0o755)
    return out


if __name__ == "__main__":
    print(build(Path(sys.argv[1]) if len(sys.argv) > 1 else HOST.parent / "target" / "yebisu-ask"))
