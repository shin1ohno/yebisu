//! What a second reader of the recorder found, each shown once.
use super::{
    rig::{Rig, h1},
    tours::turn,
    *,
};
use crate::{
    device_check::practice,
    shell::add_host::SheetMode,
};
use gpui::{EntityInputHandler, TestAppContext};
use serde_json::Value;
use std::{
    path::Path,
    sync::Arc,
};
use yebisu_check::event::WITHHELD;

const REAL: &str = "me@harbor.example";

fn fact(events: &[Event], name: &str) -> Option<Value> {
    events.iter().rev().find_map(|event| match event {
        Event::Screen { key, value } if key == name => Some(value.clone()),
        _ => None,
    })
}

fn drawn<'a>(events: &'a [Event], name: &str) -> Vec<&'a Event> {
    let drawn = events
        .iter()
        .filter(|event| matches!(event, Event::Drawn { part, .. } if part == name));
    drawn.collect()
}

/// Calls of the app that have to be told, and the tap that tells them. A copy
/// without one reads as another app's, because only the tap says whose it is.
const TOLD: [(&str, &str); 4] = [
    ("write_to_clipboard(", "@copying("),
    ("read_from_clipboard(", "@pasted"),
    ("handoff_clipboard::read(", "@pasted("),
    ("open_url(", "@opened("),
];

#[test]
fn every_copy_paste_and_address_is_told() {
    fn visit(dir: &Path, root: &Path, silent: &mut Vec<String>) {
        let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{e}"));
        for path in entries.flatten().map(|entry| entry.path()) {
            let name = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
            let apart = ["device_check", "test", "qa", "fixture", "native_queries"];
            // The one reader of the terminal's paste, told by who calls it.
            if apart.iter().any(|kind| name.contains(kind)) || name == "handoff_clipboard.rs" {
                continue;
            }
            if path.is_dir() {
                visit(&path, root, silent);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            for (at, line) in lines.iter().enumerate() {
                let near = &lines[at.saturating_sub(5)..(at + 3).min(lines.len())];
                let missed = TOLD.iter().any(|(call, tap)| {
                    line.contains(call) && !near.iter().any(|line| line.contains(tap))
                });
                if missed {
                    silent.push(format!("{name}:{}", at + 1));
                }
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut silent = Vec::new();
    visit(&root, &root, &mut silent);
    silent.sort();
    assert_eq!(silent, Vec::<String>::new());
}

/// A caret at 6 says that the owner typed six letters, whatever the text says.
#[gpui::test]
fn how_much_is_typed_for_a_saved_host_is_not_told(cx: &mut TestAppContext) {
    let _turn = turn();
    let peer = crate::find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
    let mut rig = Rig::with(cx, REAL, peer);
    rig.view
        .update(rig.cx, |this, _| this.setup.hosts = vec![REAL.into(), h1()]);
    rig.frame();
    rig.events();
    rig.ui(|this, window, cx| this.open_find(window, cx));
    rig.frame();
    let field = rig.view.update(rig.cx, |this, _| {
        this.find.as_ref().map(|bar| bar.field.clone())
    });
    let field = field.unwrap_or_else(|| panic!("Find is closed"));
    rig.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "secret", window, cx);
        });
    });
    rig.frame();
    let events = rig.events();
    assert_eq!(fact(&events, "find.query"), Some(WITHHELD.into()));
    assert_eq!(fact(&events, "find.selection"), Some(WITHHELD.into()));
    assert_eq!(drawn(&events, "caret"), Vec::<&Event>::new());
    rig.ui(|this, window, cx| this.close_find(window, cx));
    // The address of a new host, typed by the owner.
    rig.ui(|this, _, cx| this.hosts_open_add(SheetMode::Add, "", cx));
    rig.frame();
    rig.ui(|this, _, cx| {
        this.setup_input.set_text("me@cellar.example".into());
        cx.notify();
    });
    rig.frame();
    let events = rig.events();
    assert_eq!(fact(&events, "form.host.query"), Some("other".into()));
    assert_eq!(fact(&events, "form.host.selection"), Some(WITHHELD.into()));
}

/// The same in the palette, where the owner may name a host.
#[gpui::test]
fn a_hosts_name_in_the_palette_has_no_length(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.view
        .update(rig.cx, |this, _| this.setup.hosts = vec![REAL.into(), h1()]);
    rig.frame();
    rig.down("cmd-shift-p", false);
    rig.frame();
    rig.events();
    let session = rig.view.update(rig.cx, |this, _| {
        let session = this.actions.palette.session.as_ref();
        session.map(|session| session.field.clone())
    });
    let field = session.unwrap_or_else(|| panic!("the palette is closed"));
    rig.cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "harbor", window, cx);
        });
    });
    rig.frame();
    let events = rig.events();
    assert_eq!(fact(&events, "palette.query"), Some(WITHHELD.into()));
    assert_eq!(fact(&events, "palette.selection"), Some(WITHHELD.into()));
    let carets = drawn(&events, "caret").into_iter();
    let placed = carets.filter(|event| matches!(event, Event::Drawn { rect: Some(_), .. }));
    assert_eq!(placed.count(), 0, "{events:?}");
}

/// The generation of every frame, by its host.
fn frames(events: &[Event]) -> Vec<(String, u64)> {
    let frames = events.iter().filter_map(|event| match event {
        Event::Frame {
            host, generation, ..
        } => Some((host.clone(), *generation)),
        _ => None,
    });
    frames.collect()
}

/// A host reconnects behind another one, and its old picture comes back.
#[gpui::test]
fn an_old_picture_stays_its_links_behind_another_host(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, &h1());
    rig.tape = tap::Tape::start();
    rig.frame();
    let first = frames(&rig.events());
    let [(_, generation)] = first[..] else {
        panic!("one frame expected: {first:?}");
    };
    let old = rig.ui(|this, _, cx| {
        let old = this.terminal.live.surface.clone();
        this.terminal.reconnect.target = practice::address("h2");
        this.terminal.live.surface = old.as_deref().cloned().map(Arc::new);
        cx.notify();
        old
    });
    rig.frame();
    assert_eq!(frames(&rig.events()), [("h2".to_owned(), generation)]);
    rig.ui(|this, _, cx| {
        this.terminal.reconnect.target = h1();
        this.terminal.live.surface = old;
        this.terminal.link.generation += 1_000_000;
        cx.notify();
    });
    rig.frame();
    assert_eq!(frames(&rig.events()), [("h1".to_owned(), generation)]);
}
