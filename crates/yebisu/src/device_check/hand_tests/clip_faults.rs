//! What goes wrong on purpose in the stage `clip`.
use super::{
    faults::{faults, send},
    ipad::Moment,
};
use sheprd_client::protocol::ClientPaneInputEvent;

fn pastes(text: &str) -> ClientPaneInputEvent {
    ClientPaneInputEvent::Paste(text.into())
}

faults! {
    a_menu_paste_comes_twice: "clip.edit_menu",
        [Moment::Picked("paste") => |ipad| send(ipad, pastes("menu-hard")),],
        fails ["dc-menu-inactive/153-2.5"], open [];
}
