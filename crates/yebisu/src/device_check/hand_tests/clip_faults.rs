//! What goes wrong on purpose in the stage `clip`.
use super::{
    faults::{accept, faults, refuse, send, send_key},
    ipad::{Ipad, Moment},
    native::{is_taken_for_a_chord, own_key},
};
use crate::{device_check::recorder, terminal_input::destination};
use gpui::ClipboardItem;
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};

/// It goes to the host past all that holds input back: a sheet, a selected text.
fn leaks(ipad: &mut Ipad<'_>, event: ClientPaneInputEvent) {
    ipad.arrive();
    let before = ipad.arrived();
    ipad.app(|this, _, _| {
        let link = &this.terminal.link;
        let live = link.inbox.lock().unwrap_or_else(|held| held.into_inner());
        let found = destination(&live, link.generation);
        drop(live);
        let found = found.unwrap_or_else(|| panic!("nobody takes input"));
        link.send_verified(&found, event)
            .unwrap_or_else(|error| panic!("{error}"));
    });
    ipad.until(|ipad| ipad.arrived() > before);
}

fn leaks_a_letter(ipad: &mut Ipad<'_>, text: &str) {
    leaks(ipad, ClientPaneInputEvent::TextCommit(text.into()));
}

/// Nobody pressed a key yet, and the host gets a letter.
fn the_first_time_a_letter_leaks(ipad: &mut Ipad<'_>) {
    if ipad.arrived() == 0 {
        leaks_a_letter(ipad, "x");
    }
}

fn pastes(ipad: &mut Ipad<'_>, text: &str) {
    send(ipad, ClientPaneInputEvent::Paste(text.into()));
}

/// yebisu puts a text on the pasteboard that nobody asked it to copy.
fn copies(ipad: &mut Ipad<'_>) {
    ipad.app(|this, _, cx| {
        recorder::copying(recorder::whose(this), "abc");
        cx.write_to_clipboard(ClipboardItem::new_string("abc".into()));
        cx.notify();
    });
}

/// yebisu looks at what is on the pasteboard.
fn reads(ipad: &mut Ipad<'_>) {
    ipad.app(|_, _, _| recorder::pasted(false, None));
}

fn forgets_the_selection(ipad: &mut Ipad<'_>) {
    ipad.app(|this, _, _| this.handoff.selection = None);
}

/// Whether both settings send Command to the terminal.
fn sends_control(ipad: &mut Ipad<'_>) -> bool {
    ipad.app(|this, _, _| {
        this.actions.terminal_priority && this.terminal.input.options.command_control
    })
}

/// The question whether the key is to be replaced is open.
fn is_asking(ipad: &mut Ipad<'_>) -> bool {
    ipad.app(|this, _, _| this.key_ticket.is_some())
}

faults! {
    a_menu_paste_comes_twice: "clip.edit_menu",
        [Moment::Picked("paste") => |ipad| pastes(ipad, "menu-hard"),],
        fails ["dc-menu-inactive/153-2.5"], open [];
    a_menu_paste_is_a_key_too: "clip.edit_menu",
        [Moment::Picked("paste") => |ipad| {
            send_key(ipad, ClientKeyCode::Char('v'), ClientKeyKind::Press);
        },],
        fails ["dc-menu-inactive/153-2.6"], open [];
    copy_is_offered_with_nothing_selected: "clip.edit_menu",
        [Moment::Looking => |ipad| {
            // What a tap marked is still there.
            ipad.app(|this, _, _| {
                let Some(surface) = &this.terminal.live.surface else {
                    return;
                };
                this.handoff.selection = Some(crate::handoff::Selection {
                    frame: std::sync::Arc::new(surface.frame.clone()),
                    anchor: (0, 0),
                    end: (0, 0),
                    dragging: false,
                });
            });
        },],
        fails ["dc-menu-inactive/153-2.2"], open [];
    the_keyboard_on_the_screen_stays: "clip.edit_menu",
        [Moment::Looking => |ipad| {
            use crate::shell::key_band::bar::Placement;
            ipad.app(|this, _, cx| {
                this.shell.fit.keyboard_placement = Placement::Floating;
                cx.notify();
            });
        },],
        fails ["dc-menu-inactive/153-2.1"],
        open ["dc-menu-inactive/153-2.2", "dc-menu-inactive/153-2.5"];
    a_held_finger_selects_nothing: "clip.edit_copy",
        [Moment::Held => |ipad| ipad.app(|this, _, _| this.handoff.hold = None),],
        fails ["dc-cjk-sel/151-2.5", "dc-menu-inactive/153-2.2", "dc-menu-inactive/153-2.4"],
        open ["p12/box7.3"];
    the_menus_copy_copies_nothing: "clip.edit_copy",
        [Moment::Picking("copy") => |ipad| {
            // The entry is there, and the range is gone when yebisu hears of it.
            forgets_the_selection(ipad);
        },],
        fails ["dc-menu-inactive/153-2.2", "p12/box7.3"], open [];
    the_menus_copy_is_a_key: "clip.edit_copy",
        [Moment::Picked("copy") => |ipad| leaks_a_letter(ipad, "c"),],
        fails [
            "p12/box7.3", "dc-cjk-sel/151-2.5", "dc-menu-inactive/153-2.2", "dc-menu-inactive/153-2.4",
        ], open [];
    paste_is_dimmed_while_text_is_selected: "clip.edit_copy",
        [Moment::Looking => |ipad| ipad.app(|this, _, _| this.handoff.workers = 1),
         Moment::Picking("copy") => |ipad| ipad.app(|this, _, _| this.handoff.workers = 0),],
        fails ["dc-menu-inactive/153-2.2", "dc-menu-inactive/153-2.4"], open [];
    the_menus_paste_is_taken_for_command_v: "clip.edit_menu_both",
        [Moment::Picking("paste") => is_taken_for_a_chord,],
        fails ["dc-menu-inactive/153-2.7"], open [];
    a_held_paste_comes_twice: "clip.hold_paste",
        [Moment::Picked("paste") => |ipad| {
            ipad.until(|ipad| ipad.arrived() > 0);
            let text = ipad.app(|_, _, cx| cx.read_from_clipboard().and_then(|one| one.text()));
            pastes(ipad, &text.unwrap_or_default());
        },],
        fails ["dc-152-p15/4.3", "dc-152-p15/4.7", "dc-log-p8/p8r2-3.15"], open [];
    with_both_settings_a_held_paste_is_a_key: "clip.hold_paste",
        [Moment::Picking("paste") => |ipad| {
            if sends_control(ipad) {
                is_taken_for_a_chord(ipad);
            }
        },],
        fails ["dc-152-p15/4.7", "dc-log-p8/p8r2-3.15"], open [];
    command_c_copies_nothing: "clip.plain",
        [Moment::Pressing("c") => forgets_the_selection,],
        fails ["dc-log-p8/p8r1-1.11", "dc-log-p8/p8r1-1.8", "dc-log-p8/p8r1-1.5", "dc-log-p8/p8r2-3.15"],
        open [];
    command_c_copies_although_it_is_control_c: "clip.plain",
        [Moment::Released("c") => |ipad| {
            if sends_control(ipad) {
                copies(ipad);
            }
        },],
        fails ["dc-log-p8/p8r1-1.1", "dc-log-p8/p8r2-3.15"], open [];
    ipados_copies_although_it_is_control_c: "clip.plain",
        [Moment::Released("c") => |ipad| {
            if sends_control(ipad) {
                recorder::says::copied_a_text();
            }
        },],
        fails ["dc-log-p8/p8r1-1.1", "dc-log-p8/p8r2-3.15"], open [];
    a_paste_comes_after_every_v: "clip.plain",
        [Moment::Released("v") => |ipad| pastes(ipad, "clip-b"),],
        fails [
            "dc-log-p8/p8r1-1.12", "dc-log-p8/p8r1-1.9", "dc-log-p8/p8r1-1.6", "dc-log-p8/p8r1-1.2",
            "dc-log-p8/p8mod.15", "dc-log-p8/p8mod.21", "dc-log-p8/p8mod.3", "dc-log-p8/p8mod.9",
            "dc-log-p8/p8r2-3.15",
        ], open [];
    the_pasteboard_is_read_for_control_v: "clip.plain",
        [Moment::Released("v") => |ipad| {
            if sends_control(ipad) {
                reads(ipad);
            }
        },],
        fails ["dc-log-p8/p8r1-1.3", "dc-log-p8/p8mod.9", "dc-log-p8/p8r2-3.15"], open [];
    a_letter_comes_before_the_first_chord: "clip.plain",
        [Moment::Pressing("cmd") => the_first_time_a_letter_leaks,],
        fails [
            "dc-log-p8/p8mod.34", "dc-log-p8/p8r1-1.11", "dc-log-p8/p8r1-1.8", "dc-log-p8/p8r1-1.5",
            "dc-log-p8/p8r1-1.1", "dc-log-p8/p8r1-1.12", "dc-log-p8/p8r1-1.9", "dc-log-p8/p8r1-1.6",
            "dc-log-p8/p8r1-1.2", "dc-log-p8/p8mod.15", "dc-log-p8/p8mod.21", "dc-log-p8/p8mod.3",
            "dc-log-p8/p8mod.9", "dc-log-p8/p8r2-3.15",
        ], open [];
    a_letter_comes_before_the_chords_with_option: "clip.extra_option",
        [Moment::Pressing("shift") => the_first_time_a_letter_leaks,],
        fails [
            "dc-log-p8/p8mod.34", "dc-log-p8/p8mod.60", "dc-log-p8/p8mod.61", "dc-log-p8/p8mod.29",
            "dc-log-p8/p8mod.59", "dc-log-p8/p8mod.16", "dc-log-p8/p8mod.22", "dc-log-p8/p8mod.4",
            "dc-log-p8/p8mod.27", "dc-log-p8/p8mod.47", "dc-log-p8/p8mod.53", "dc-log-p8/p8mod.26",
            "dc-log-p8/p8mod.28", "dc-log-p8/p8mod.17", "dc-log-p8/p8mod.23", "dc-log-p8/p8mod.5",
            "dc-log-p8/p8mod.11", "dc-log-p8/p8mod.30", "dc-log-p8/p8mod.31",
        ], open [];
    a_chord_copies_that_is_none_of_yebisus: "clip.extra_option",
        [Moment::Released("c") => copies,],
        fails [
            "dc-log-p8/p8mod.60", "dc-log-p8/p8mod.61", "dc-log-p8/p8mod.29", "dc-log-p8/p8mod.59",
            "dc-log-p8/p8mod.16", "dc-log-p8/p8mod.22", "dc-log-p8/p8mod.4", "dc-log-p8/p8mod.27",
            "dc-log-p8/p8mod.17", "dc-log-p8/p8mod.23", "dc-log-p8/p8mod.5", "dc-log-p8/p8mod.11",
            "dc-log-p8/p8mod.30", "dc-log-p8/p8mod.31",
        ], open [];
    ipados_copies_by_itself: "clip.extra_option",
        [Moment::Released("c") => |_| recorder::says::copied_a_text(),],
        fails [
            "dc-log-p8/p8mod.60", "dc-log-p8/p8mod.61", "dc-log-p8/p8mod.29", "dc-log-p8/p8mod.59",
            "dc-log-p8/p8mod.16", "dc-log-p8/p8mod.22", "dc-log-p8/p8mod.4", "dc-log-p8/p8mod.27",
            "dc-log-p8/p8mod.17", "dc-log-p8/p8mod.23", "dc-log-p8/p8mod.5", "dc-log-p8/p8mod.11",
            "dc-log-p8/p8mod.30", "dc-log-p8/p8mod.31",
        ], open [];
    option_is_lost_on_the_way: "clip.extra_option",
        [Moment::Released("v") => |ipad| {
            reads(ipad);
            pastes(ipad, "clip-b");
        },],
        fails [
            "dc-log-p8/p8mod.47", "dc-log-p8/p8mod.53", "dc-log-p8/p8mod.26", "dc-log-p8/p8mod.28",
            "dc-log-p8/p8mod.30", "dc-log-p8/p8mod.31",
        ], open [];
    a_letter_comes_before_the_chords_with_control: "clip.extra_control",
        [Moment::Pressing("ctrl") => the_first_time_a_letter_leaks,],
        fails [
            "dc-log-p8/p8mod.34", "dc-log-p8/p8mod.49", "dc-log-p8/p8mod.55", "dc-log-p8/p8mod.37",
            "dc-log-p8/p8mod.43", "dc-log-p8/p8mod.48", "dc-log-p8/p8mod.54", "dc-log-p8/p8mod.36",
            "dc-log-p8/p8mod.42", "dc-log-p8/p8mod.50", "dc-log-p8/p8mod.56", "dc-log-p8/p8mod.38",
            "dc-log-p8/p8mod.44",
        ], open [];
    control_is_lost_on_the_way: "clip.extra_control",
        [Moment::Released("v") => |ipad| {
            reads(ipad);
            pastes(ipad, "clip-b");
        },],
        fails [
            "dc-log-p8/p8mod.49", "dc-log-p8/p8mod.55", "dc-log-p8/p8mod.37", "dc-log-p8/p8mod.43",
            "dc-log-p8/p8mod.48", "dc-log-p8/p8mod.54", "dc-log-p8/p8mod.36", "dc-log-p8/p8mod.42",
            "dc-log-p8/p8mod.50", "dc-log-p8/p8mod.56", "dc-log-p8/p8mod.38", "dc-log-p8/p8mod.44",
        ], open [];
    a_letter_comes_before_the_chords_with_fn: "clip.fn",
        [Moment::Pressing("cmd") => the_first_time_a_letter_leaks,],
        fails [
            "dc-log-p8/p8mod.34", "dc-log-p8/p8mod.18", "dc-log-p8/p8mod.51", "dc-log-p8/p8mod.52",
            "dc-log-p8/p8mod.12", "dc-log-p8/p8mod.45", "dc-log-p8/p8mod.46",
        ], open [];
    a_chord_with_fn_gives_its_result_twice: "clip.fn",
        [Moment::Released("c") => copies, Moment::Released("v") => |ipad| pastes(ipad, "clip-b"),],
        fails [
            "dc-log-p8/p8mod.18", "dc-log-p8/p8mod.51", "dc-log-p8/p8mod.52",
            "dc-log-p8/p8mod.12", "dc-log-p8/p8mod.45", "dc-log-p8/p8mod.46",
        ], open [];
    the_path_is_typed_twice: "clip.screenshot",
        [Moment::Released("v") => |ipad| {
            ipad.until(|ipad| ipad.arrived() > 1);
            pastes(ipad, "/practice/paste.png");
        },],
        fails ["dc-p11-154/154-1.9", "dc-p11-154/154-1.4", "dc-p11-154/154-1.5"], open [];
    a_part_of_the_picture_is_pasted: "clip.screenshot",
        [Moment::Pressing("v") => |ipad| ipad.puts_an_image(300, 300),],
        fails ["dc-p11-154/154-1.9"], open [];
    a_letter_passes_the_settings: "clip.settings",
        [Moment::Released("a") => |ipad| {
            if !is_asking(ipad) {
                leaks_a_letter(ipad, "a");
            }
        },],
        fails ["dc-p11-154/P11-1.24", "dc-p11-154/P11-1.25", "dc-p11-154/P11-1.22"], open [];
    a_letter_passes_the_question: "clip.settings",
        [Moment::Released("a") => |ipad| {
            if is_asking(ipad) {
                leaks_a_letter(ipad, "a");
            }
        },],
        fails ["dc-p11-154/P11-1.25", "dc-p11-154/P11-1.22"], open [];
    escape_closes_the_settings_over_the_question: "clip.settings",
        [Moment::Pressing("escape") => |ipad| ipad.app(|this, _, _| this.key_ticket = None),],
        fails ["dc-p11-154/P11-1.29", "dc-p11-154/P11-1.21", "dc-p11-154/P11-1.22"], open [];
    escape_answers_the_question: "clip.settings",
        [Moment::Pressing("escape") => |ipad| {
            if is_asking(ipad) && let Some(key) = own_key() {
                key.replace();
            }
        },],
        fails ["dc-p11-154/P11-1.25", "dc-p11-154/P11-1.29"], open [];
    escape_does_not_close_the_settings: "clip.settings",
        [Moment::Pressing("escape") => |ipad| {
            ipad.app(|this, _, _| {
                let keys = this.settings.as_mut().map(|settings| &mut settings.keys);
                if this.key_ticket.is_none() {
                    this.key_ticket = keys.and_then(|keys| keys.confirmation());
                }
            });
        },],
        fails ["dc-p11-154/P11-1.21", "dc-p11-154/P11-1.22"], open [];
    the_first_letter_behind_the_settings_is_lost: "clip.settings",
        [Moment::Pressing("e") => refuse, Moment::Released("e") => accept,],
        fails ["dc-p11-154/P11-1.22"], open [];
}
