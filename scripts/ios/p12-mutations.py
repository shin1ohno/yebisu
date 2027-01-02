#!/usr/bin/env python3
"""Run real Rust source mutations, requiring the named regression to fail.

    p12-mutations.py [--shard K/N] [CASE ...]   every case, or only the named ones;
                                                with --shard, the K-th of N file-based shards
    p12-mutations.py --select CHANGED           the cases a diff selects, or "all"
    p12-mutations.py --shards CASE ...          the shard matrix for a pull request's selected cases
    p12-mutations.py --check-anchors            every anchor, without a build
    p12-mutations.py --list | --files           every case name | every file a case edits
    p12-mutations.py --verdict DIR [--head SHA] [--shards JSON] [--result RESULT] [CASE ...]
                                                every case (or the named ones) killed and
                                                restored exactly once across DIR/*/verdict.json;
                                                with --shards, one verdict from each shard of the
                                                matrix; with --result, the shard jobs succeeded

The named tests first run on the unmodified source (one build: every baseline
sees the same source). Each mutation is then built and run once, and the
restored files must equal the originals byte for byte. Last, every named test
runs again on the restored source (one more build) before verdict.json says
the case was restored and passes.
"""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

from named_test_files import defining_files, helper_files

ROOT = Path(__file__).resolve().parents[2]
SRC = ROOT / "crates/yebisu/src"
OUT = ROOT / "target/p12-mutations"
CASES = [
    ("core-frame-count", "qa_ax_peer.rs", "        self.inputs += 1;",
     "        self.inputs += 2;",
     "qa_ax::peer::tests::core_data_frames_count_once_and_preserve_paste_receipts"),
    ("M-F10-offset", "palette/field.rs", "Some(Bounds::new(bounds.origin, size(px(1.), px(20.))))",
     "Some(Bounds::new(point(px(0.), px(0.)), size(px(1.), px(20.))))",
     "palette::tests::field::composition_bounds_follow_the_painted_field_after_resize"),
    # Observable equivalent of sharing the field's query with terminal composition.
    ("M-F10-shared-buffer", "palette/controller.rs",
     "                    let query = field.read(cx).query().map(str::to_owned);",
     "                    let query = field.read(cx).query().map(str::to_owned);\n                    if let Some(text) = &query { this.terminal.input.composition.text = text.clone(); }",
     "palette::tests::field::native_insert_updates_results_without_keydown"),
    ("M-F7-height", "palette/view.rs", "            .debug_selector(move || format!(\"palette-row-{name}\"))\n            .min_h(px(metric::TOUCH))",
     "            .debug_selector(move || format!(\"palette-row-{name}\"))\n            .min_h(px(36.))",
     "palette::tests::view::disabled_row_stays_visible_and_explains_its_reason"),
    ("M-F8-palette", "palette/controller.rs", "                sidebar_forced: self.chrome_state().sidebar_forced,\n            },\n        )",
     "                sidebar_forced: self.chrome_state().sidebar_forced,\n            },\n        ).into_iter().map(|mut row| { row.available = true; row }).collect()",
     "native_menus::tests::palette_parity::menu_settings_palette_share_command_availability_on_both_hosts"),
    ("M-F11-owner", "palette/retirement.rs", "            && retiring.owner == self.palette_owner()\n", "",
     "palette::tests::retirement::retired_field_rejects_callbacks_until_owner_acknowledges"),
    ("M-F11-stale-ticket", "input_retirement.rs",
     "        self.retirement.pending.as_ref() == Some(ticket)\n"
     "            && ticket.owner == self.retirement_owner(ticket.local_palette())",
     "        let _ = ticket; true",
     "palette::tests::retirement::stale_ticket_is_rejected_by_native_retirement_callbacks"),
    ("M-F11-schedule", "palette/controller.rs", "                self.retire_palette_in_window(cx);\n                self.terminal.restore_keys = true;",
     "                self.retire_palette_in_window(cx);", "palette::tests::lifecycle::inactive_palette_defers_restore_until_the_terminal_is_ready"),
    ("availability", "actions.rs", "                available,", "                available: true,",
     "native_menus::tests::recognition_survives_capability_loss_but_preserves_policy_exclusions"),
    ("duplicate-dispatch", "native_menus.rs",
     "self.run_catalog_command(command, Some(action), focused, window, cx)\n",
     "{ self.run_catalog_command(command, Some(action), focused, window, cx)?; self.run_catalog_command(command, Some(action), focused, window, cx) }\n",
     "native_menus::tests::two_native_local_selections_each_execute_once_and_unknown_ids_refuse"),
    ("recognition-filter", "actions.rs", "            a.shortcuts.iter().any(|s| {",
     "            a.available && a.shortcuts.iter().any(|s| {",
     "native_menus::tests::unavailable_shortcut_adapter_consumes_press_repeat_release_without_wire"),
    # M1: Settings Keyboard and the OS menu share one effective availability.
    ("settings-availability", "settings_pages/keyboard.rs",
     "actions::presentation::command_rows(terminal, state, context)", "actions::catalog(terminal)",
     "native_menus::tests::menu_rows_match_settings_keyboard_labels_shortcuts_and_availability"),
    ("effective-mask", "actions.rs", "        if masked && row.available {", "        if false && row.available {",
     "native_menus::tests::terminal_priority_with_command_control_disables_menu_rows_and_rejects_selection"),
    # Review F1/F3: the key path Settings shows (Herdr prefix chords skip the priority mask), the
    # "Keyboard shortcuts" row's own mask and each focus condition alone.
    ("prefix-bypass", "actions.rs", "    !state.herdr_prefix && command_priority_masked(terminal, state)",
     "    command_priority_masked(terminal, state)",
     "settings_pages::keyboard::tests::herdr_prefix_chords_stay_available_under_priority_with_command_control"),
    ("help-row-mask", "settings_pages/keyboard.rs", "available: actions::catalog_context_available(terminal)\n            && !actions::command_priority_masked(terminal, state),",
     "available: actions::catalog_context_available(terminal)\n            && true,",
     "settings_pages::keyboard::tests::terminal_priority_over_command_control_marks_every_command_unavailable"),
    ("menu-focus", "native_menus.rs", "        let rows = catalog_rows_in_context(terminal, actions, focused, sidebar_forced)",
     "        let rows = catalog_rows_in_context(terminal, actions, true, sidebar_forced)",
     "native_menus::tests::menu_rows_match_settings_keyboard_labels_shortcuts_and_availability"),
    ("keys-focus", "actions.rs", "    mask_catalog(terminal, !focused || key_path_masked(terminal, state))",
     "    mask_catalog(terminal, key_path_masked(terminal, state))",
     "settings_pages::keyboard::tests::herdr_prefix_chords_stay_available_under_priority_with_command_control"),
    # D1 option A: each entry reaches a painted palette on both hosts.
    ("M-E0", "native_menus.rs", "self.toggle_palette_from(window, cx, crate::palette::Entry::Menu)",
     "Ok(())", "palette::tests::entry_points::native_menu_opens_visible_palette_on_both_hosts"),
    ("M-E1", "terminal_controls.rs", "        if app_palette_key\n", "        if app_palette_key && (self.actions.herdr_prefix || event.keystroke.key != \"p\")\n",
     "palette::tests::entry_points::ipad_command_shift_p_opens_visible_palette_on_both_hosts"),
    ("M-E2", "terminal_controls.rs", "        if app_palette_key\n", "        if app_palette_key && (!self.actions.herdr_prefix || event.keystroke.key != \"p\")\n",
     "palette::tests::entry_points::prefix_command_shift_p_opens_visible_palette_on_both_hosts"),
    ("M-E3-item", "shell/overflow_menu.rs", "                reconnect,\n                entry(OverflowItem::CommandPalette, true, NOT_CONNECTED),\n                entry(OverflowItem::Detach, online, NOT_CONNECTED),",
     "                reconnect,\n                entry(OverflowItem::Detach, online, NOT_CONNECTED),",
     "palette::tests::entry_points::overflow_opens_visible_palette_on_both_hosts"),
    ("M-E3-dispatch", "shell/overflow_menu.rs", "self.toggle_palette_from(window, cx, crate::palette::Entry::Overflow)",
     "Ok(())", "palette::tests::entry_points::overflow_opens_visible_palette_on_both_hosts"),
    ("M-E4", "shell/status_bar.rs", "this.toggle_palette_from(\n                                    window,\n                                    cx,\n                                    crate::palette::Entry::Status,\n                                )",
     "Ok::<(), crate::Error>(())", "palette::tests::entry_points::status_bar_path_opens_visible_palette_on_both_hosts"),
    ("M-E5", "terminal_controls.rs", "        if app_palette_key\n", "        if app_palette_key && (!self.actions.herdr_prefix || event.keystroke.key != \"/\")\n",
     "palette::tests::entry_points::command_slash_follows_owner_decision_on_both_hosts"),
    ("M-H2", "app.rs", ".children(self.render_palette(window, cx))",
     ".children((!self.terminal.core_mode).then(|| self.render_palette(window, cx)).flatten())",
     "palette::tests::entry_points::native_menu_opens_visible_palette_on_both_hosts"),
    ("M-H1", "app.rs", ".children(self.render_palette(window, cx))",
     ".children(self.terminal.core_mode.then(|| self.render_palette(window, cx)).flatten())",
     "palette::tests::entry_points::native_menu_opens_visible_palette_on_both_hosts"),
    ("M-STATE-paint", "palette/view.rs", "        let session = self.actions.palette.session.as_ref()?;",
     "        return None;\n        let session = self.actions.palette.session.as_ref()?;",
     "palette::tests::lifecycle::every_open_session_is_painted_or_retired"),
    ("M-STATE-owner", "palette/controller.rs", "        let invalid = session.owner != self.palette_owner()\n            || !self.terminal.open",
     "        let invalid = !self.terminal.open", "palette::tests::lifecycle::every_open_session_is_painted_or_retired"),
    ("M-STATE-modal", "palette/controller.rs", "            || self.input_modal()\n            || self.find.is_some()\n            || self.search_open()",
     "            || self.find.is_some()\n            || self.search_open()", "palette::tests::lifecycle::every_open_session_is_painted_or_retired"),
    ("M-CLOSE-session", "palette/controller.rs", "        self.actions.palette.retire();\n        self.terminal.input.fence();",
     "        self.terminal.input.fence();", "palette::tests::view::outside_and_close_button_retire_palette"),
    ("M-CLOSE-focus", "palette/controller.rs", "        self.terminal.restore_keys = true;\n        self.restore_terminal_keys(window, cx, \"palette-close\");",
     "        cx.notify();", "palette::tests::input::escape_restores_terminal_for_a_fresh_input"),
    ("M-F5-escape", "palette/controller.rs", "                    this.close_palette_for(window, cx, \"keyboard\");",
     "                    cx.notify();", "palette::tests::input::escape_restores_terminal_for_a_fresh_input"),
    ("M-F5-terminal-focus", "palette/controller.rs", "                    this.close_palette_for(window, cx, \"keyboard\");",
     "                    if this.terminal_focus.is_focused(window) { this.close_palette_for(window, cx, \"keyboard\"); }",
     "palette::tests::input::escape_restores_terminal_for_a_fresh_input"),
    ("M-F5-close-press", "palette/controller.rs",
     "        self.actions.palette.retire();\n        self.terminal.input.fence();\n        self.retirement.reason = Some(\"Text input paused · retiring palette keyboard\");",
     "        self.actions.palette.retire();\n        if !self.actions.consumed.contains(\"escape\") { self.terminal.input.fence(); self.retirement.reason = Some(\"Text input paused · retiring palette keyboard\"); }",
     "actions::tests::palette_escape_press_repeats_and_release_send_nothing"),
    ("M-F9-small", "palette/controller.rs", "            || width < 192.\n            || height < 252.;",
     ";", "palette::tests::lifecycle::unusable_viewport_retires_session"),
    ("M-F2-fold", "palette/model.rs", "            if usize::from(*number) + members.len() == 10 {",
     "            if false && usize::from(*number) + members.len() == 10 {", "palette::tests::model::browse_groups_and_missing_tabs"),
    ("M-F3-navigate", "palette/controller.rs", "Event::Navigate(backward) => this.navigate_palette(*backward, cx),",
     "Event::Navigate(_backward) => {},", "palette::tests::input::arrows_wrap_and_scroll_selection"),
    ("M-F1-changed", "palette/controller.rs", "                Event::Changed => {",
     "                Event::Changed => { return;", "palette::tests::field::native_insert_updates_results_without_keydown"),
    ("M-F4-duplicate", "palette/controller.rs", "            match self.run_command(command, cx) {",
     "            match { let _ = self.run_command(command, cx); self.run_command(command, cx) } {",
     "palette::tests::input::return_runs_local_command_once_and_closes"),
    ("M-F4-open", "palette/controller.rs", "                        self.close_palette_for(window, cx, \"command\");",
     "                        cx.notify();", "palette::tests::input::return_runs_local_command_once_and_closes"),
    ("M-F6-outside", "palette/view.rs", "                        this.close_palette_for(window, cx, \"outside\");",
     "                        cx.notify();", "palette::tests::view::outside_and_close_button_retire_palette"),
    ("M-F6-inside", "palette/view.rs", "            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())\n",
     "", "palette::tests::view::outside_and_close_button_retire_palette"),
    ("M-F9-height", "palette/view.rs", "        let max_height = (usable_height - 32.).min(780.);",
     "        let max_height = 780.;", "palette::tests::view::palette_controls_remain_inside_usable_viewport"),
    # The removed inline palette list reserved 200 px (base action_view.rs:72).
    ("M-F9-inline", "terminal_view.rs",
     "            .child(\n                div()\n                    .id(\"terminal-input\")",
     "            .when(self.actions.palette.is_open(), |view| view.child(div().h(gpui::px(200.))))\n            .child(\n                div()\n                    .id(\"terminal-input\")",
     "palette::tests::view::overlay_preserves_terminal_geometry_and_publishes_paint"),
    ("M-F12-count", "palette/model.rs", "    let total = commands.clone().count();",
     "    let total = commands.clone().filter(|row| row.available).count();",
     "palette::tests::model::available_total_uses_unfiltered_catalog"),
    ("M-F12-settings-close", "palette/view.rs",
     "                                this.retire_palette_in_window(cx);\n                                this.actions.palette.last_close = Some(\"settings\");",
     "                                this.actions.palette.last_close = Some(\"settings\");",
     "palette::tests::input::settings_footer_transfers_focus_to_input_page"),
    ("M-F1-rank", "palette/model.rs", "std::cmp::Reverse(*score)", "*score",
     "palette::tests::model::rank_matches_like_a"),
    ("M-F2-search", "palette/model.rs", "            if row.info.command == Command::Palette {",
     "            if row.info.command == Command::Palette || matches!(row.unavailable_reason.as_ref(), Some(UnavailableReason::MissingTab { .. })) {",
     "palette::tests::model::browse_groups_and_missing_tabs"),
    ("M-F3-scroll", "palette/controller.rs", "                session.scroll.scroll_to_item(index);",
     "                let _ = index;", "palette::tests::input::arrows_wrap_and_scroll_selection"),
    ("M-F7-reason", "palette/view.rs", "                    .children(row.reason.as_ref().map(|reason| {",
     "                    .children(row.reason.as_ref().filter(|_| false).map(|reason| {",
     "palette::tests::view::disabled_row_stays_visible_and_explains_its_reason"),
    ("M-F7-prefix", "palette/view.rs",
     "        let shortcuts = actions::presentation::shortcut_labels(&self.terminal, &self.actions, row);",
     "        let shortcuts = vec![String::from(\"ctrl+b c\")];",
     "palette::tests::view::palette_paints_loaded_host_shortcut_on_both_hosts"),
    ("M-F10-return", "palette/field.rs", "        } else if key == \"enter\" && self.input.marked.is_none() {",
     "        } else if key == \"enter\" {", "palette::tests::input::marked_keys_do_not_activate_or_leak"),
    # SH1-157 L6 (plan v2 7.11, S-10): Host / Space picks compare the shown
    # host and space with the current ones.
    ("menu-scope-host-space", "shell/host_menus.rs",
     "        && shown.host == current.host\n        && (shown.space.is_none() || shown.space == current.space)\n",
     "        && true\n        && true\n",
     "shell::host_menus::tests::scope::host_menu_item_refused_after_host_switch"),
    # SH1-420 (option A1): a frame pending on a live connection keeps the
    # native text input, never over a fence, and only while one is pending.
    ("M-SH1-420-off", "input.rs",
     "        let hold = crate::terminal_input::frame_pending(&self.terminal.live)\n",
     "        let hold = false && crate::terminal_input::frame_pending(&self.terminal.live)\n",
     "input::hold_tests::a_boot_mismatch_keeps_native_text_input_on_a_live_connection"),
    ("M-SH1-420-fence", "input.rs",
     "        let hold = crate::terminal_input::frame_pending(&self.terminal.live)\n"
     "            && !self.terminal.input.requires_gesture()\n",
     "        let hold = crate::terminal_input::frame_pending(&self.terminal.live)\n",
     "input::hold_tests::a_composition_cut_by_the_gap_fences_and_releases_as_before"),
    ("M-SH1-420-scope", "terminal_input.rs",
     "pub(crate) fn frame_pending(live: &Live) -> bool {\n"
     "    live.connected\n"
     "        && live.version_mismatch.get().is_none()\n"
     "        && live\n"
     "            .snapshot\n"
     "            .as_ref()\n"
     "            .is_some_and(|snapshot| snapshot.focused_pane_id.is_some())\n"
     "        && match (live.snapshot.as_ref(), live.surface.as_ref()) {\n"
     "            (Some(snapshot), Some(surface)) => !crate::live::coherent(snapshot, surface),\n"
     "            _ => true,\n"
     "        }\n"
     "}\n",
     "pub(crate) fn frame_pending(live: &Live) -> bool {\n    live.connected\n}\n",
     "input::hold_tests::herdr2_with_no_tabs_releases_native_input"),
]

EXTRA_EDITS = {
    "M-F5-close-press": [
        # The press that closed the palette is also kept for a text view that delivers it anew.
        ("palette/controller.rs",
         "                    if key == \"escape\" {\n                        this.keep_closing_press(key, window);\n                    }\n", ""),
        ("terminal_controls.rs",
         "        if event.is_held && self.actions.consumed.contains(&event.keystroke.key) {",
         "        if event.is_held && event.keystroke.key != \"escape\" && self.actions.consumed.contains(&event.keystroke.key) {"),
        ("terminal_controls.rs",
         "        if self.actions.palette.retiring.is_some()\n            && (self.terminal.input.requires_gesture() || self.retirement.reason.is_some())",
         "        if event.keystroke.key != \"escape\" && self.actions.palette.retiring.is_some()\n            && (self.terminal.input.requires_gesture() || self.retirement.reason.is_some())"),
    ],
    "M-F12-settings-close": [
        ("settings_sheet.rs", "        self.actions.palette.retire();\n", ""),
        ("palette/controller.rs",
         "    pub(crate) fn retire_palette_in_window(&mut self, cx: &mut Context<Self>) {\n",
         "    pub(crate) fn retire_palette_in_window(&mut self, cx: &mut Context<Self>) {\n        if self.settings_modal { return; }\n"),
    ],
}


# Only a held release may carry geometry; no other setup window may (SH1-420
# revoked the boot reset's allowance).
CASES.append(("M-P12-geometry-window", "../../../scripts/ios/p12-oracle.py",
              'require(not during, "setup emitted wire")',
              'require(all(m["message"] == {"geometry": True} for m in during), "setup emitted wire")',
              "python:scripts.ios.test_p12_oracle.BootResetHoldTests.test_geometry_elsewhere_still_fails"))

# The host-specific overlay mutations must break every direct entry, not just
# the native-menu control. Each entry uses the same both-host visibility test.
for host, condition in (("H1", "self.terminal.core_mode"), ("H2", "!self.terminal.core_mode")):
    for entry, test in (
        ("ipad", "ipad_command_shift_p_opens_visible_palette_on_both_hosts"),
        ("prefix", "prefix_command_shift_p_opens_visible_palette_on_both_hosts"),
        ("overflow", "overflow_opens_visible_palette_on_both_hosts"),
        ("status", "status_bar_path_opens_visible_palette_on_both_hosts"),
        ("slash", "command_slash_follows_owner_decision_on_both_hosts"),
    ):
        CASES.append((f"M-{host}-{entry}", "app.rs", ".children(self.render_palette(window, cx))",
                      f".children(({condition}).then(|| self.render_palette(window, cx)).flatten())",
                      f"palette::tests::entry_points::{test}"))


# A pull request runs the cases its diff touches; a change to this script, to
# the oracle the Python case mutates, or to the resolver of the named tests'
# files runs every case (owner decision 2026-12-04).
FULL_SET_FILES = ("scripts/ios/p12-mutations.py", "scripts/ios/p12-oracle.py", "scripts/ios/named_test_files.py")


def case_files(name, filename):
    """The repository paths a case edits: its source file and its EXTRA_EDITS files."""
    edited = [filename, *(extra[0] for extra in EXTRA_EDITS.get(name, []))]
    return [os.path.normpath(f"crates/yebisu/src/{path}") for path in edited]


def touches(path, changed):
    """Whether the diff touches the file or, for Rust, its X_tests.rs or X_tests/ test files."""
    if path in changed:
        return True
    if not path.endswith(".rs"):
        return False
    stem = path.removesuffix(".rs")
    return f"{stem}_tests.rs" in changed or any(other.startswith(f"{stem}_tests/") for other in changed)


def select(changed):
    """The case names a diff selects, or None for every case: the cases whose edited files (or
    their X_tests.rs / X_tests/ files), whose named test's defining files, or whose test helper
    files (review M1 of PR #319) the diff changes."""
    changed = {line.strip() for line in changed if line.strip()}
    if changed & set(FULL_SET_FILES):
        return None
    return [name for name, filename, _, _, test in CASES
            if any(touches(path, changed) for path in case_files(name, filename))
            or changed & set(defining_files(ROOT, test))
            or changed & set(helper_files(ROOT, test))]


def stale_anchors():
    """Cases whose anchor, or an EXTRA_EDITS anchor, does not occur exactly once
    in today's source. Pure file reads, so the changes job checks every case on
    every pull request without a build."""
    stale = []
    for name, filename, old, _, _ in CASES:
        if (SRC / filename).read_text().count(old) != 1:
            stale.append(f"{name}: source anchor must occur exactly once in {filename}")
        edited = {}
        for extra_filename, extra_old, extra_new in EXTRA_EDITS.get(name, []):
            text = edited.get(extra_filename, (SRC / extra_filename).read_text())
            if text.count(extra_old) != 1:
                stale.append(f"{name}: extra source anchor must occur exactly once in {extra_filename}")
            edited[extra_filename] = text.replace(extra_old, extra_new)
    return stale


# A pull request whose selection holds more than SHARD_LIMIT cases splits into the fewest file-based
# shards, at most MAX_SHARDS, in which no shard holds more than SHARD_LIMIT cases (owner decision
# 2026-12-05). 16 was one shard's share of a full run when it was set (64 cases / 4; the 67 cases
# since SH1-420 make a full run's four shards 17, 17, 17 and 16): on ubuntu-24.04 such a job takes
# 6.5 to 9.5 minutes, 2.1 to 4.2 of them setup and cold build (run 51440460309). A full run stays
# four shards (MAX_SHARDS).
SHARD_LIMIT = 16
MAX_SHARDS = 4


def shard_count(cases):
    """The number of shards for a pull request's selected CASES: 1 up to SHARD_LIMIT cases, otherwise
    the fewest (at most MAX_SHARDS) whose largest file-based shard holds SHARD_LIMIT cases or fewer."""
    if len(cases) <= SHARD_LIMIT:
        return 1
    for count in range(2, MAX_SHARDS):
        if max(len(shard(cases, index, count)) for index in range(1, count + 1)) <= SHARD_LIMIT:
            return count
    return MAX_SHARDS


def shard(cases, index, count):
    """The cases of shard INDEX (1-based) of COUNT. A file's cases stay together: files go,
    largest first, to the shard with the fewest cases so far (the lowest index on a tie)."""
    by_file = {}
    for case in cases:
        by_file.setdefault(case[1], []).append(case[0])
    loads = [[] for _ in range(count)]
    for filename in sorted(by_file, key=lambda name: (-len(by_file[name]), name)):
        min(loads, key=len).extend(by_file[filename])
    names = set(loads[index - 1])
    return [case for case in cases if case[0] in names]


def verdict(directory, expected, head=None, shards=None, result=None):
    """Problems with the shards' verdict.json files under DIRECTORY against the EXPECTED case names:
    a missing, extra, duplicated, surviving or not restored case, or verdicts of another commit.
    With SHARDS (the matrix, e.g. [1, 2]), every shard K/N of it must report exactly once, and no
    other shard; with RESULT (the shard jobs' needs.<job>.result), it must be "success"."""
    problems = []
    seen = []
    heads = set()
    labels = []
    files = sorted(Path(directory).glob("*/verdict.json")) + sorted(Path(directory).glob("verdict.json"))
    for path in files:
        data = json.loads(path.read_text())
        heads.add(data.get("head"))
        labels.append(data.get("shard"))
        for entry in data.get("mutations", []):
            name = entry.get("mutation")
            seen.append(name)
            if entry.get("assertion_failed") is not True:
                problems.append(f"{name}: survived (the named test did not fail on the mutation) in {path}")
            if entry.get("restored_pass") is not True or entry.get("restored_bytes_equal") is not True:
                problems.append(f"{name}: not restored (bytes or the final batch) in {path}")
    duplicated = sorted({name for name in seen if seen.count(name) > 1})
    problems += [f"{name}: reported more than once" for name in duplicated]
    problems += [f"{name}: missing (no shard reported it)" for name in expected if name not in seen]
    problems += [f"{name}: not expected in this run" for name in sorted(set(seen) - set(expected))]
    if len(heads) > 1 or (head is not None and heads - {head}):
        problems.append(f"verdicts name commits {sorted(map(str, heads))}, expected {head}")
    if shards is not None:
        wanted = [f"{index}/{len(shards)}" for index in shards]
        problems += [f"shard {label}: no verdict (the shard failed, was cancelled or uploaded nothing)"
                     for label in wanted if label not in labels]
        problems += [f"shard {label}: reported more than once"
                     for label in sorted({label for label in labels if label in wanted and labels.count(label) > 1})]
        problems += [f"shard {label}: not in the matrix {shards}"
                     for label in sorted({str(label) for label in labels if label not in wanted})]
    if result is not None and result != "success":
        problems.append(f"the p12-mutations shard jobs ended {result!r}, not 'success'")
    return problems


def run(name, test):
    command = (["python3", "-m", "unittest", test.removeprefix("python:")]
               if test.startswith("python:") else
               ["cargo", "test", "--locked", "-p", "yebisu", test, "--", "--nocapture"])
    result = subprocess.run(["python3", "scripts/guarded.py", *command],
                            cwd=ROOT, capture_output=True, text=True)
    output = result.stdout + result.stderr
    (OUT / (name + ".log")).write_text(output)
    return result.returncode, output


def passed(test, code, output):
    """The named regression ran alone and passed."""
    if code:
        return False
    if test.startswith("python:"):
        return "Ran 1 test" in output and "\nOK\n" in output
    return "1 passed; 0 failed" in output


def intended_failure(test, code, output):
    """The named regression failed on its assertion, not on a build error."""
    if code == 0:
        return False
    if test.startswith("python:"):
        return "FAIL: test_geometry_elsewhere_still_fails" in output and "AssertionError: ValueError not raised" in output
    return f"{test} ... FAILED" in output and "panicked at" in output


# Cases whose source must equal HEAD before the mutation and after the restore.
HEAD_CHECKED = {"M-F11-stale-ticket", "M-F9-inline"}


def head_bytes(filename):
    return subprocess.run(["git", "show", f"HEAD:crates/yebisu/src/{filename}"],
                          cwd=ROOT, check=True, capture_output=True).stdout


def mutate(name, filename, old, new, test):
    """Build and run one mutation once, then restore every edited file byte for byte.

    No test runs on the restored source here: the final batch in main() does,
    once for every case, so the restore costs no build of its own."""
    path = SRC / filename
    original = path.read_bytes()
    text = original.decode()
    if text.count(old) != 1:
        raise SystemExit(f"{name}: source anchor must occur exactly once")
    if name in HEAD_CHECKED and original != head_bytes(filename):
        raise SystemExit(f"{name}: source differs from HEAD before mutation")
    edits = {path: (original, text.replace(old, new))}
    for extra_filename, extra_old, extra_new in EXTRA_EDITS.get(name, []):
        extra_path = SRC / extra_filename
        if extra_path not in edits:
            extra_bytes = extra_path.read_bytes()
            edits[extra_path] = (extra_bytes, extra_bytes.decode())
        extra_original, extra_modified = edits[extra_path]
        if extra_modified.count(extra_old) != 1:
            raise SystemExit(f"{name}: extra source anchor must occur exactly once")
        edits[extra_path] = (extra_original, extra_modified.replace(extra_old, extra_new))
    try:
        for edit_path, (_, modified) in edits.items():
            edit_path.write_text(modified)
        code, output = run(name, test)
        if not intended_failure(test, code, output):
            raise SystemExit(f"{name}: intended assertion failure not observed")
    finally:
        for edit_path, (before, _) in edits.items():
            edit_path.write_bytes(before)
    digests = []
    for edit_path, (before, _) in edits.items():
        restored = edit_path.read_bytes()
        if restored != before:
            raise SystemExit(f"{name}: {edit_path.relative_to(SRC)} differs from the original after restoration")
        digests.append(f"{hashlib.sha256(restored).hexdigest()}  {edit_path.relative_to(SRC)}\n")
    if name in HEAD_CHECKED and path.read_bytes() != head_bytes(filename):
        raise SystemExit(f"{name}: source differs from HEAD after restoration")
    (OUT / (name + "-sha256.txt")).write_text("".join(digests))
    panic = next((i for i, line in enumerate(output.splitlines()) if "panicked at" in line or "AssertionError:" in line), None)
    assertion = " | ".join(output.splitlines()[panic:panic + 3]) if panic is not None else ""
    return {"mutation": name, "test": test, "exit": code, "assertion_failed": True, "assertion": assertion,
            "restored_bytes_equal": True}


def main(argv=()):
    argv = list(argv)
    if argv in (["--list"], ["--files"]):
        lines = ([case[0] for case in CASES] if argv == ["--list"] else
                 sorted({path for name, filename, *_ in CASES for path in case_files(name, filename)}))
        print("\n".join(lines))
        return
    if argv[:1] == ["--verdict"]:
        usage = "usage: p12-mutations.py --verdict DIR [--head SHA] [--shards JSON] [--result RESULT] [CASE ...]"
        if len(argv) < 2:
            raise SystemExit(usage)
        directory, rest, options = argv[1], argv[2:], {}
        while rest[:1] in (["--head"], ["--shards"], ["--result"]):
            if len(rest) < 2 or rest[0] in options:
                raise SystemExit(usage)
            options[rest[0]], rest = rest[1], rest[2:]
        shards = None
        if "--shards" in options:
            try:
                shards = json.loads(options["--shards"])
            except ValueError:
                shards = None
            if (not isinstance(shards, list) or not 1 <= len(shards) <= MAX_SHARDS
                    or shards != list(range(1, len(shards) + 1))):
                raise SystemExit(f"--shards must be a matrix [1] to [1,2,3,4], not {options['--shards']!r}")
        unknown = set(rest) - {case[0] for case in CASES}
        if unknown:
            raise SystemExit(f"unknown mutation(s): {sorted(unknown)}")
        expected = [case[0] for case in CASES if not rest or case[0] in rest]
        problems = verdict(directory, expected, options.get("--head"), shards, options.get("--result"))
        if problems:
            raise SystemExit("\n".join(problems))
        print(f"p12-mutations: all {len(expected)} expected cases killed and restored exactly once")
        return
    if argv[:1] == ["--shards"]:
        names = argv[1:]
        if not names:
            raise SystemExit("usage: p12-mutations.py --shards CASE ...")
        unknown = set(names) - {case[0] for case in CASES}
        if unknown:
            raise SystemExit(f"unknown mutation(s): {sorted(unknown)}")
        count = shard_count([case for case in CASES if case[0] in names])
        print(json.dumps(list(range(1, count + 1)), separators=(",", ":")))
        return
    if argv[:1] == ["--select"]:
        if len(argv) != 2:
            raise SystemExit("usage: p12-mutations.py --select CHANGED_FILES")
        names = select(Path(argv[1]).read_text().splitlines())
        print("all" if names is None else " ".join(names))
        return
    stale = stale_anchors()
    if stale:
        raise SystemExit("\n".join(stale))
    if argv == ["--check-anchors"]:
        print(f"p12-mutations: all {len(CASES)} source anchors occur exactly once")
        return
    part = None
    if argv[:1] == ["--shard"]:
        try:
            index, count = (int(value) for value in argv[1].split("/"))
        except (IndexError, ValueError):
            raise SystemExit("usage: p12-mutations.py --shard K/N [CASE ...]") from None
        if not 1 <= index <= count:
            raise SystemExit(f"shard {index}/{count} is out of range")
        part, argv = (index, count), argv[2:]
    unknown = set(argv) - {case[0] for case in CASES}
    if unknown:
        raise SystemExit(f"unknown mutation(s): {sorted(unknown)}")
    cases = [case for case in CASES if not argv or case[0] in argv]
    if part is not None:
        cases = shard(cases, *part)
        print(f"p12-mutations: shard {part[0]}/{part[1]}: {' '.join(case[0] for case in cases)}", flush=True)
    OUT.mkdir(parents=True, exist_ok=True)
    # 1. Every named test on the unmodified source, before any mutation.
    for name, filename, _, _, test in cases:
        if name in HEAD_CHECKED and (SRC / filename).read_bytes() != head_bytes(filename):
            raise SystemExit(f"{name}: source differs from HEAD before mutation")
        if not passed(test, *run(name + "-baseline", test)):
            raise SystemExit(f"{name}: baseline did not run and pass the named regression")
    # 2. Each mutation, built and run once; its files restored and compared byte for byte.
    results = [mutate(*case) for case in cases]
    # 3. Every named test once more on the restored source: one build for all cases.
    for result, (name, _, _, _, test) in zip(results, cases):
        if not passed(test, *run(name + "-restored", test)):
            raise SystemExit(f"{name}: restored source did not pass the named regression")
        result["restored_pass"] = True
        result["restored_log"] = name + "-restored.log"
    head = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, check=True, text=True, capture_output=True).stdout.strip()
    summary = {"head": head, "d1": "yes", "d2": "yes", "mutations": results}
    if part is not None:
        summary["shard"] = f"{part[0]}/{part[1]}"
    (OUT / "verdict.json").write_text(json.dumps(summary, indent=2) + "\n")


if __name__ == "__main__":
    main(sys.argv[1:])
