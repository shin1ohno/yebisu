//! The surface on top has the keyboard, and only it.
use yebisu_input::{Core, Dest, Effect, Field, FieldId, Layer, LayerId, NoKeys, Place, Why, World};
use yebisu_input_lab::app::Surface;

use super::replay::{arrives, replay};

#[test]
fn f13_nothing_reaches_the_terminal_under_a_sheet() {
    arrives("F13", 0, &["A:a"]);
}

#[test]
fn f14_uikit_reads_the_text_of_the_field() {
    let run = arrives("F14", 1, &[]);
    assert_eq!(run.field(Surface::Find, 0), "k");
}

#[test]
fn f33_a_terminal_that_opens_behind_a_sheet_gets_nothing() {
    let run = arrives("F33", 0, &[]);
    assert_eq!(run.field(Surface::Hosts, 0), "h");
}

#[test]
fn f38_the_field_under_a_closed_sheet_has_its_cursor_back() {
    let run = arrives("F38", 0, &[]);
    assert_eq!(run.field(Surface::Find, 0), "q");
}

#[test]
fn f40_a_field_takes_text_without_a_key_press() {
    let run = arrives("F40", 0, &[]);
    assert_eq!(run.field(Surface::Search, 0), "a");
}

#[test]
fn f41_a_field_composes_without_a_hardware_keyboard() {
    let run = arrives("F41", 0, &[]);
    assert_eq!(run.field(Surface::Search, 0), "a");
}

#[test]
fn f42_control_keys_in_a_field_stay_there() {
    arrives("F42", 0, &[]);
}

#[test]
fn f43_a_composition_stays_in_the_field() {
    let run = arrives("F43", 0, &[]);
    assert_eq!(run.field(Surface::Search, 0), "ni");
}

/// The record of what was typed says nothing about a shortcut that did
/// nothing, so this looks at what is open.
#[test]
fn f46_settings_open_from_every_place() {
    let run = replay("F46", 0);
    assert!(run.sim.app.is_open(Surface::Settings));
}

#[test]
fn f53_a_rename_survives_a_lost_connection() {
    let run = arrives("F53", 0, &[]);
    assert_eq!(run.field(Surface::Rename, 0), "ac");
}

/// The lab has no jobs. The field says no aloud and keeps its cursor.
#[test]
fn f61_a_field_keeps_its_cursor_during_a_job() {
    let field = Field::line(FieldId(1), 64);
    let world = |enabled| World {
        layers: vec![Layer::with_field(LayerId(1), Field { enabled, ..field })],
        dest: Dest::Live(1),
        ..World::default()
    };
    let mut core = Core::default();
    for enabled in [true, false, true] {
        core.sync(world(enabled), &mut NoKeys);
        assert_eq!(*core.place(), Place::Field(field.id));
        let out = core.insert(None, "h", &mut NoKeys);
        assert_eq!(out.contains(&Effect::Refused(Why::FieldRefused)), !enabled);
    }
    assert_eq!(core.field(field.id).map(|field| field.text()), Some("hh"));
}
