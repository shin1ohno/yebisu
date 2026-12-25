//! Shell line editing chords in the Name and SSH options fields (#196).
use super::{name_field::NameField, options_field::OptionsField};
use crate::input::tests::line_edit::check_field;
use gpui::TestAppContext;

#[gpui::test]
fn issue_196_name_and_options_edit_with_control_chords(cx: &mut TestAppContext) {
    check_field(cx, |cx| NameField::new(None, cx), NameField::focus_handle);
    check_field(
        cx,
        |cx| OptionsField::new(String::new(), cx),
        OptionsField::focus_handle,
    );
}
