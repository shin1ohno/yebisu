use super::PathField;
use gpui::{EntityInputHandler, TestAppContext, TextInputConfiguration};

#[gpui::test]
fn utf16_marked_text_and_retired_commit_are_local(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| PathField::new(cx));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, "/tmp/a  b-c", window, cx);
            assert_eq!(field.input.text, "/tmp/a  b-c");
            field.replace_and_mark_text_in_range(None, "変😀中", Some(1..3), window, cx);
            assert!(field.marked());
            assert_eq!(field.input.selected.end - field.input.selected.start, 2);
            let before = field.input.text.clone();
            field.retire(cx);
            field.replace_text_in_range(None, "late", window, cx);
            assert_eq!(field.input.text, before);
            assert!(!field.accepts_text_input(window, cx));
            assert!(!field.marked());
        });
    });
}

#[gpui::test]
fn oversized_replacement_is_refused_before_mutating_the_field(cx: &mut TestAppContext) {
    let (field, cx) = cx.add_window_view(|_, cx| PathField::new(cx));
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.focus.focus(window, cx);
            field.replace_text_in_range(None, "/tmp", window, cx);
            field.replace_text_in_range(None, &"x".repeat(4096), window, cx);
            assert_eq!(field.input.text, "/tmp");
            let config = field.text_input_configuration(window, cx);
            assert_eq!(config, TextInputConfiguration::default());
        });
    });
}
