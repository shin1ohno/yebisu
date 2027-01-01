use super::{
    super::{
        fake::{self, Wish, uid},
        tests::{COMPACT, WIDE, bounds, settle, tap, window},
    },
    *,
};
use gpui::TestAppContext;
use yebisu_recall::model::Place;

#[test]
fn a_mark_stays_on_its_words_after_cleaning() {
    let text = "a\u{1b}\u{202e}b 次に cargo test と打つ";
    let start = text.find("cargo").unwrap_or(0);
    let (line, range) = marked_line(text, start..start + 10);
    assert_eq!(&line[range], "cargo test");
    assert_eq!(line, "ab 次に cargo test と打つ");
    // A range that is no range of this text marks nothing and does not stop.
    let (line, range) = marked_line("短い", 1..400);
    assert_eq!((line.as_str(), range), ("", 0..0));
}

/// An imported record opens as text around the hit, with its words marked.
#[gpui::test]
fn a_record_opens_around_the_hit(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, fake) = window(cx, size);
        let place = Place {
            uid: uid(7),
            at: fake::at(50),
            seq: 200,
        };
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.open_night(super::super::Screen::Search, window, cx);
                this.open_text(place, Some("forty-two".into()), window, cx);
            });
        });
        let wishes = fake.wishes();
        assert!(
            wishes.contains(&Wish::Turn(Turn::Around {
                place,
                quote: Some("forty-two".into())
            })),
            "{wishes:?}"
        );
        assert!(cx.debug_bounds("night-text").is_none());
        fake.set_page(fake::page(fake.latest(), 400, 200, "forty-two"));
        settle(&view, cx);
        settle(&view, cx);
        let frame = bounds(cx, "night-text");
        let line = bounds(cx, "night-line-200");
        assert!(
            line.top() >= frame.top() && line.bottom() <= frame.bottom(),
            "{line:?} is not in {frame:?}"
        );

        // Earlier lines are a touch away, and the page starts at its end.
        view.update(cx, |this, cx| {
            if let Some(super::super::Above::Text(text)) = &this.shell.night.above {
                text.scroll.handle().scroll_to_top_of_item(0);
            }
            cx.notify();
        });
        settle(&view, cx);
        tap(cx, "night-text-before");
        assert_eq!(fake.wishes(), [Wish::Turn(Turn::Before)]);
        fake.set_page(fake::page(fake.latest(), 400, 9, "x"));
        settle(&view, cx);
        settle(&view, cx);
        let last = bounds(cx, "night-line-399");
        assert!(
            last.bottom() <= bounds(cx, "night-text").bottom(),
            "{last:?}"
        );
    }
}

#[gpui::test]
fn a_record_that_is_not_here_says_so(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    let place = Place {
        uid: uid(7),
        at: fake::at(50),
        seq: 1,
    };
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_night(super::super::Screen::Search, window, cx);
            this.open_text(place, None, window, cx);
        });
    });
    fake.set_page(Page {
        lines: Arc::default(),
        mark: None,
        ..fake::page(1, 1, 0, "")
    });
    settle(&view, cx);
    assert!(cx.debug_bounds("night-text-empty").is_some());
}
