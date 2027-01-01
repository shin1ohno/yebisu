#!/usr/bin/env python3
"""Prepares a source tree of yebisu for the real-input suite: it adds what a test build needs and nothing else.

    test_build.py TREE           edits the tree in place
    test_build.py TREE --check   says whether it could, and changes nothing

Four kinds of edits. None is in the code that takes keys or text, but for one line that writes down an answer:

- a launch with YEBISU_REAL_INPUT opens the saved connection as a person's launch does; other QA launches do not;
  with YEBISU_REAL_INPUT_COPY the app puts that text on the clipboard first;
- `qa.state` gets `texts`: what every open text field shows, by surface;
- controls that had no QA identifier get one, so that a touch can find them;
- a build on the input core writes down each answer to "is text marked?" beside the callbacks, and its typing record
  when bench.py asks for it (real_input.rs). The answer stays what it was.

A tree that already has its own `YEBISU_REAL_INPUT` is left alone: the new build brings all of this itself.
An edit whose place is not in the tree is an error, because a silent gap would look like a fault of the app.
"""
import argparse
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
SOURCE = "crates/yebisu/src/"
MARK = "crate::qa_ax::mark"
OLD_TEXTS = '''
/// `qa.state`'s `texts`: what each open text field shows, a composition included, by surface and from the top down
/// (scripts/ios/real-input).
#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
impl Smoke {
    pub(crate) fn qa_texts(&self, cx: &gpui::App) -> serde_json::Value {
        let mut texts = serde_json::Map::new();
        if let Some(bar) = &self.find {
            let text = bar.field.read(cx).input.text.clone();
            texts.insert("find".into(), serde_json::json!([text]));
        }
        if let Some(session) = &self.actions.palette.session {
            let text = session.field.read(cx).input.text.clone();
            texts.insert("palette".into(), serde_json::json!([text]));
        }
        if self.shell.hosts_sheet.add.is_some() {
            let name = self.shell.hosts_sheet.qa_name(cx);
            texts.insert("add-host".into(), serde_json::json!([self.setup_input.text, name]));
        }
        if let Some(field) = &self.shell.forward_sheet.field {
            let text = field.read(cx).text().to_owned();
            texts.insert("forward".into(), serde_json::json!([text]));
        }
        if let Some(field) = self.host_entry_field.as_ref().filter(|_| self.settings_modal) {
            let text = field.read(cx).text().to_owned();
            texts.insert("settings".into(), serde_json::json!([text]));
        }
        texts.into()
    }
}
'''
OLD_NAME = '''impl HostsSheetState {
    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
    pub(crate) fn qa_name(&self, cx: &gpui::App) -> String {
        let field = self.name.as_ref();
        field.map_or_else(String::new, |field| field.read(cx).qa_text().to_owned())
    }

    pub(crate) fn open_list('''
NEW_TEXTS = '''
/// `qa.state`'s `texts`: what each open text field shows, a composition included, by surface and from the top down
/// (scripts/ios/real-input).
#[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
impl Smoke {
    pub(crate) fn qa_texts(&self) -> serde_json::Value {
        use crate::input_port::world::field;
        let surfaces: [(&str, &[yebisu_input::FieldId]); 7] = [
            ("find", &[field::FIND]),
            ("palette", &[field::PALETTE]),
            ("search", &[field::SEARCH]),
            ("add-host", &[field::HOST, field::HOST_NAME]),
            ("forward", &[field::PORT]),
            ("rename", &[field::RENAME]),
            ("settings", &[field::SETTINGS_PATH]),
        ];
        let mut texts = serde_json::Map::new();
        for (surface, fields) in surfaces {
            let shown: Vec<&str> = fields.iter().filter_map(|id| self.field_text(*id)).collect();
            if !shown.is_empty() {
                texts.insert(surface.into(), serde_json::json!(shown));
            }
        }
        texts.into()
    }
}
'''
# (file, what is there once, what stands there afterwards)
COMMON = (
    ("launch_restore.rs", '''        && qa_environment(std::env::vars_os()''',
     '''        && std::env::var_os("YEBISU_REAL_INPUT").is_none()
        && qa_environment(std::env::vars_os()'''),
    ("launch_restore.rs", '''        self.launch.phase = Phase::Loading;
''', '''        if let Ok(text) = std::env::var("YEBISU_REAL_INPUT_COPY") {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        self.launch.phase = Phase::Loading;
'''),
    ("shell/sidebar/view.rs", '''        (_, "forward-qa") =>''',
     f'''        (_, "qa-one") => {MARK}("qa.input.host.one", "qa-one"),
        (_, "qa-two") => {MARK}("qa.input.host.two", "qa-two"),
        (_, "forward-qa") =>'''),
    ("shell/tab_row.rs", '''                    .child(self.tab_press_layer(press, cx))
''', f'''                    .child(self.tab_press_layer(press, cx))
                    .children(
                        ["qa.input.tab.1", "qa.input.tab.2", "qa.input.tab.3", "qa.input.tab.4"]
                            .get(index)
                            .and_then(|id| {MARK}(id, "Tab")),
                    )
'''),
    ("shell/footer.rs", '''            .on_click(cx.listener(|this, _, _, cx| this.open_new_space(cx)))
''', f'''            .on_click(cx.listener(|this, _, _, cx| this.open_new_space(cx)))
            .children({MARK}("qa.input.new-space", "New space"))
'''),
    ("shell/herdr2_frame/new_space.rs", '''                .text_color(rgb(style::color::ACCENT))
        })
        .child(label)
''', f'''                .text_color(rgb(style::color::ACCENT))
        }})
        .child(label)
        .children(match id {{
            ("new-space-cancel", _) => {MARK}("qa.input.new-space.cancel", "Cancel"),
            ("new-space-create", _) => {MARK}("qa.input.new-space.create", "Create"),
            ("new-space-host", 0) => {MARK}("qa.input.new-space.host.1", "Host"),
            _ => None,
        }})
'''),
    ("find_view.rs", '''                            .on_click(cx.listener(Self::close_find_click)),
''', f'''                            .on_click(cx.listener(Self::close_find_click))
                            .children({MARK}("qa.input.find.close", "Close")),
'''),
    ("shell/hosts_sheet/view.rs", '''        let close = button("hosts-close", "Close", true, false)
''', f'''        let close = button("hosts-close", "Close", true, false)
            .children({MARK}("qa.input.hosts.close", "Close"))
'''),
)
# The fields of 2c5fd08: each surface has an entity of its own.
OLD = (
    ("qa_ax_root.rs", '''                fields.extend(this.qa_ax_window_fields(window));
''', '''                fields.extend(this.qa_ax_window_fields(window));
                fields.push(("texts", this.qa_texts(cx)));
'''),
    ("shell/hosts_sheet.rs", '''impl HostsSheetState {
    pub(crate) fn open_list(''', OLD_NAME),
    ("shell/hosts_sheet/name_field.rs", '''    pub fn name_to_save(''',
     '''    #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
    pub fn qa_text(&self) -> &str {
        &self.input.text
    }

    pub fn name_to_save('''),
    ("p15_settings_view/field.rs", "    pub(super) fn text(&self) -> &str {",
     "    pub(crate) fn text(&self) -> &str {"),
    ("find_view.rs", '''            .child(div().flex_1().min_w_0().child(bar.field.clone()))
''', f'''            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(bar.field.clone())
                    .children({MARK}("qa.input.find.field", "Find")),
            )
'''),
    ("shell/hosts_sheet/view.rs", '''        let cancel = header_text_button("hosts-add-cancel", "Cancel", true).on_click(cx.listener(
            |this, _, window, cx| {
                this.hosts_close(cx);
                this.return_keys_to_terminal(window, cx);
            },
        ));
''', f'''        let cancel = header_text_button("hosts-add-cancel", "Cancel", true)
            .children({MARK}("qa.input.hosts.cancel", "Cancel"))
            .on_click(cx.listener(|this, _, window, cx| {{
                this.hosts_close(cx);
                this.return_keys_to_terminal(window, cx);
            }}));
'''),
)
# The builds on the input core: every field is the core's.
NEW = (
    ("qa_ax_root.rs", '''                fields.extend(this.qa_ax_window_fields(window));
''', '''                fields.extend(this.qa_ax_window_fields(window));
                fields.push(("texts", this.qa_texts()));
'''),
    ("find_view.rs", '''                InputField::new(field::FIND, "terminal-search-field", look)
                    .render(cx)
''', f'''                InputField::new(field::FIND, "terminal-search-field", look)
                    .render(cx)
                    .children({MARK}("qa.input.find.field", "Find"))
'''),
    ("shell/hosts_sheet/view.rs", '''        let cancel = header_text_button("hosts-add-cancel", "Cancel", true).on_click(cx.listener(
            |this, _, window, cx| {
                this.hosts_close(cx);
                this.sync_input(Some(window), cx);
            },
        ));
''', f'''        let cancel = header_text_button("hosts-add-cancel", "Cancel", true)
            .children({MARK}("qa.input.hosts.cancel", "Cancel"))
            .on_click(cx.listener(|this, _, window, cx| {{
                this.hosts_close(cx);
                this.sync_input(Some(window), cx);
            }}));
'''),
)
# The builds whose core hears of every key in a composition: what they answer, and their typing record.
ANSWERS = NEW + (
    ("main.rs", "mod launch_restore;\n", "mod launch_restore;\nmod real_input;\n"),
    ("launch_restore.rs", '        if let Ok(text) = std::env::var("YEBISU_REAL_INPUT_COPY") {\n',
     """        crate::real_input::hand_out_typing_record(cx);
        if let Ok(text) = std::env::var("YEBISU_REAL_INPUT_COPY") {
"""),
    ("input_port/handler.rs", """        if self.routes_press(window) {
            return None;
        }
        self.input_port.core.document()?.marked()
""", """        let routes = self.routes_press(window);
        let marked = self.input_port.core.document().and_then(|document| document.marked());
        crate::real_input::asked(routes, marked.is_some());
        if routes {
            return None;
        }
        marked
"""),
)
KINDS = {"old": (COMMON + OLD, OLD_TEXTS), "answers": (COMMON + ANSWERS, NEW_TEXTS),
         "new": (COMMON + NEW, NEW_TEXTS)}


class PlaceError(Exception):
    """An edit does not fit this tree."""


def ready(root):
    """Whether the tree supports the suite by itself."""
    return any("YEBISU_REAL_INPUT" in path.read_text(encoding="utf-8")
               for path in (root / SOURCE).rglob("*.rs") if "/tests/" not in str(path))


def edited(root):
    """(kind, {path: new text}) for the kind of build that fits; raises PlaceError with what does not fit in each."""
    reasons = []
    for kind in KINDS:
        try:
            return kind, edited_as(root, kind)
        except PlaceError as error:
            reasons.append(f"as the {kind} build:\n{error}")
    raise PlaceError("\n".join(reasons))


def edited_as(root, kind):
    edits, added = KINDS[kind]
    texts, misfits = {}, []
    for name, old, new in edits:
        path = root / SOURCE / name
        if path not in texts:
            texts[path] = path.read_text(encoding="utf-8") if path.is_file() else ""
        if texts[path].count(old) != 1:
            misfits.append(f"{name}: {texts[path].count(old)} places for {old.strip().splitlines()[0]!r}")
            continue
        texts[path] = texts[path].replace(old, new)
    if misfits:
        raise PlaceError("\n".join(misfits))
    path = root / SOURCE / "qa_ax_root.rs"
    texts[path] += added
    if kind == "answers":
        texts[root / SOURCE / "real_input.rs"] = (HERE / "real_input.rs").read_text(encoding="utf-8")
    return texts


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("tree", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if ready(args.tree):
        print("the tree supports the suite by itself")
        return 0
    try:
        kind, texts = edited(args.tree)
    except PlaceError as error:
        print(f"the test build does not fit this tree:\n{error}", file=sys.stderr)
        return 1
    if not args.check:
        for path, text in texts.items():
            path.write_text(text, encoding="utf-8")
    print(f"{'would edit' if args.check else 'edited'} {len(texts)} files, as the {kind} build")
    return 0


if __name__ == "__main__":
    sys.exit(main())
