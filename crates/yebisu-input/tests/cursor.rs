//! Which field of a surface has the cursor, and what Tab finds there.
use yebisu_input::{
    Core, Document, Effect, Field, FieldId, Layer, LayerId, Mods, Native, NoKeys, Place, Stroke,
    Why, World,
};

const HOST: FieldId = FieldId(1);
const PORT: FieldId = FieldId(2);

fn native(keys_down: usize) -> Native {
    Native {
        responder: true,
        keys_down,
    }
}

/// A form with `fields`, whose cursor is to begin in `start`.
fn show(core: &mut Core<u8>, fields: &[FieldId], start: Option<FieldId>) {
    let fields = fields.iter().map(|id| Field::line(*id, 64)).collect();
    let id = LayerId(1);
    let world = World {
        layers: vec![Layer { id, fields, start }],
        ..World::default()
    };
    core.sync(world, &mut NoKeys);
}

fn press(core: &mut Core<u8>, stroke: &Stroke) -> Vec<Effect<u8, ()>> {
    core.observe::<()>(native(1));
    let (_, mut out) = core.key_down(stroke, false, &mut NoKeys);
    out.extend(core.key_up(&stroke.key));
    core.observe::<()>(native(0));
    out
}
/// Behind text of the software keyboard it waits for the app's block.
fn tab(core: &mut Core<u8>, mods: Mods) {
    press(core, &Stroke::new("tab", mods));
    core.drains();
    core.quiet(&mut NoKeys);
    core.tells();
}

fn text(core: &Core<u8>, id: FieldId) -> &str {
    core.field(id).map_or("", Document::text)
}
fn selected(core: &Core<u8>, id: FieldId) -> Option<&str> {
    core.field(id).and_then(Document::selected_text)
}

/// So that a value is replaced by typing, as in every other app.
#[test]
fn tab_selects_what_is_in_the_field_it_goes_to() {
    for (mods, on_glass) in [(Mods::NONE, false), (Mods::SHIFT, true)] {
        let mut core = Core::default();
        show(&mut core, &[HOST, PORT], Some(HOST));
        core.set_text(HOST, "box");
        core.set_text(PORT, "22");
        tab(&mut core, mods);
        assert_eq!(*core.place(), Place::Field(PORT));
        assert_eq!(selected(&core, PORT), Some("22"));
        // From a key, or from the software keyboard.
        if on_glass {
            core.insert(None, "8", &mut NoKeys);
        } else {
            press(&mut core, &Stroke::typing("8", "8"));
        }
        assert_eq!(text(&core, PORT), "8");
        tab(&mut core, mods);
        assert_eq!(*core.place(), Place::Field(HOST));
        assert_eq!(selected(&core, HOST), Some("box"));
        assert_eq!(text(&core, HOST), "box");
    }
}

/// The next letter would take the place of what was just typed.
#[test]
fn tab_selects_nothing_where_there_is_no_other_field() {
    let mut core = Core::default();
    show(&mut core, &[HOST], Some(HOST));
    core.set_text(HOST, "box");
    tab(&mut core, Mods::NONE);
    assert_eq!(selected(&core, HOST), None);
    press(&mut core, &Stroke::typing("x", "x"));
    assert_eq!(text(&core, HOST), "boxx");
}

/// A form that opens while a job runs has no cursor. The end of the job must
/// not bring the keyboard up; a tap does.
#[test]
fn a_form_that_is_open_gets_no_cursor_by_itself() {
    let mut core = Core::default();
    show(&mut core, &[HOST, PORT], None);
    show(&mut core, &[HOST, PORT], Some(HOST));
    assert_eq!(*core.place(), Place::Nowhere);
    let out = press(&mut core, &Stroke::typing("x", "x"));
    assert_eq!(out, [Effect::Refused(Why::NoCursor)]);
    core.focus(PORT, &mut NoKeys);
    assert_eq!(*core.place(), Place::Field(PORT));
    // A form that opens anew begins where it is to begin.
    core.sync(World::default(), &mut NoKeys);
    show(&mut core, &[HOST, PORT], Some(HOST));
    assert_eq!(*core.place(), Place::Field(HOST));
}

/// The field with the cursor goes away and comes back.
#[test]
fn a_cursor_does_not_come_back_with_its_field() {
    let mut core = Core::default();
    show(&mut core, &[HOST, PORT], Some(HOST));
    show(&mut core, &[PORT], Some(HOST));
    assert_eq!(*core.place(), Place::Nowhere);
    show(&mut core, &[HOST, PORT], Some(HOST));
    assert_eq!(*core.place(), Place::Nowhere);
}
