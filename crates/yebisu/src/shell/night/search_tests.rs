use super::{
    super::{
        Screen,
        fake::{self, Fake, NOW, Wish},
        field::QueryField,
        search_view::{ROW, cut},
        tests::{COMPACT, WIDE, bounds, open, settle, tap, window},
    },
    *,
};
use crate::recordings::pages::Turn;
use gpui::{
    Bounds, EntityInputHandler, Pixels, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext,
    TouchPhase, VisualTestContext, point, px,
};
use std::time::Duration;

/// The latest query and its number.
fn asked(fake: &Fake) -> Option<(String, u64)> {
    fake.wishes().into_iter().rev().find_map(|wish| match wish {
        Wish::Search(query, _, generation) => Some((query, generation)),
        _ => None,
    })
}

fn field(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Entity<QueryField> {
    view.read_with(cx, |this, _| this.shell.night.search.field().cloned())
        .unwrap_or_else(|| panic!("no field"))
}

fn compose(view: &Entity<Smoke>, cx: &mut VisualTestContext, words: &str) {
    let field = field(view, cx);
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, words, None, window, cx);
        });
    });
    cx.run_until_parked();
}

/// Types and lets the made-up search answer.
fn search(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    fake: &Fake,
    words: &str,
    count: usize,
) {
    cx.simulate_input(words);
    let (query, generation) = asked(fake).unwrap_or_else(|| panic!("nothing was asked"));
    assert_eq!(query, words);
    fake.set_found(fake::found(words, generation, count, true));
    settle(view, cx);
}

/// Results come while a word is being converted, and Return belongs to the
/// conversion.
#[gpui::test]
fn kana_that_are_not_converted_yet_are_searched_for(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    let _ = fake.wishes();
    let typed = [
        // The very first key, then kana with the next key's letter behind it.
        ("k", Some("k")),
        ("か", Some("か")),
        ("かn", None),
        ("かん", Some("かん")),
        ("かんｓ", None),
        ("かんさ", Some("かんさ")),
        ("監査", Some("監査")),
    ];
    for (marked, query) in typed {
        compose(&view, cx, marked);
        assert_eq!(
            asked(&fake).map(|(query, _)| query).as_deref(),
            query,
            "{marked}"
        );
    }
    let field = field(&view, cx);
    cx.simulate_keystrokes("enter escape up left backspace");
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(this.night_open(), "Escape closed the search");
        assert!(this.shell.night.above.is_none(), "Return opened a hit");
    });
    field.read_with(cx, |field, _| assert_eq!(field.text(), "監査"));
    // Committed: the same words again are no new query, more of them are.
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "監査", window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(asked(&fake), None);
    cx.simulate_input("ログ");
    assert_eq!(
        asked(&fake).map(|(query, _)| query).as_deref(),
        Some("監査ログ")
    );
    // Now the keys are the screen's.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.read_with(cx, |this, _| assert!(!this.night_open()));
}

/// The candidate window stands at the words as they are painted: UIKit gets
/// the coordinates of the frame on the screen, or none.
#[gpui::test]
fn candidates_stand_at_the_painted_words(cx: &mut TestAppContext) {
    for size in [WIDE, COMPACT] {
        let (view, cx, _) = window(cx, size);
        open(&view, cx, Screen::Search);
        let field = field(&view, cx);
        let place = |cx: &mut VisualTestContext, range: std::ops::Range<usize>| {
            cx.update(|window, cx| {
                field.update(cx, |field, cx| {
                    field.bounds_for_range(range, Bounds::default(), window, cx)
                })
            })
        };
        let frame = bounds(cx, "night-query");
        cx.simulate_input("abc");
        compose(&view, cx, "かんじ");
        let inside = |at: Bounds<Pixels>| {
            assert!(at.is_contained_within(&frame), "{at:?} is not in {frame:?}");
            at
        };
        let first = inside(place(cx, 3..4).unwrap_or_else(|| panic!("no place")));
        let whole = inside(place(cx, 3..6).unwrap_or_else(|| panic!("no place")));
        let before = place(cx, 0..3).unwrap_or_else(|| panic!("no place"));
        assert_eq!(first.origin, whole.origin);
        assert!(whole.size.width > first.size.width);
        assert_eq!(before.right(), whole.left());

        // What is being converted is underlined, exactly there; the rest not.
        let lines = cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_underlines()
                .iter()
                .map(|line| {
                    let left = line.bounds.origin.x.as_f32() / scale;
                    (left, left + line.bounds.size.width.as_f32() / scale)
                })
                .collect::<Vec<_>>()
        });
        let left = lines.iter().map(|line| line.0).fold(f32::MAX, f32::min);
        let right = lines.iter().map(|line| line.1).fold(0., f32::max);
        assert!(
            (left - f32::from(whole.left())).abs() < 1.5,
            "{lines:?} {whole:?}"
        );
        assert!(
            (right - f32::from(whole.right())).abs() < 1.5,
            "{lines:?} {whole:?}"
        );

        // Text longer than the field: the place scrolls with the words.
        compose(&view, cx, &"漢字".repeat(120));
        let end = place(cx, 240..243).unwrap_or_else(|| panic!("no place"));
        assert!(
            end.right() <= frame.right() && end.left() >= frame.left(),
            "{end:?} is not in {frame:?}"
        );
        // Changed and not yet painted: no answer is better than a wrong one.
        let answer = cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "字", None, window, cx);
                field.bounds_for_range(3..4, Bounds::default(), window, cx)
            })
        });
        assert_eq!(answer, None);
    }
}

#[gpui::test]
fn the_field_edits_like_any_other(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    let field = field(&view, cx);
    let text = |cx: &mut VisualTestContext| field.read_with(cx, |field, _| field.text().to_owned());
    cx.simulate_input("監査 log");
    cx.simulate_keystrokes("backspace left left backspace");
    assert_eq!(text(cx), "監査lo");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
        "a\nb\u{1b}\u{202e}c\t".into(),
    ));
    cx.simulate_keystrokes("cmd-a cmd-v");
    assert_eq!(text(cx), "a bc");
    cx.simulate_keystrokes("cmd-a cmd-x");
    assert_eq!(text(cx), "");
    // UIKit's own selection, and a length nobody types.
    cx.simulate_input("漢字かな");
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.set_selected_text_range(1..3, window, cx);
            field.replace_text_in_range(None, "x", window, cx);
            field.replace_text_in_range(None, &"y".repeat(5_000), window, cx);
        });
    });
    assert_eq!(text(cx), "漢xな");
    let _ = asked(&fake);
    tap(cx, "night-query-clear");
    assert_eq!(text(cx), "");
    assert_eq!(asked(&fake).map(|(query, _)| query).as_deref(), Some(""));
}

/// Ten thousand hits are laid out as cheaply as twenty.
#[gpui::test]
fn only_the_hits_on_the_screen_are_laid_out(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    search(&view, cx, &fake, "cargo", 10_000);
    let drawn = |cx: &mut VisualTestContext| -> Vec<usize> {
        (0..10_000)
            .filter(|row| {
                let selector: &'static str = format!("night-hit-{row}").leak();
                cx.debug_bounds(selector).is_some()
            })
            .collect()
    };
    let list = bounds(cx, "night-hits");
    let fits = (f32::from(list.size.height) / ROW).ceil() as usize;
    let rows = drawn(cx);
    assert_eq!(rows.first(), Some(&0));
    assert!(rows.len() <= fits + 2, "{} rows for {fits}", rows.len());
    assert_eq!(bounds(cx, "night-hit-1").size.height, px(ROW));
    // A finger moves it, and the last one is reachable.
    cx.simulate_event(ScrollEvent {
        position: list.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-3_000.))),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Touch,
        ..ScrollEvent::default()
    });
    cx.run_until_parked();
    let rows = drawn(cx);
    assert_eq!(rows.first(), Some(&50));
    assert!(rows.len() <= fits + 2);
    view.update(cx, |this, cx| {
        this.shell
            .night
            .search
            .list
            .scroll_to_item(9_999, ScrollStrategy::Bottom);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(drawn(cx).last(), Some(&9_999));
    assert_eq!(bounds(cx, "night-hit-9999").bottom(), list.bottom());
}

#[gpui::test]
fn a_hit_opens_its_place_with_the_words_marked(cx: &mut TestAppContext) {
    for (size, row, replayable) in [(WIDE, 3, true), (COMPACT, 6, false)] {
        let (view, cx, fake) = window(cx, size);
        open(&view, cx, Screen::Search);
        search(&view, cx, &fake, "cargo", 60);
        let hit = fake::found("cargo", 1, 60, true).hits[row].clone();
        assert_eq!(hit.replayable, replayable);
        let selector: &'static str = format!("night-hit-{row}").leak();
        let before = bounds(cx, selector);
        tap(cx, selector);
        let quote = Some("cargo".into());
        let expected = if replayable {
            [
                Wish::Player(hit.uid),
                Wish::Command(Command::SeekPlace {
                    place: hit.place(),
                    quote,
                }),
            ]
        } else {
            [
                Wish::Pages(hit.uid),
                Wish::Turn(Turn::Around {
                    place: hit.place(),
                    quote,
                }),
            ]
        };
        assert_eq!(fake.wishes(), expected);
        // Back on the list, at the same place, and the query is remembered.
        tap(cx, "night-back");
        assert_eq!(bounds(cx, selector), before);
        tap(cx, "night-query-clear");
        settle(&view, cx);
        tap(cx, "night-recent-0");
        assert_eq!(
            asked(&fake).map(|(query, _)| query).as_deref(),
            Some("cargo")
        );
    }
}

#[gpui::test]
fn the_arrows_choose_a_hit_and_return_opens_it(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    search(&view, cx, &fake, "cargo", 60);
    cx.simulate_keystrokes("down down down up");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let hit = fake::found("cargo", 1, 60, true).hits[2].clone();
    assert_eq!(fake.wishes().first(), Some(&Wish::Player(hit.uid)));
    // The software keyboard's Return is text, not a key.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.simulate_input("\n");
    cx.run_until_parked();
    assert_eq!(fake.wishes().first(), Some(&Wish::Player(hit.uid)));
}

#[gpui::test]
fn hosts_and_time_narrow_the_list(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    // 3000 minutes: two days and two hours.
    search(&view, cx, &fake, "cargo", 3_000);
    let rows = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.shell.night.search.rows.len())
    };
    assert_eq!(rows(&view, cx), 3_000);
    tap(cx, "night-since-1");
    assert_eq!(rows(&view, cx), 1_441);
    tap(cx, "night-host-1");
    assert_eq!(rows(&view, cx), 288);
    view.read_with(cx, |this, _| {
        let search = &this.shell.night.search;
        assert!((0..288).all(|row| {
            search
                .hit(row)
                .is_some_and(|hit| &*hit.target == "me@dev-box" && NOW.since(hit.at) <= DAY_MS)
        }));
    });
    // The index is asked again, for the newest hits of all hosts can hide the
    // older ones of this one.
    let scopes: Vec<_> = fake
        .wishes()
        .into_iter()
        .filter_map(|wish| match wish {
            Wish::Search(query, scope, _) if query == "cargo" => Some(scope),
            _ => None,
        })
        .collect();
    let day = Some(Moment(NOW.0 - DAY_MS));
    assert_eq!(
        scopes,
        [
            Scope {
                target: None,
                from: day
            },
            Scope {
                target: Some("me@dev-box".into()),
                from: day
            },
        ]
    );
    tap(cx, "night-host-all");
    tap(cx, "night-since-0");
    assert_eq!(rows(&view, cx), 3_000);
    assert!(fake.wishes().contains(&Wish::Search(
        "cargo".into(),
        Scope::default(),
        view.read_with(cx, |this, _| this.night_generation()),
    )));
}

#[gpui::test]
fn the_state_of_the_search_is_said(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    let said = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
        settle(view, cx);
        view.read_with(cx, |this, _| this.search_state())
    };
    // The second host was reached last before the night.
    const LACKS: &str = " · dev-box: text up to 24 Dec 22:10 is here";
    cx.simulate_input("cargo");
    assert_eq!(said(&view, cx), "Searching…");
    let (_, generation) = asked(&fake).unwrap_or_else(|| panic!("nothing was asked"));
    let mut found = fake::found("cargo", generation, 12, false);
    fake.set_found(found.clone());
    assert_eq!(
        said(&view, cx),
        format!("12 places · searching older text…{LACKS}")
    );
    found.complete = true;
    fake.set_found(found.clone());
    assert_eq!(said(&view, cx), format!("12 places · 38 ms{LACKS}"));
    found.more = true;
    found.damaged = 2;
    fake.set_found(found.clone());
    assert_eq!(
        said(&view, cx),
        format!("The newest 12 places; there are more · 38 ms · 2 files did not read{LACKS}")
    );
    // Another choice narrows at once what is there, and asks.
    tap(cx, "night-host-1");
    assert!(said(&view, cx).starts_with("2 places · searching…"));
    tap(cx, "night-host-all");
    found.generation = view.read_with(cx, |this, _| this.night_generation());
    fake.set_found(found.clone());
    settle(&view, cx);
    // An answer to an older query changes nothing; the list stays meanwhile.
    cx.simulate_input(" t");
    found.hits = Arc::default();
    fake.set_found(found);
    assert!(said(&view, cx).contains(" · searching…"));
    view.read_with(cx, |this, _| {
        assert_eq!(this.shell.night.search.rows.len(), 12);
    });
    let mut none = fake::found("x", 0, 0, true);
    none.generation = view.read_with(cx, |this, _| this.night_generation());
    none.took = Duration::from_millis(4);
    fake.set_found(none);
    assert_eq!(said(&view, cx), format!("0 places · 4 ms{LACKS}"));
    assert!(cx.debug_bounds("night-no-hits").is_some());
}

/// Leaving the screen stops a search that still runs.
#[gpui::test]
fn closing_ends_the_search(cx: &mut TestAppContext) {
    let (view, cx, fake) = window(cx, WIDE);
    open(&view, cx, Screen::Search);
    cx.simulate_input("cargo");
    let _ = fake.wishes();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(
        asked(&fake).map(|(query, _)| query).as_deref(),
        Some(""),
        "the search goes on"
    );
    // The words are there when the screen opens again, and asked for anew.
    open(&view, cx, Screen::Search);
    assert_eq!(
        asked(&fake).map(|(query, _)| query).as_deref(),
        Some("cargo")
    );
}

#[test]
fn a_row_shows_its_match_whatever_came_before() {
    let text = format!("{}空き容量 is 3 GB", "あ".repeat(500));
    let start = 500 * 3;
    let (line, range) = cut(&text, start..start + 12, 28);
    assert_eq!(&line[range.clone()], "空き容量");
    assert_eq!(line[..range.start].chars().count(), 29);
    assert!(line.starts_with('…') && line.ends_with("is 3 GB"));
    // At the start of a line nothing is cut.
    assert_eq!(cut("cargo test", 0..5, 28), ("cargo test".into(), 0..5));
    assert_eq!(cut("   x cargo", 5..10, 3), ("…x cargo".into(), 5..10));
    // Ranges inside a character, past the end or turned around.
    let turned = std::ops::Range { start: 900, end: 1 };
    for range in [1..2, 2..900, turned, 0..0] {
        let (line, marked) = cut("あいう", range, 4);
        assert!(line.get(marked).is_some());
    }
}
