//! The text a person copies and pastes.
use yebisu_input::{
    Arrival, Error, Mods, Options, Why,
    trace::{
        Counted, Record,
        text::{LONGEST, VERSION},
        word::{
            Class, Count, Cursor, ENTRIES, End, Entry, Gap, Held, Id, Key, Outcome, Piece, Routed,
            Routes, Said, Script, Span, Spot, Types, Went, Which, Word,
        },
    },
};

/// The same numbers every time (splitmix64).
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % sides as u64) as usize
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.roll(from.len())]
    }
    fn flag(&mut self) -> bool {
        self.roll(2) == 1
    }
    fn count(&mut self) -> Count {
        let most = self.pick(&[2, 30, 1200]);
        Count::new(self.roll(most))
    }
    fn id(&mut self) -> Id {
        Id(self.roll(70) as u16)
    }
    fn mods(&mut self) -> Mods {
        let all = [
            Mods::SHIFT,
            Mods::CONTROL,
            Mods::ALT,
            Mods::COMMAND,
            Mods::FUNCTION,
        ];
        let picked = all.into_iter().filter(|_| self.roll(4) == 0);
        picked.fold(Mods::NONE, Mods::with)
    }
    fn which(&mut self) -> Which {
        match self.roll(3) {
            0 => Which::New,
            1 => Which::Held(self.count()),
            _ => Which::Late(self.count()),
        }
    }
    fn key(&mut self) -> Key {
        Key {
            class: self.pick(&Class::ALL),
            mods: self.mods(),
            types: match self.roll(6) {
                0 => Types::Nothing,
                1 => Types::Itself,
                2 => Types::Accent,
                3 => Types::Behind,
                _ => Types::Other(Count::new(1 + self.roll(3))),
            },
            which: self.which(),
        }
    }
    fn said(&mut self) -> Said {
        let mut said = Said {
            end: self.pick(&[End::Plain, End::Newline, End::Return]),
            ..Said::default()
        };
        for at in 0..self.roll(Said::PIECES + 1) {
            let some = |most: usize, dice: &mut Self| Count::new(1 + dice.roll(most));
            said.pieces[at] = Some(if self.flag() {
                Piece::Same(self.pick(&Held::ALL), some(40, self))
            } else {
                Piece::New(self.pick(&Script::ALL), some(Said::LONGEST, self))
            });
        }
        said
    }
    fn span(&mut self) -> Span {
        match self.roll(4) {
            0 => Span::None,
            1 => Span::Marked,
            2 => Span::Back(self.count()),
            _ => Span::At(self.count(), self.count()),
        }
    }
    fn word(&mut self) -> Word {
        match self.roll(40) {
            0 => Word::Dest(Cursor::Gone),
            1 => Word::Dest(Cursor::Expected(self.id())),
            2 => Word::Dest(Cursor::Pending(self.id())),
            3 => Word::Dest(Cursor::Live(self.id())),
            4 => Word::Layers(self.count()),
            5 => Word::Layer(self.id(), None),
            6 => Word::Layer(self.id(), Some(self.id())),
            7 => Word::Field {
                id: self.id(),
                digits: self.flag(),
                enabled: self.flag(),
            },
            8 => Word::Answer(self.id(), self.id()),
            9 => Word::Waits(self.id(), self.flag()),
            10 => Word::Reach(self.id(), self.flag()),
            11 => Word::Options(Options {
                option_is_alt: self.flag(),
                command_is_control: self.flag(),
                report_all: self.flag(),
                arrival: self.pick(&[Arrival::AnyTime, Arrival::NextTurn]),
            }),
            12 => Word::Sync,
            13 => Word::Down(self.key()),
            14 => Word::Again(self.key()),
            15 => Word::Release(self.which()),
            16 => Word::Tap(self.key()),
            17 => Word::ImePress(self.flag()),
            18 => Word::Tells,
            19 => Word::SelectIn(self.id(), self.count(), self.count()),
            20 => Word::Latch(self.mods()),
            21 => Word::ClearLatch,
            22 => Word::Insert(self.span(), self.said()),
            23 => Word::Mark(self.span(), self.said(), None),
            24 => {
                let selected = (self.count(), self.count());
                Word::Mark(self.span(), self.said(), Some(selected))
            }
            25 => Word::Unmark,
            26 => Word::Select(self.span()),
            27 => Word::See(self.flag(), self.count()),
            28 => Word::Inactive,
            29 => Word::Drains,
            30 => Word::Quiet,
            31 => Word::Focus(self.id()),
            32 => Word::Keeps(self.count()),
            33 => Word::Paste(self.id(), self.flag()),
            34 => match self.flag() {
                true => Word::PasteReady(self.id()),
                false => Word::PasteFailed(self.id()),
            },
            35 => Word::PasteText(self.id(), self.said()),
            36 => Word::Fill(self.id(), self.said()),
            37 => Word::Before(self.said()),
            38 => Word::Source,
            _ => Word::Lost(self.count()),
        }
    }
    fn entry(&mut self) -> Entry {
        let mut routes = Routes {
            armed: self.flag(),
            ..Routes::default()
        };
        for at in 0..self.roll(Routes::MOST + 1) {
            let routed = self.pick(&[Routed::Type, Routed::Run, Routed::RunAgain, Routed::Swallow]);
            routes.answers[at] = Some((routed, self.flag()));
        }
        let went = Went {
            to: match self.flag() {
                true => Spot::Term(self.id()),
                false => Spot::Field(self.id()),
            },
            letters: self.count(),
            keys: self.count(),
            more: self.flag(),
        };
        Entry {
            gap: self.pick(&Gap::ALL),
            word: self.word(),
            routes,
            answer: self.pick(&[None, Some(true), Some(false)]),
            outcome: Outcome {
                went: self.flag().then_some(went),
                refused: self.flag().then_some(self.pick(&Why::ALL)),
                asks: self.flag(),
            },
        }
    }
}

fn read(text: &str) -> Result<Record, Error> {
    text.parse()
}
fn begun(words: &str) -> String {
    format!("yebisu-input-trace/{VERSION} begin {words}")
}

#[test]
fn everything_that_can_be_written_is_read_back() {
    let mut dice = Dice(1);
    for _ in 0..300 {
        let mut record = Record::default();
        for what in Counted::ALL {
            record.counts.add(what, dice.roll(3) as u32 * 70_000);
        }
        record.start = (0..dice.roll(20)).map(|_| dice.word()).collect();
        record.entries = (0..dice.roll(60)).map(|_| dice.entry()).collect();
        let text = record.to_string();
        assert!(text.is_ascii());
        assert_eq!(read(&text).as_ref(), Ok(&record), "{text}");
        // A chat can break lines anywhere between words, or join them.
        let joined = text.split_whitespace().collect::<Vec<_>>().join("\r\n\t ");
        assert_eq!(read(&joined), Ok(record));
    }
}

#[test]
fn a_line_is_short_enough_to_paste() {
    let mut dice = Dice(2);
    let record = Record {
        entries: (0..ENTRIES).map(|_| dice.entry()).collect(),
        ..Record::default()
    };
    let text = record.to_string();
    let long = text.lines().filter(|line| line.len() > 100).count();
    // One entry is never broken.
    assert!(long < 10, "{long} long lines");
    assert!(text.len() < LONGEST);
}

#[test]
fn another_version_and_another_text_are_no_trace() {
    let not = Err(Error::NotATrace { version: VERSION });
    for text in [
        "",
        "   \n",
        "begin",
        "yebisu-input-trace begin",
        "yebisu-input-trace/ begin",
        "yebisu-input-trace/2 begin",
        "yebisu-input-trace/01x begin",
        "Yebisu-input-trace/1 begin",
        "{\"entries\": []}",
    ] {
        assert_eq!(read(text), not, "{text}");
    }
    assert_eq!(read("yebisu-input-trace/1"), Err(Error::NoEntries));
    assert_eq!(read("yebisu-input-trace/1 see:0"), Err(Error::NoEntries));
}

#[test]
fn an_unknown_word_is_refused_and_not_repeated() {
    let words = [
        "keys:letter",
        "key",
        "key:",
        "key:Letter",
        "key:letter/",
        "key:letter/z",
        "key:letter/cc",
        "key:letter~~",
        "key:letter~^",
        "key:letter^1",
        "key:letter^0",
        "key:letter^x",
        "key:letter^^^",
        "key:~letter",
        "key:letter:x1",
        "key:letter:h",
        "key:letter:h1:h2",
        "key:letter=",
        "key:letter=yes",
        "key:letter=y=n",
        "key:letter>",
        "key:letter>x1",
        "key:letter>t",
        "key:letter>t1.",
        "key:letter>t1#",
        "key:letter>t1.1000",
        "key:letter!",
        "key:letter!unheard_of",
        "key:letter!input_refused_no_cursor",
        "key:letter|",
        "key:letter|x",
        "key:letter|t**",
        "key:letter|ttttttttt",
        "key:letter??",
        "9key:letter",
        "44key:letter",
        "live",
        "live:1",
        "live:t",
        "live:t-1",
        "live:t+1",
        "live:t99999",
        "live:t123456",
        "live:t1:t2",
        "gone:t1",
        "surface:f1",
        "field:f1:on",
        "field:f1:off:digits",
        "options:",
        "options:x",
        "insert:-",
        "insert:-:",
        "insert:-:latin",
        "insert:-:0latin",
        "insert:-:100latin",
        "insert:-:1klingon",
        "insert:-:m0",
        "insert:-:m",
        "insert:-:z1",
        "insert:-:cr+1latin",
        "insert:-:1latin+1latin+1latin+1latin+1latin+1latin+1latin",
        "insert:x:0",
        "insert:back:0",
        "insert:1+:0",
        "insert:1-2:0",
        "mark:-:0:marked",
        "mark:-:0:1+1:2+2",
        "see",
        "see:1:gone",
        "see:1000",
        "quiet:maybe",
        "quiet:ran",
        "tells:y",
        "control",
        "forwarded",
        "caret",
        "caret:f1",
        "caret:f1:back2",
        "caret:1+0",
        "lost",
        "begin",
        "yebisu-input-trace/1",
        "input_text_dropped=1",
        "に",
        "２see:1",
        "see:１",
        "\u{0}",
        "see:1\u{0}",
        "see:1\u{200b}",
    ];
    for word in words {
        let refused = read(&begun(&format!("see:0 {word} see:0")));
        assert_eq!(refused, Err(Error::UnknownWord { at: 4 }), "{word}");
        let Err(error) = refused else { return };
        assert!(error.to_string().is_ascii());
    }
    for word in [
        "input_unheard_of=1",
        "input_text_dropped=",
        "input_text_dropped=-1",
        "x=1",
    ] {
        let text = format!("yebisu-input-trace/1 {word} begin");
        assert_eq!(read(&text), Err(Error::UnknownWord { at: 2 }), "{word}");
    }
}

#[test]
fn a_text_without_end_is_not_read() {
    let full = "see:0 ".repeat(ENTRIES + 1);
    assert_eq!(
        read(&begun(&full)).map(|one| one.entries.len()),
        Ok(ENTRIES + 1)
    );
    let more = begun(&(full + "see:0"));
    assert!(matches!(read(&more), Err(Error::TraceTooLong { .. })));
    let start = format!("yebisu-input-trace/1 {} begin", "see:0 ".repeat(600));
    assert!(matches!(read(&start), Err(Error::TraceTooLong { .. })));
    let blank = begun(&" ".repeat(LONGEST));
    assert!(matches!(read(&blank), Err(Error::TraceTooLong { .. })));
    // As long as it may be, and one word.
    let word = "yebisu-input-trace/1 begin ".to_owned() + &"1".repeat(60_000);
    assert_eq!(read(&word), Err(Error::UnknownWord { at: 3 }));
}

/// Text that is nearly right must not end the program.
#[test]
fn a_broken_text_is_refused_or_read() {
    let mut dice = Dice(3);
    let mut refused = 0;
    for _ in 0..3000 {
        let record = Record {
            start: vec![dice.word()],
            entries: (0..6).map(|_| dice.entry()).collect(),
            ..Record::default()
        };
        let mut chars: Vec<char> = record.to_string().chars().collect();
        for _ in 0..1 + dice.roll(3) {
            let at = dice.roll(chars.len());
            match dice.roll(3) {
                0 => drop(chars.remove(at)),
                1 => chars.insert(at, dice.pick(&[':', '+', '9', '*', 'é', '\u{0}', '=', '~'])),
                _ => chars[at] = dice.pick(&['0', 't', '#', '.', '𝟗', '|', '!', '/']),
            }
        }
        let text: String = chars.into_iter().collect();
        refused += usize::from(read(&text).is_err());
    }
    assert!(refused > 1500, "{refused}");
}
