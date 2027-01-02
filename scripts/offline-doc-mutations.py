#!/usr/bin/env python3
"""Run isolated offline-document source mutants and require named assertion failures."""
from dataclasses import dataclass
from pathlib import Path
import os
import re
import signal
import subprocess
import time

ROOT = Path(__file__).resolve().parents[1]


@dataclass(frozen=True)
class Case:
    name: str
    path: str
    anchor: str
    replacement: str
    test: str
    assertion_file: str


def checked_replacement(source, anchor, replacement):
    count = source.count(anchor)
    if count != 1:
        raise ValueError(f"anchor must occur exactly once, found {count}: {anchor!r}")
    return source.replace(anchor, replacement, 1)


def verdict(result, test, assertion_file, mutant):
    output = result.stdout
    if "error: could not compile" in output or "error[E" in output:
        raise ValueError("compiler failure is not a test result:\n" + output)
    if not re.search(r"running 1 test\b", output):
        raise ValueError("the filter did not run exactly one test")
    if mutant:
        expected = {
            "offline_doc_refuses_wrong_kind": "wrong kind must be refused",
            "offline_doc_refuses_connected_old_boot": "stale connected row must be refused",
            "offline_doc_refuses_connected_old_generation": "stale connected row must be refused",
            "offline_doc_search_preserves_full_identity_and_rejects_stale_row": "stale search must be refused",
            "initial_selection_cancel_after_first_read": "retired selection advanced past the first stop check",
            "initial_selection_cancel_before_attach": "side effect after retirement",
            "initial_selection_failed_validation_preserves_unsent_intent": "unvalidated reader",
            "initial_selection_cancel_preserves_unsent_intent": "unvalidated reader",
        }.get(test, "row must be refused" if test in {
            "offline_doc_refuses_stale_generation", "offline_doc_refuses_connected_stale_row",
            "offline_doc_refuses_offline_agent", "offline_doc_refuses_sheet", "offline_doc_refuses_new_space",
            "offline_doc_refuses_busy_setup", "offline_doc_refuses_suspended",
        } else "assertion")
        if result.returncode == 0 or not re.search(rf"test .*{re.escape(test)} \.\.\. FAILED", output):
            raise ValueError("mutant survived or a different test failed")
        if "panicked at " + assertion_file not in output or expected not in output:
            raise ValueError("failure did not originate in the named assertion")
    elif result.returncode != 0 or not re.search(rf"test .*{re.escape(test)} \.\.\. ok", output):
        raise ValueError("clean baseline did not pass")


def descendants(pid):
    listing = subprocess.check_output(["ps", "-eo", "pid=,ppid="], text=True)
    relations = [tuple(map(int, line.split())) for line in listing.splitlines() if len(line.split()) == 2]
    found = {pid}
    while True:
        expanded = found | {child for child, parent in relations if parent in found}
        if expanded == found:
            return found
        found = expanded


def alive(pid):
    try:
        stat = Path(f"/proc/{pid}/stat")
        if stat.exists() and stat.read_text().split()[2] == "Z":
            return False
        os.kill(pid, 0)
        return True
    except (ProcessLookupError, FileNotFoundError):
        return False


def run_bounded(command, timeout=240):
    # Inherit the outer guarded.py process group so its disk stop reaches Cargo.
    process = subprocess.Popen(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        output, _ = process.communicate(timeout=timeout)
        return subprocess.CompletedProcess(command, process.returncode, stdout=output)
    except BaseException:
        try:
            victims = descendants(process.pid)
        except (OSError, subprocess.SubprocessError, ValueError):
            victims = {process.pid}
        for pid in victims:
            try:
                os.kill(pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
        deadline = time.monotonic() + 3
        while any(alive(pid) for pid in victims if pid != process.pid) and time.monotonic() < deadline:
            time.sleep(0.01)
        for pid in victims:
            if pid != process.pid and alive(pid):
                try:
                    os.kill(pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
        deadline = time.monotonic() + 3
        while any(alive(pid) for pid in victims if pid != process.pid) and time.monotonic() < deadline:
            time.sleep(0.01)
        if any(alive(pid) for pid in victims if pid != process.pid):
            raise RuntimeError("timed-out test left a running subprocess")
        try:
            process.communicate(timeout=3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.communicate(timeout=3)
        raise


def cargo(test):
    return run_bounded(["cargo", "test", "--locked", "-p", "yebisu", test])


def run_case(case, invoke=cargo, root=ROOT):
    path = root / case.path
    original = path.read_text()
    changed = checked_replacement(original, case.anchor, case.replacement)
    try:
        path.write_text(changed)
        result = invoke(case.test)
        verdict(result, case.test, case.assertion_file, True)
    finally:
        path.write_text(original)
    if path.read_text() != original:
        raise ValueError("source restoration failed")
    return result.stdout


SESSION = "crates/yebisu/src/shell/herdr2_frame/session.rs"
SIDEBAR = "crates/yebisu/src/shell/herdr2_frame/sidebar.rs"
SELECT = "crates/yebisu/src/core/start_selection.rs"
CORE = "crates/yebisu/src/core.rs"
DOCSYNC = "crates/yebisu/src/core/herdr_doc_sync.rs"
WORKER = "crates/yebisu/src/core/worker.rs"
VIEW = "crates/yebisu/src/core_view.rs"
QA = "crates/yebisu/src/offline_doc_qa.rs"
ROWS_TEST = "crates/yebisu/src/shell/herdr2_frame_tests/offline_doc_rows.rs"
SELECT_TEST = "crates/yebisu/src/core/initial_selection_tests.rs"
SYNC_TEST = "crates/yebisu/src/core/initial_selection_doc_sync_tests.rs"
QA_TEST = "crates/yebisu/src/offline_doc_qa_tests.rs"


def case(name, path, anchor, replacement, test, assertion_file):
    return Case(name, path, anchor, replacement, test, assertion_file)


FAKE_SPACE = 'crate::core::DocSpace { id: match &selection { InitialDocSelection::Space(id) => id.clone(), InitialDocSelection::Local => String::new() }, name: String::new(), auto_name: false, folder: String::new(), tabs: Vec::new(), busy: Vec::new() }'
FALLBACK = '.unwrap_or_else(|| crate::core::DocCatalog { state: DocRows::Readable(vec![' + FAKE_SPACE + ']), selected: None, local: vec![Vec::new()], version: 0 })'

APPLY = """    if !qa_active {
        super::start_selection::apply(
            initial_doc_selection,
            &name,
            focus.as_deref(),
            &mut doc,
            &mut workspace,
        )?;
    }
"""
ATTACH = "    let mut active = view.open(&backend, &mut workspace, size, column.latest())?;\n"
MOVE_SECTION = APPLY + """    #[cfg(test)]
    crate::core_mock::doc::startup_probe::pause(&host, "before-attach");
    if let Some(address) = focus
        && !qa_active
    {
        let doc = (&mut doc, doc_writer.as_ref());
        tab_commands::focus_first(&mut workspace, doc, &address, &available)?;
    }
    let size = screen::wide(view::first_size(&workspace, Size::new(80, 24)?, column))?;
    #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
    let size = {
        let mut initial = size;
        if let Some(saved) = resume_size {
            initial = saved;
        }
        initial
    };
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    writes_ready.store(true, Ordering::Release);
    // Attaching first drops what finished while no client was attached.
    workspace.keep = Keep::new(&host, &available);
    workspace.pictures = column.pictures.clone();
    let mut view = view::View::new(column);
    if column.first_size().is_some() || !view.drives() {
        // The view knows its size: a first attach at the old one would reflow
        // the terminal twice (herdr-app #1276).
        workspace.keep.attached();
    }
""" + ATTACH

CASES = [
    case("document rows", SESSION, "if let Some(doc) = &entry.doc {", "if let Some(doc) = &entry.doc && false {", "offline_doc_projection_preserves_document_rows", ROWS_TEST),
    case("fabricated local row", SESSION, "if !doc.local.is_empty() {", "if true {", "offline_doc_projection_preserves_document_rows", ROWS_TEST),
    case("missing local row", SESSION, "if !doc.local.is_empty() {", "if false {", "offline_doc_empty_unreadable_and_local_rules", ROWS_TEST),
    case("departure snapshot", "crates/yebisu/src/board.rs", "                previous.note_listed();\n", "", "offline_doc_snapshots_unnoted_drawable_catalog_on_departure", ROWS_TEST),
    case("cached activity", SESSION, "        state.forget(&entry.host, HerdrKind::Herdr2);\n        entry.spaces = listed_spaces(published.current, listed);", '        let (spaces, agents) = catalog_content(&entry.host, entry.generation, "", listed, &[], state);\n        entry.spaces = spaces;\n        entry.agents = agents;', "offline_doc_forgets_cached_agent_activity", ROWS_TEST),
    case("observe cached statuses", SESSION, "        state.forget(&entry.host, HerdrKind::Herdr2);", '        state.forget(&entry.host, HerdrKind::Herdr2);\n        let _ = catalog_content(&entry.host, entry.generation, "", listed, &[], state);', "offline_doc_forgets_cached_agent_activity", ROWS_TEST),
    case("retain cached agents", SESSION, "        state.forget(&entry.host, HerdrKind::Herdr2);", '        let (_, agents) = catalog_content(&entry.host, entry.generation, "", listed, &[], state);\n        state.forget(&entry.host, HerdrKind::Herdr2);\n        entry.agents = agents;', "offline_doc_forgets_cached_agent_activity", ROWS_TEST),
    case("offline receive order", SESSION, "        state.forget(&entry.host, HerdrKind::Herdr2);", "        let _ = state;", "offline_doc_forgets_cached_agent_activity", ROWS_TEST),
    case("hidden selected state", SIDEBAR, "                space.current &= entry.selected;", "                let _ = entry.selected;", "offline_doc_catalog_survives_destination_switch", ROWS_TEST),
    case("confirmed projection", SESSION, ".filter(|row| row.confirmed)", ".filter(|_| true)", "offline_doc_empty_unreadable_and_local_rules", ROWS_TEST),
    case("unknown document ID", SESSION, ".any(|space| space.id == identity)", ".any(|space| split_space_identity(&space.id).0 == name)", "offline_doc_refuses_unknown_document_id", ROWS_TEST),
    case("default without local tabs", SESSION, ".any(|space| space.id == identity)", ".any(|space| split_space_identity(&space.id).0 == name)", "offline_doc_refuses_default_without_local_tabs", ROWS_TEST),
    case("empty session", SESSION, 'if name.is_empty() || suffix.is_some_and', 'if false || suffix.is_some_and', "offline_doc_refuses_empty_session", ROWS_TEST),
    case("empty suffix", SESSION, "id.is_empty() || id.contains('\\0')", "false || id.contains('\\0')", "offline_doc_refuses_empty_document_id", ROWS_TEST),
    case("embedded NUL suffix", SESSION, "id.is_empty() || id.contains('\\0')", "id.is_empty() || false", "offline_doc_refuses_embedded_nul_document_id", ROWS_TEST),
    case("confirmed target", SESSION, ".find(|row| row.confirmed && row.name == name)", ".find(|row| row.name == name)", "offline_doc_resolver_uses_confirmed_cached_session", ROWS_TEST),
    case("named session suffix", SESSION, ".any(|space| space.id == identity)", ".any(|space| split_space_identity(&space.id).0 == name)", "offline_doc_refuses_suffix_on_named_session", ROWS_TEST),
    case("offline core mode", SIDEBAR, "            && view.core_mode\n            && !view.live.connected", "            && !view.live.connected", "offline_doc_refuses_wrong_kind", ROWS_TEST),
    case("offline state", SIDEBAR, "            && !view.live.connected\n            && view.link.generation", "            && view.link.generation", "offline_doc_refuses_connected_stale_row", ROWS_TEST),
    case("offline generation", SIDEBAR, "            && view.link.generation == generation\n        {", "        {", "offline_doc_refuses_stale_generation", ROWS_TEST),
    case("offline agent", SIDEBAR, "if let CoreRow::Space(identity) = &target", "if let Some(identity) = (match &target { CoreRow::Space(identity) | CoreRow::Agent(identity) => Some(identity) })", "offline_doc_refuses_offline_agent", ROWS_TEST),
    case("connected generation", SIDEBAR, "                    && view.link.generation == generation\n                    && crate::board::snapshot", "                    && crate::board::snapshot", "offline_doc_refuses_connected_old_generation", ROWS_TEST),
    case("connected boot", SIDEBAR, '                        == boot', '                        .starts_with("")', "offline_doc_refuses_connected_old_boot", ROWS_TEST),
    case("stale search generation", SIDEBAR, "            && view.link.generation == generation\n        {", "        {", "offline_doc_search_preserves_full_identity_and_rejects_stale_row", ROWS_TEST),
    case("sheet", SIDEBAR, "if self.input_modal() {", "if false {", "offline_doc_refuses_sheet", ROWS_TEST),
    case("new space", SIDEBAR, "if self.input_modal() {", "if false {", "offline_doc_refuses_new_space", ROWS_TEST),
    case("setup busy", VIEW, "if self.setup.busy {", "if false {", "offline_doc_refuses_busy_setup", ROWS_TEST),
    case("suspended", VIEW, "} else if self.terminal.reconnect.suspended {", "} else if false {", "offline_doc_refuses_suspended", ROWS_TEST),
    case("default session", SELECT, 'if name != "default"\n', "if false\n", "initial_selection_rejects_non_default", SELECT_TEST),
    case("focus conflict", SELECT, "|| focus.is_some()", "|| false", "initial_selection_rejects_focus_conflict", SELECT_TEST),
    case("empty document ID", SELECT, "|| matches!(&selection, InitialDocSelection::Space(id) if id.is_empty())", "|| false", "initial_selection_rejects_empty_id", SELECT_TEST),
    case("absent fresh document", SELECT, ".ok_or(crate::Error::CoreDocSelectionUnavailable)?", FALLBACK, "initial_selection_rejects_absent_document", SELECT_TEST),
    case("first-read timeout", SELECT, ".ok_or(crate::Error::CoreDocSelectionUnavailable)?", FALLBACK, "initial_selection_first_read_timeout_fails_closed", SELECT_TEST),
    case("unavailable fresh document", SELECT, ".ok_or(crate::Error::CoreDocSelectionUnavailable)?", FALLBACK, "initial_selection_rejects_unavailable_document", SELECT_TEST),
    case("unreadable fresh document", SELECT, "let DocRows::Readable(spaces) = catalog.state else {\n        return Err(crate::Error::CoreDocSelectionUnavailable);\n    };", "let spaces = match catalog.state { DocRows::Readable(spaces) => spaces, _ => vec![" + FAKE_SPACE + "] };", "initial_selection_rejects_unreadable_document", SELECT_TEST),
    case("fresh space membership", SELECT, "if !spaces.any(|space| space.id == id) {", "if false {", "initial_selection_rejects_missing_space", SELECT_TEST),
    case("deleted space without side effects", SELECT, "if !spaces.any(|space| space.id == id) {", "if false {", "initial_selection_deleted_space_has_no_wire_side_effects", SELECT_TEST),
    case("fresh local membership", SELECT, "if catalog.local.is_empty() {", "if false {", "initial_selection_rejects_missing_local", SELECT_TEST),
    case("apply selection", SELECT, "    doc.select(space, workspace);", "    let _ = space;", "initial_selection_space_selects_fresh_target", SELECT_TEST),
    case("first local surface selection", SELECT, "    doc.select(space, workspace);", "    let _ = space;", "initial_selection_local_restores_saved_tabs", SELECT_TEST),
    case("first surface selection", SELECT, "    doc.select(space, workspace);", "    let _ = space;", "offline_doc_reopens_second_space", ROWS_TEST),
    case("selection after attach", WORKER, MOVE_SECTION, MOVE_SECTION.replace(APPLY, "").replace(ATTACH, ATTACH + APPLY).replace("if let Some(address) = focus\n", "if let Some(address) = &focus\n").replace("doc, &address, &available", "doc, address, &available"), "offline_doc_reopens_second_space", ROWS_TEST),
    case("cancel after read", WORKER, '    crate::core_mock::doc::startup_probe::pause(&host, "after-read");\n    if stop.load(Ordering::Acquire) {\n        return Ok(());\n    }', '    crate::core_mock::doc::startup_probe::pause(&host, "after-read");', "initial_selection_cancel_after_first_read", SELECT_TEST),
    case("cancel before attach", WORKER, '    if stop.load(Ordering::Acquire) {\n        return Ok(());\n    }\n    writes_ready.store(true, Ordering::Release);', '    writes_ready.store(true, Ordering::Release);', "initial_selection_cancel_before_attach", SELECT_TEST),
    case("unsent write before failed validation", DOCSYNC, "if writes_ready.load(Ordering::Acquire) && !stopped() {", "if !stopped() {", "initial_selection_failed_validation_preserves_unsent_intent", SYNC_TEST),
    case("unsent write before cancellation", DOCSYNC, "if writes_ready.load(Ordering::Acquire) && !stopped() {", "if !stopped() {", "initial_selection_cancel_preserves_unsent_intent", SYNC_TEST),
    case("unsent removed before validation", DOCSYNC, "let mut unsent_taken = writes_ready.load(Ordering::Acquire);", "let mut unsent_taken = true;", "initial_selection_failed_validation_preserves_unsent_intent", SYNC_TEST),
    case("ended removal before validation", DOCSYNC, "                    if writes_ready.load(Ordering::Acquire) && !stopped() {\n                        if look.is_some() {\n                            reader.remove_ended(&stopped);\n", "                    if look.is_some() { reader.remove_ended(&stopped); }\n                    if writes_ready.load(Ordering::Acquire) && !stopped() {\n                        if look.is_some() {\n", "initial_selection_ended_removal_waits_for_validation", SYNC_TEST),
    case("successful unsent replay", DOCSYNC, "if !unsent_taken {", "if false {", "initial_selection_success_replays_unsent_once", SYNC_TEST),
    case("writes readiness initialization", CORE, "target.initial_doc_selection.is_none()", "true", "initial_selection_failed_validation_preserves_unsent_intent", SYNC_TEST),
    case("offline target space classification", SESSION, "Some(id) => Some(crate::core::InitialDocSelection::Space(id.to_owned())),", "Some(_id) => None,", "offline_doc_reopens_second_space", ROWS_TEST),
    case("retired dial disconnect", CORE, "if stopped.load(Ordering::Acquire) {\n                        backend.core().disconnect();", "if stopped.load(Ordering::Acquire) {", "initial_selection_retired_dial_disconnects", SYNC_TEST),
    case("wrong core disconnect", CORE, "                    {\n                        backend.core().disconnect();\n                        return Err(crate::Error::CoreChanged);", "                    {\n                        return Err(crate::Error::CoreChanged);", "initial_selection_wrong_core_disconnects", SYNC_TEST),
    case("expected core", CORE, ".is_some_and(|id| id != &backend.core().hello().core.id)", ".is_some_and(|_| false)", "initial_selection_rejects_wrong_core_without_attach", SELECT_TEST),
    *[case("fixture prerequisite " + name, QA, "simulator && support && core && qa && fixture && terminal && board", replacement, "offline_doc_fixture_requires_every_prerequisite", QA_TEST) for name, replacement in [
        ("simulator", "support && core && qa && fixture && terminal && board"), ("support", "simulator && core && qa && fixture && terminal && board"), ("core", "simulator && support && qa && fixture && terminal && board"), ("qa", "simulator && support && core && fixture && terminal && board"), ("fixture", "simulator && support && core && qa && terminal && board"), ("terminal", "simulator && support && core && qa && fixture && board"), ("board", "simulator && support && core && qa && fixture && terminal")]],
    case("unknown fixture host", QA, '        "qa-beta" => Some(1),\n        _ => None,', '        "qa-beta" => Some(1),\n        _ => Some(0),', "offline_doc_fixture_refuses_unknown_host", QA_TEST),
]


def main():
    def stop(signum, _frame):
        raise InterruptedError(f"mutation run interrupted by signal {signum}")
    signal.signal(signal.SIGTERM, stop)
    before = subprocess.check_output(["git", "diff", "--binary"], cwd=ROOT)
    snapshots = {case.path: (ROOT / case.path).read_bytes() for case in CASES}
    try:
        for case in CASES:
            checked_replacement((ROOT / case.path).read_text(), case.anchor, case.replacement)
        for case in CASES:
            verdict(cargo(case.test), case.test, case.assertion_file, False)
            print(f"BASELINE PASS {case.name}: {case.test}", flush=True)
        for case in CASES:
            output = run_case(case)
            lines = [line for line in output.splitlines() if (case.test in line and "FAILED" in line) or "panicked at " in line or "assertion" in line]
            print(f"MUTANT CAUGHT {case.name}: {case.test} ({case.assertion_file})", flush=True)
            for line in lines:
                print("  " + line, flush=True)
    finally:
        for path, original in snapshots.items():
            if (ROOT / path).read_bytes() != original:
                (ROOT / path).write_bytes(original)
    after = subprocess.check_output(["git", "diff", "--binary"], cwd=ROOT)
    if after != before:
        raise ValueError("worktree diff changed during mutations")
    print(f"PASS {len(CASES)} mutants; source restored and diff unchanged", flush=True)


if __name__ == "__main__":
    main()
