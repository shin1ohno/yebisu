//! Types secrets through every call and looks for them.
use std::{
    collections::{BTreeSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};

use yebisu_input::{
    Accept, Arrival, Dest, Field, FieldId, Keymap, Layer, LayerId, Mods, Native, NoKeys, Options,
    Recorder, Route, Stroke, Where, World,
    trace::{Record, word::Gap},
};

/// What is typed, and the names of what is on the screen.
struct Secrets {
    letters: [&'static str; 4],
    digit: &'static str,
    sign: &'static str,
    accent: &'static str,
    kana: &'static str,
    han: &'static str,
    hangul: &'static str,
    /// The first three of the five jamo of `hangul`.
    part: &'static str,
    emoji: &'static str,
    phrase: &'static str,
    /// Two syllables of Pinyin.
    pinyin: [&'static str; 2],
    terminals: [&'static str; 2],
}

const ONE: Secrets = Secrets {
    letters: ["ő", "Ŧ", "ŋ", "ẘ"],
    digit: "\u{ff17}",
    sign: "\u{a7}",
    accent: "\u{b4}",
    kana: "ぬ",
    han: "鬱",
    hangul: "뷁",
    part: "붸",
    emoji: "🦀",
    phrase: "ζηθЖぬ鬱🦀ď",
    pinyin: ["ňĩ", "ĥæő"],
    terminals: ["ホスト:ψ1", "ホスト:ψ2"],
};
/// The same structure and nothing else in common. ASCII, as most is.
const OTHER: Secrets = Secrets {
    letters: ["q", "Z", "k", "x"],
    digit: "7",
    sign: "%",
    accent: "~",
    kana: "ケ",
    han: "山",
    hangul: "괅",
    part: "과",
    emoji: "😀",
    phrase: "pa sケ山😀d",
    pinyin: ["ni", "hao"],
    terminals: ["gate.example.com pane 9", "gate.example.com pane 3"],
};

const NAME: FieldId = FieldId(31);
const PORT: FieldId = FieldId(47);

/// The second key of a chord runs a command, any other key types.
#[derive(Default)]
struct Chords {
    armed: bool,
}
impl Keymap for Chords {
    type Command = &'static str;
    fn route(&mut self, _: Where, stroke: &Stroke) -> Route<&'static str> {
        if std::mem::take(&mut self.armed) {
            Route::Run("a command of the app")
        } else if stroke.mods.only(Mods::FUNCTION) {
            self.armed = true;
            Route::Swallow
        } else {
            Route::Type
        }
    }
    fn armed(&self) -> bool {
        self.armed
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}

type Core = Recorder<&'static str>;

fn world(secrets: &Secrets) -> World<&'static str> {
    World {
        dest: Dest::Live(secrets.terminals[0]),
        reach: vec![secrets.terminals[1]],
        ..World::default()
    }
}

fn open(mut world: World<&'static str>, digits: bool) -> World<&'static str> {
    let line = Field::line(NAME, 640);
    let port = Field {
        accept: Accept::Digits,
        enabled: !digits,
        ..Field::line(PORT, 640)
    };
    world.layers.push(Layer {
        id: LayerId(9),
        fields: vec![line, port],
        start: Some(NAME),
    });
    world
}

fn see(core: &mut Core, responder: bool, keys_down: usize) {
    core.observe::<()>(Native {
        responder,
        keys_down,
    });
}

/// UIKit had everything said, and says no more.
fn quiet(core: &mut Core) {
    for _ in 0..3 {
        core.drains();
        core.quiet(&mut NoKeys);
        core.tells();
    }
}

/// Every method of the core that can change it, most of them with a secret.
fn type_everything(secrets: &Secrets) -> Core {
    let mut core = Core::default();
    let keys = &mut Chords::default();
    let [one, two, three, four] = secrets.letters;
    core.sync(world(secrets), keys);
    // Keys: typed, held, released, as chords, with each modifier.
    for text in [one, two, secrets.digit, secrets.sign, secrets.accent] {
        see(&mut core, true, 1);
        let stroke = Stroke::typing(text, text);
        core.key_down(&stroke, false, keys);
        core.key_down(&stroke, true, keys);
        core.key_up::<()>(text);
        see(&mut core, true, 0);
        for mods in [Mods::CONTROL, Mods::ALT, Mods::COMMAND, Mods::FUNCTION] {
            core.key_down(&Stroke::new(text, mods), false, keys);
            core.key_up::<()>(text);
        }
        core.tap(&stroke, keys);
    }
    core.toggle_latch::<()>(Mods::CONTROL);
    core.key_down(&Stroke::typing(three, three), false, keys);
    core.key_up::<()>("never pressed");
    core.toggle_latch::<()>(Mods::ALT);
    core.clear_latch();
    // Compositions: marked, extended, shortened, repeated, committed whole,
    // in part and with other text.
    let texts = [secrets.kana, secrets.han, secrets.emoji, secrets.phrase];
    for text in texts {
        core.ime_press(false, keys);
        core.mark(None, text, Some(0..1), keys);
        let longer = format!("{text}{four}");
        core.mark(None, &longer, None, keys);
        core.mark(None, text, None, keys);
        core.mark(None, two, None, keys);
        let marked = core.document().and_then(|document| document.marked());
        core.insert(marked, text, keys);
        core.insert(None, text, keys);
        core.mark(None, &longer, None, keys);
        core.unmark(keys);
        core.insert(None, &format!("{one}\r"), keys);
        core.insert(None, &format!("{two}\n"), keys);
        quiet(&mut core);
    }
    // A dead key, twice, and a letter with its accent on it and behind it.
    for (key, text) in [(one, two), (one, three)] {
        for behind in [text.to_owned(), format!("{}{text}", secrets.accent)] {
            for typed in [None, Some(secrets.accent), Some(behind.as_str())] {
                see(&mut core, true, 0);
                see(&mut core, true, 1);
                let dead = typed.is_none_or(|text| text == secrets.accent);
                let key = if dead { secrets.accent } else { key };
                let mut stroke = Stroke::new(key, Mods::NONE);
                stroke.text = typed.map(Into::into);
                core.key_down(&stroke, false, keys);
                core.key_up::<()>(&stroke.key);
            }
            quiet(&mut core);
        }
    }
    // Pinyin, with the gaps that are drawn between its syllables.
    let [first, second] = secrets.pinyin;
    let gapped = format!("{first}\u{2006}{second}");
    let end = first.char_indices().next_back().map_or(0, |(at, _)| at);
    let moved = format!("{}\u{2006}{}", &first[..end], &first[end..]);
    for text in [first, &gapped, &moved, &gapped] {
        core.mark(None, text, None, keys);
    }
    core.insert(None, &gapped.replace('\u{2006}', ""), keys);
    // A latch takes the letter, and UIKit goes on with it.
    core.toggle_latch::<()>(Mods::CONTROL);
    core.mark(None, two, None, keys);
    core.mark(None, &format!("{two}{three}"), None, keys);
    core.unmark(keys);
    quiet(&mut core);
    // A commit in parts.
    core.mark(None, secrets.phrase, None, keys);
    let part = secrets.phrase.chars().next().unwrap_or_default();
    core.insert(None, &part.to_string(), keys);
    core.mark(None, &secrets.phrase[part.len_utf8()..], None, keys);
    core.unmark(keys);
    quiet(&mut core);
    core.keep_syllables(5);
    // Korean, taken back and written again.
    core.insert(None, secrets.hangul, keys);
    core.select(0..1);
    core.insert(Some(0..1), "", keys);
    core.insert(None, secrets.part, keys);
    core.insert(None, secrets.hangul, keys);
    // The syllable before it as well, which the program has.
    core.insert(None, secrets.part, keys);
    core.select(1..3);
    core.insert(Some(1..3), "", keys);
    core.insert(None, secrets.hangul, keys);
    // Into a field with a composition open, and back.
    core.mark(None, secrets.phrase, None, keys);
    core.sync(open(world(secrets), true), keys);
    core.mark(None, &format!("{}{one}", secrets.phrase), None, keys);
    core.insert(None, secrets.phrase, keys);
    quiet(&mut core);
    core.set_text(NAME, secrets.phrase);
    core.select_in::<()>(NAME, 2..4);
    core.paste_text::<()>(NAME, secrets.phrase);
    core.key_down(&Stroke::typing(four, four), false, keys);
    core.key_down(&Stroke::new("a", Mods::COMMAND), false, keys);
    core.key_down(&Stroke::new("c", Mods::COMMAND), false, keys);
    core.focus(PORT, keys);
    core.insert(None, secrets.digit, keys);
    core.insert(None, secrets.phrase, keys);
    core.blur(keys);
    core.sync(open(world(secrets), false), keys);
    core.focus(NAME, keys);
    core.mark(None, secrets.kana, None, keys);
    see(&mut core, false, 1);
    core.inactive::<()>();
    // The world: asked for, answered, waited for, gone.
    core.sync(
        World {
            dest: Dest::Expected(7_777_777),
            waits: vec![5_555_555],
            options: Options {
                report_all: true,
                option_is_alt: true,
                ..Options::default()
            },
            ..world(secrets)
        },
        keys,
    );
    core.insert(None, secrets.phrase, keys);
    core.paste::<()>(3_333_333, false);
    core.key_down(&Stroke::typing(one, one), false, keys);
    core.sync(
        World {
            dest: Dest::Pending(secrets.terminals[1]),
            answers: vec![(7_777_777, secrets.terminals[1])],
            reach: vec![secrets.terminals[0]],
            ..World::default()
        },
        keys,
    );
    core.paste_ready::<()>(3_333_333);
    core.paste::<()>(4_444_444, true);
    core.paste_failed::<()>(4_444_444);
    core.insert(None, secrets.phrase, keys);
    // Composed, refused aloud, and said again.
    core.mark(None, secrets.phrase, None, keys);
    core.sync(World::default(), keys);
    core.insert(None, secrets.phrase, keys);
    // On a Mac UIKit has the dead key, and brings both at once.
    core.sync(
        World {
            options: Options {
                arrival: Arrival::NextTurn,
                ..Options::default()
            },
            ..world(secrets)
        },
        keys,
    );
    quiet(&mut core);
    let mut dead = Stroke::new(secrets.accent, Mods::NONE);
    for text in [None, Some(one)] {
        see(&mut core, true, 0);
        see(&mut core, true, 1);
        dead.key = text.unwrap_or(secrets.accent).into();
        dead.text = text.map(Into::into);
        core.key_down(&dead, false, keys);
    }
    core.insert(None, &format!("{}{one}", secrets.accent), keys);
    core
}

/// The time between two calls is not what is typed, and differs.
fn timeless(core: &Core) -> Record {
    let mut record = core.trace().record();
    for entry in &mut record.entries {
        entry.gap = Gap::None;
    }
    record
}

fn hashes(value: &(impl Hash + ?Sized)) -> [String; 3] {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    let hash = hasher.finish();
    [hash.to_string(), format!("{hash:x}"), format!("{hash:X}")]
}

#[test]
fn no_secret_and_no_hash_of_one_is_in_the_trace() {
    let core = type_everything(&ONE);
    let text = core.trace().record().to_string();
    let debug = format!("{:?} {core:?} {:?}", core.trace(), core.trace().record());
    assert!(text.is_ascii(), "{text}");
    assert!(debug.is_ascii());
    let [one, two, three, four] = ONE.letters;
    let secrets = [
        one,
        two,
        three,
        four,
        ONE.digit,
        ONE.sign,
        ONE.accent,
        ONE.kana,
        ONE.han,
        ONE.hangul,
        ONE.part,
        ONE.emoji,
        ONE.phrase,
        ONE.pinyin[0],
        ONE.pinyin[1],
        ONE.terminals[0],
        ONE.terminals[1],
    ];
    let mut looked = 0;
    for secret in secrets {
        let mut forms: Vec<String> = hashes(secret).into();
        forms.push(secret.into());
        forms.extend(hashes(&secret.to_owned()));
        for char in secret.chars().filter(|char| !char.is_ascii()) {
            forms.push(char.into());
            forms.extend(hashes(&char));
            forms.extend(hashes(&u32::from(char)));
            // The character as a number, as any encoder would write it.
            forms.push(u32::from(char).to_string());
            forms.push(format!("{:x}", u32::from(char)));
            forms.push(char.escape_unicode().to_string());
        }
        // Three digits can be a count.
        for form in forms
            .iter()
            .filter(|form| form.len() > 3 || !form.is_ascii())
        {
            looked += 1;
            assert!(!text.contains(form), "{form} of {secret} in {text}");
            assert!(!debug.contains(form), "{form} of {secret} in Debug");
        }
    }
    assert!(looked > 200, "{looked}");
    for number in ["7777777", "5555555", "3333333", "4444444"] {
        assert!(!text.contains(number) && !debug.contains(number));
    }
}

/// The strongest form of it: whoever has the trace cannot tell which of two
/// texts of the same structure was typed.
#[test]
fn other_secrets_leave_the_same_trace() {
    let (one, other) = (type_everything(&ONE), type_everything(&OTHER));
    let (one, other) = (timeless(&one), timeless(&other));
    let words = |record: &Record| -> Vec<String> {
        record.entries.iter().map(ToString::to_string).collect()
    };
    for (at, (one, other)) in words(&one).iter().zip(words(&other)).enumerate() {
        assert_eq!(*one, other, "entry {at}");
    }
    assert_eq!(one, other);
    assert_eq!(one.to_string(), other.to_string());
    assert_eq!(format!("{one:?}"), format!("{other:?}"));
}

/// Were a call missing above, the tests would say nothing about it.
#[test]
fn every_call_was_made() {
    let record = type_everything(&ONE).trace().record();
    let heads: BTreeSet<String> = record
        .entries
        .iter()
        .map(|entry| {
            let word = entry.word.to_string();
            word.split(':').next().unwrap_or_default().to_owned()
        })
        .collect();
    let calls = [
        "again",
        "answer",
        "blur",
        "caret",
        "drains",
        "expected",
        "field",
        "fill",
        "focus",
        "keeps",
        "gone",
        "ime",
        "inactive",
        "insert",
        "key",
        "latch",
        "live",
        "mark",
        "options",
        "owed",
        "paste",
        "paste-text",
        "pasted",
        "pending",
        "quiet",
        "reach",
        "see",
        "select",
        "shown",
        "surface",
        "surfaces",
        "tap",
        "tells",
        "unlatch",
        "unmark",
        "up",
    ];
    // And so was every way to tell what is there already.
    let text = record.to_string();
    for piece in [
        "^+", "^^", "letter^=", ":a1+", ":b5", ":c", ":g1", ":m1", ":o", ":r", ":t3", ":v1+",
        "+1gap+", "+1latin", "+cr", "+nl",
    ] {
        assert!(text.contains(piece), "{piece} in {text}");
    }
    let missing: Vec<_> = calls
        .iter()
        .filter(|call| !heads.contains(**call))
        .collect();
    assert!(missing.is_empty(), "{missing:?} in {heads:?}");
}

/// Nothing in an entry owns or borrows anything.
#[test]
fn an_entry_is_plain_numbers() {
    fn plain<T: Copy + 'static>() -> usize {
        size_of::<T>()
    }
    assert!(plain::<yebisu_input::trace::word::Entry>() <= 96);
}
