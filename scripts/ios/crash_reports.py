"""Keep the crash reports written while a Simulator suite ran (issue #261).

A process that crashes inside the iOS Simulator, SpringBoard included, leaves its
report in the host's ~/Library/Logs/DiagnosticReports (the report's header says
"platform":7). The hosted runner discards that directory with the VM, so the
suite copies every report newer than its own start into the uploaded evidence.
A crash of the Mac's own unit tests (scripts/explain-mac-tests.py) leaves one too.
"""
import json
from pathlib import Path
import shutil

REPORTS = Path.home() / "Library" / "Logs" / "DiagnosticReports"


def copy_since(since, destination, source=REPORTS):
    """Copy each .ips report in source modified at or after `since` (epoch seconds)
    into destination and return the copied names. A missing source copies nothing;
    a report that vanishes or cannot be read is named in the result as skipped."""
    copied = []
    try:
        reports = sorted(source.glob("*.ips"))
    except OSError:
        return copied
    for report in reports:
        try:
            if report.stat().st_mtime < since:
                continue
            destination.mkdir(parents=True, exist_ok=True)
            shutil.copy2(report, destination / report.name)
            copied.append(report.name)
        except OSError as error:
            copied.append(f"{report.name} (skipped: {error.strerror or error})")
    return copied


def crashed_thread(report):
    """What a report (.ips: a line of JSON, then a JSON document) says of the crash: the
    exception, the messages of the system's libraries, and the thread that crashed with its
    frames. libtest names a thread after its test. A line that says why, if it cannot be read."""
    try:
        body = json.loads(report.read_text(errors="replace").split("\n", 1)[1])
        threads, images = body.get("threads", []), body.get("usedImages", [])
        crashed = next((thread for thread in threads if thread.get("triggered")), None)
        if crashed is None:
            crashed = threads[body["faultingThread"]]
        exception = body.get("exception", {})
        lines = [" ".join(str(exception[key]) for key in ("type", "signal", "subtype") if key in exception)]
        lines += [f"{library}: {text}" for library, texts in body.get("asi", {}).items() for text in texts]
        lines.append(f"thread {crashed.get('name') or crashed.get('queue') or crashed.get('id')}")
        for number, frame in enumerate(crashed.get("frames", [])):
            index = frame.get("imageIndex", -1)
            image = images[index].get("name", "?") if 0 <= index < len(images) else "?"
            place = f" ({frame['sourceFile']}:{frame.get('sourceLine', '?')})" if "sourceFile" in frame else ""
            symbol = f"{frame['symbol']} + {frame.get('symbolLocation', 0)}" if "symbol" in frame else hex(frame.get("imageOffset", 0))
            lines.append(f"{number:3} {image} {symbol}{place}")
        return lines
    except (OSError, ValueError, LookupError, TypeError, AttributeError) as error:
        return [f"unreadable report: {type(error).__name__}: {error}"]
