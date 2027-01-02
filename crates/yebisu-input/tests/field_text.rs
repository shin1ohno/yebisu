//! What a field takes of a text, and what it has when it refuses one.
use yebisu_input::{
    Accept, Core, Document, Effect, Field, FieldEvent, FieldId, Layer, LayerId, Mods, Native,
    NoKeys, Recorder, Stroke, Why, World,
};

const FIELD: FieldId = FieldId(1);
const OTHER: FieldId = FieldId(2);
const REFUSED: Effect<u8, ()> = Effect::Refused(Why::FieldRefused);
const CHANGED: Effect<u8, ()> = Effect::Field(FIELD, FieldEvent::Changed);

fn show(core: &mut Core<u8>, field: Field) -> Vec<Effect<u8, ()>> {
    let mut layer = Layer::with_field(LayerId(1), field);
    layer.fields.push(Field::line(OTHER, 64));
    core.sync(
        World {
            layers: vec![layer],
            ..World::default()
        },
        &mut NoKeys,
    )
}

/// A field with room for `limit` bytes, and `text` in it.
fn line(limit: usize, text: &str) -> Core<u8> {
    let mut core = Core::default();
    show(&mut core, Field::line(FIELD, limit));
    core.observe::<()>(Native {
        responder: true,
        keys_down: 0,
    });
    core.set_text(FIELD, text);
    core
}

fn port(text: &str) -> Core<u8> {
    let mut core = line(5, "");
    let accept = Accept::Digits;
    show(
        &mut core,
        Field {
            accept,
            ..Field::line(FIELD, 5)
        },
    );
    core.set_text(FIELD, text);
    core
}

/// A job that reads the field begins.
fn disable(core: &mut Core<u8>, limit: usize) -> Vec<Effect<u8, ()>> {
    let enabled = false;
    show(
        core,
        Field {
            enabled,
            ..Field::line(FIELD, limit)
        },
    )
}

/// What was done, without the wish to tell UIKit.
fn news(mut out: Vec<Effect<u8, ()>>) -> Vec<Effect<u8, ()>> {
    out.retain(|effect| *effect != Effect::AskQuiet);
    out
}

fn text(core: &Core<u8>) -> &str {
    core.field(FIELD).map_or("", Document::text)
}

fn key(core: &mut Core<u8>, key: &str, mods: Mods) -> Vec<Effect<u8, ()>> {
    let (_, out) = core.key_down(&Stroke::new(key, mods), false, &mut NoKeys);
    core.key_up::<()>(key);
    out
}

#[test]
fn a_name_that_is_too_long_can_be_shortened_and_changed() {
    let mut core = line(4, "abcdefgh");
    assert_eq!(news(core.insert(Some(7..8), "", &mut NoKeys)), [CHANGED]);
    assert_eq!(news(core.insert(Some(0..1), "x", &mut NoKeys)), [CHANGED]);
    assert_eq!(text(&core), "xbcdefg");
    assert_eq!(news(core.insert(None, "y", &mut NoKeys)), [REFUSED]);
    assert_eq!(news(core.insert(Some(0..1), "yz", &mut NoKeys)), [REFUSED]);
    assert_eq!(text(&core), "xbcdefg");
    // Composed over all of it: longer than the limit, and shorter than it was.
    core.select(0..7);
    core.mark(None, "日本", None, &mut NoKeys);
    assert!(!core.unmark(&mut NoKeys).contains(&REFUSED));
    assert_eq!(text(&core), "日本");
}

/// UIKit makes a full stop of two spaces (F36).
#[test]
fn a_full_field_takes_a_replacement_of_the_same_length() {
    let mut core = line(4, "abc ");
    assert_eq!(news(core.insert(Some(3..4), ".", &mut NoKeys)), [CHANGED]);
    assert_eq!(text(&core), "abc.");
}

#[test]
fn a_refused_composition_gives_the_selected_text_back() {
    let mut core = line(5, "abcd");
    core.select(0..4);
    core.mark(None, "n", None, &mut NoKeys);
    core.mark(None, "日本", None, &mut NoKeys);
    assert!(core.unmark(&mut NoKeys).contains(&REFUSED));
    let selected = core.field(FIELD).and_then(Document::selected_text);
    assert_eq!((text(&core), selected), ("abcd", Some("abcd")));
}

#[test]
fn a_composition_the_person_takes_back_leaves_nothing() {
    let mut core = line(5, "abcd");
    core.select(1..4);
    core.mark(None, "n", None, &mut NoKeys);
    core.mark(None, "日本", None, &mut NoKeys);
    // Escape in Japanese and Pinyin (F20).
    let out = core.mark(None, "", None, &mut NoKeys);
    assert!(!out.contains(&REFUSED));
    assert_eq!(text(&core), "a");
}

#[test]
fn a_field_that_a_job_reads_keeps_what_it_shows() {
    for (last, refused) in [("にほ", false), ("にほん", true), ("", true)] {
        let mut core = line(64, "box ");
        core.mark(None, "にほ", None, &mut NoKeys);
        disable(&mut core, 64);
        let out = core.insert(Some(4..6), last, &mut NoKeys);
        assert_eq!(text(&core), "box にほ", "{last:?}");
        assert_eq!(out.contains(&REFUSED), refused, "{last:?}");
        assert!(!core.composing());
        assert_eq!(news(core.insert(None, "x", &mut NoKeys)), [REFUSED]);
    }
}

/// The place is left instead, so no text comes with the end.
#[test]
fn a_field_that_a_job_reads_keeps_it_when_the_cursor_goes() {
    let mut core = line(64, "");
    core.mark(None, "日本", None, &mut NoKeys);
    disable(&mut core, 64);
    let mut out = core.focus(OTHER, &mut NoKeys);
    out.extend(core.quiet(&mut NoKeys));
    assert_eq!(text(&core), "日本");
    assert!(!out.contains(&REFUSED), "{out:?}");
    // The limit still counts.
    let mut core = line(5, "abcd");
    core.select(0..4);
    core.mark(None, "n", None, &mut NoKeys);
    core.mark(None, "日本", None, &mut NoKeys);
    let mut out = disable(&mut core, 5);
    out.extend(core.unmark(&mut NoKeys));
    assert!(out.contains(&REFUSED));
    assert_eq!(text(&core), "abcd");
}

/// The next jamo would take back what UIKit takes to be there.
#[test]
fn uikit_is_told_of_a_syllable_that_a_full_field_refuses() {
    let mut core = line(7, "");
    for syllable in ["가", "나"] {
        core.insert(None, syllable, &mut NoKeys);
    }
    let out = core.insert(None, "ㄷ", &mut NoKeys);
    assert_eq!(out, [REFUSED, Effect::AskQuiet]);
    assert!(core.drains());
    assert!(core.quiet(&mut NoKeys).is_empty());
    assert_eq!(text(&core), "가나");
}

#[test]
fn a_paste_drops_the_line_end_at_its_end_only() {
    for end in ["\n", "\r\n", "\n\n", "\u{2028}"] {
        let mut core = line(64, "");
        let out = news(core.paste_text(FIELD, &format!("box.example{end}")));
        assert_eq!((text(&core), &out[..]), ("box.example", &[CHANGED][..]));
        let mut core = port("");
        let out = news(core.paste_text(FIELD, &format!("8080{end}")));
        assert_eq!((text(&core), &out[..]), ("8080", &[CHANGED][..]));
    }
    for lines in ["a\nb", "a\u{2029}b\n", "a\tb"] {
        let mut core = line(64, "old");
        core.select(0..3);
        assert_eq!(news(core.paste_text(FIELD, lines)), [REFUSED]);
        assert_eq!(text(&core), "old");
    }
    let mut core = line(64, "old");
    core.select(0..3);
    assert!(core.paste_text::<()>(FIELD, "\n").is_empty());
    assert_eq!(text(&core), "old", "nothing was pasted");
}

#[test]
fn a_port_takes_a_paste_as_a_whole_or_not_at_all() {
    for (paste, port_then) in [
        (" 8080 ", Some("8080")),
        ("\u{ff18}\u{ff10}\n", Some("80")),
        ("10.1:22", None),
        ("80 80", None),
        ("80\n80", None),
        ("123456", None),
        ("port", None),
        (" ", None),
    ] {
        let mut core = port("22");
        core.select(0..2);
        let out = news(core.paste_text(FIELD, paste));
        let expected = if port_then.is_some() {
            CHANGED
        } else {
            REFUSED
        };
        assert_eq!(out, [expected], "{paste:?}");
        assert_eq!(text(&core), port_then.unwrap_or("22"), "{paste:?}");
    }
}

#[test]
fn a_port_keeps_the_digits_that_are_typed() {
    let mut core = port("");
    assert_eq!(
        news(core.insert(None, "1k", &mut NoKeys)),
        [REFUSED, CHANGED]
    );
    assert_eq!(text(&core), "1");
    core.select(0..1);
    assert_eq!(news(core.insert(None, "k", &mut NoKeys)), [REFUSED]);
    assert_eq!(news(core.insert(Some(0..1), " ", &mut NoKeys)), [REFUSED]);
    assert_eq!(text(&core), "1", "nothing takes the place of a digit");
    // Composed, in wide letters.
    core.mark(None, "\u{ff12}", None, &mut NoKeys);
    core.mark(None, "\u{ff12}\u{ff4b}", None, &mut NoKeys);
    assert!(core.unmark(&mut NoKeys).contains(&REFUSED));
    assert_eq!(text(&core), "2");
}

#[test]
fn keys_work_on_whole_characters_and_words() {
    let mut core = line(64, "tokyo\u{1f1ef}\u{1f1f5}");
    key(&mut core, "left", Mods::SHIFT);
    let out = key(&mut core, "x", Mods::COMMAND);
    assert_eq!(out[0], Effect::Copy("\u{1f1ef}\u{1f1f5}".into()));
    assert_eq!(text(&core), "tokyo");
    core.set_text(FIELD, "監視を始める");
    key(&mut core, "backspace", Mods::ALT);
    assert_eq!(text(&core), "監視を始");
    key(&mut core, "left", Mods::ALT);
    key(&mut core, "left", Mods::ALT);
    key(&mut core, "backspace", Mods::ALT);
    assert_eq!(text(&core), "を始");
}

/// The app replaces a text that UIKit typed into, and says so with `sync`,
/// though nothing else changed. What is typed next counts, and the trace has
/// the call that asked for the block.
#[test]
fn a_field_listens_again_after_the_app_replaced_its_text() {
    let mut core = Recorder::<u8>::default();
    let world = World {
        layers: vec![Layer::with_field(LayerId(1), Field::line(FIELD, 64))],
        ..World::default()
    };
    core.sync(world.clone(), &mut NoKeys);
    core.observe::<()>(Native {
        responder: true,
        keys_down: 0,
    });
    core.insert(None, "old", &mut NoKeys);
    core.set_text(FIELD, "");
    assert_eq!(core.sync(world.clone(), &mut NoKeys), [Effect::AskQuiet]);
    assert_eq!(core.sync(world, &mut NoKeys), [], "once");
    assert!(core.drains());
    core.quiet(&mut NoKeys);
    core.tells();
    core.insert(None, "new", &mut NoKeys);
    assert_eq!(text(&core), "new");
    let record = core.trace().record().to_string();
    assert_eq!(record.matches("shown").count(), 2, "{record}");
}

/// The person closed the field while れぽ was composed. The app has used that
/// or dropped it on purpose; a letter that UIKit adds later went nowhere.
#[test]
fn a_closed_field_takes_what_is_composed_along_without_a_word() {
    for more in [false, true] {
        let mut core = line(64, "");
        core.mark(None, "れぽ", None, &mut NoKeys);
        let mut all = core.sync(World::default(), &mut NoKeys);
        core.drains();
        if more {
            all.extend(core.mark(None, "れぽー", None, &mut NoKeys));
        }
        all.extend(core.quiet(&mut NoKeys));
        core.tells();
        let expected = [Effect::Refused(Why::NoCursor)];
        assert_eq!(news(all), expected[..usize::from(more)], "more: {more}");
    }
}
