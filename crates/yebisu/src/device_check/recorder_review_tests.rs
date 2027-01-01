//! What a second reader of the recorder found, each shown once.
use super::{
    rig::{Rig, h1},
    tours::turn,
    *,
};
use crate::shell::add_host::SheetMode;
use gpui::{EntityInputHandler, TestAppContext};
use serde_json::Value;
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
