use super::*;
use gpui::{Context, IntoElement, Render, TestAppContext, div};

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

const WORDS: Face = Face::Words(FontWeight::MEDIUM);

#[test]
fn without_a_window_there_is_an_estimate() {
    TEXT.set(None);
    assert_eq!(width("abcd", 10., WORDS), 22.8);
    assert_eq!(rows("abcd", 10., WORDS, 100.), 1);
    assert_eq!(rows(&"abcd ".repeat(10), 10., WORDS, 100.), 4);
}

#[gpui::test]
fn text_is_measured_by_what_draws_it(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Empty);
    let checked = window.update(cx, |_, window, _| {
        begin(window);
        let one = width("a", 10., WORDS);
        assert!(one > 0.);
        assert!(width(&"a".repeat(40), 10., WORDS) > 20. * one);
        let long = "word ".repeat(40);
        let room = width("word word word", 10., WORDS) + 2.;
        assert!(rows(&long, 10., WORDS, room) >= 13);
        assert_eq!(rows("word", 10., WORDS, room), 1);
    });
    assert!(checked.is_ok());
}
