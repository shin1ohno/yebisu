//! A trace as a device exports it, played in the lab: it says the same as
//! the lab does, which saw what was typed. Every trace here goes through its
//! text, so nothing but what a person can paste is played.
use yebisu_input::{
    Dest, Effect, Error, Item, NoKeys, Recorder, Why, World,
    trace::{
        Record,
        word::{Count, ENTRIES, Entry, Id, Word},
    },
};
use yebisu_input_lab::{
    fresh::Fresh,
    roam::{self, Dice},
    trace::{
        Fault, Report, play,
        play::play_with,
        runs::{Run, past, random, record},
    },
    uikit::Timing,
};

/// What a person pastes.
fn pasted(run: &Run) -> Record {
    let text = record(run).to_string();
    match text.parse() {
        Ok(record) => record,
        Err(error) => panic!("{error}: {text}"),
    }
}

fn explain(run: &Run, report: &Report) -> String {
    format!(
        "{:?}\n{}\n{}\n{:?}",
        run.steps,
        record(run),
        report.lines.join("\n"),
        report.wrong
    )
}

/// Plays `count` random runs in which the lab sees no fault, and requires
/// that the trace says so too and that the core here answers every call as
/// the one that was recorded.
fn right_runs_are_right(timing: Timing, count: usize, steps: usize) {
    let mut played = 0;
    for seed in 0..count as u64 * 2 {
        let run = random(seed, timing, steps);
        if run.fault.is_some() {
            continue;
        }
        let report = play(&pasted(&run));
        assert_eq!(
            report.wrong,
            None,
            "seed {seed}: {}",
            explain(&run, &report)
        );
        assert_eq!(
            report.parted,
            None,
            "seed {seed}: {}",
            explain(&run, &report)
        );
        played += 1;
        if played == count {
            return;
        }
    }
    panic!("only {played} runs without a fault");
}

#[test]
fn a_right_run_on_an_ipad_is_right_in_its_trace() {
    right_runs_are_right(Timing::Pad, 1000, 60);
}

#[test]
fn a_right_run_of_fast_typing_is_right_in_its_trace() {
    right_runs_are_right(Timing::Fast, 500, 60);
}

#[test]
fn a_right_run_after_a_stall_is_right_in_its_trace() {
    right_runs_are_right(Timing::Stalled, 500, 60);
}

#[test]
fn a_right_run_on_a_mac_is_right_in_its_trace() {
    right_runs_are_right(Timing::Queued, 500, 60);
}

/// Pinyin draws thin spaces between its syllables, moves them, and the core
/// does not send them. The lab's input source draws none.
#[test]
fn the_gaps_of_pinyin_do_not_part_a_replay() {
    let world = |target| World {
        dest: Dest::Live(target),
        reach: vec!["one", "two"],
        ..World::default()
    };
    let marks: [&[&str]; 4] = [
        // Typed, a Delete, and typed again.
        &[
            "n",
            "ni",
            "ni\u{2006}h",
            "ni",
            "ni\u{2006}h",
            "ni\u{2006}ha",
        ],
        // The gap moves, and goes with a Delete.
        &["xi", "xia", "xi\u{2006}an", "xia", "xian", "xi\u{2006}an"],
        // Two gaps, all at once and one behind the other.
        &[
            "da\u{2006}jia\u{2006}h",
            "da\u{2006}jia",
            "da\u{2006}jia\u{2006}ha",
        ],
        // An apostrophe is no letter to the core.
        &["xi'", "xi", "xi'an"],
    ];
    for texts in marks {
        let last = texts.last().copied().unwrap_or_default();
        let bare = last.replace('\u{2006}', "");
        for end in 0..4 {
            let mut core: Recorder<&str> = Recorder::default();
            core.sync(world("one"), &mut NoKeys);
            for text in texts {
                core.mark(None, text, None, &mut NoKeys);
            }
            let out = match end {
                0 => core.insert(None, &bare, &mut NoKeys),
                1 => core.unmark(&mut NoKeys),
                2 => {
                    // Told first, and it ends the composition as it is.
                    core.sync(world("two"), &mut NoKeys);
                    core.drains();
                    core.quiet(&mut NoKeys)
                }
                _ => {
                    // Refused aloud once, however it is spelled at last.
                    core.sync(World::default(), &mut NoKeys);
                    core.insert(None, &bare, &mut NoKeys)
                }
            };
            let sent = |effect: &Effect<&str, ()>| match effect {
                Effect::Send(_, Item::Text(text)) => text.chars().count(),
                _ => 0,
            };
            let letters = if end == 3 { 0 } else { bare.chars().count() };
            assert_eq!(out.iter().map(sent).sum::<usize>(), letters, "{texts:?}");
            let text = core.trace().record().to_string();
            let Ok(record) = text.parse::<Record>() else {
                panic!("{text}");
            };
            let report = play(&record);
            assert_eq!(report.parted, None, "{text}{}", report.lines.join("\n"));
            assert_eq!(report.wrong, None, "{text}{}", report.lines.join("\n"));
        }
    }
}

/// Longer than a trace: it begins somewhere in the middle, with the state
/// the core had there.
#[test]
fn a_trace_that_lost_its_beginning_is_right_too() {
    let mut cut = 0;
    for seed in 0..60 {
        let run = random(seed, Timing::Pad, 900);
        if run.fault.is_some() {
            continue;
        }
        let record = pasted(&run);
        let report = play(&record);
        assert_eq!(
            report.wrong,
            None,
            "seed {seed}: {}",
            explain(&run, &report)
        );
        assert_eq!(
            report.parted,
            None,
            "seed {seed}: {}",
            explain(&run, &report)
        );
        cut += usize::from(record.start.len() > 1);
    }
    assert!(cut > 20, "{cut} traces began in the middle");
}

/// The recorder is a type around the core: with it every step does the same.
#[test]
fn a_recorder_changes_nothing() {
    for seed in 0..300 {
        let run = random(seed, Timing::Pad, 40);
        let mut taped = Run::new(run.start.clone()).sim;
        let mut plain = roam::Run::<Fresh>::new(run.start).sim;
        for step in run.steps {
            assert_eq!(
                plain.apply(step),
                taped.apply(step),
                "seed {seed}: {step:?}"
            );
        }
    }
}

/// The orders of all past faults arrive today, and their traces say so.
#[test]
fn past_faults_are_right_in_their_traces() {
    let mut played = 0;
    for number in 1..=61 {
        for name in [
            format!("F{number:02}"),
            format!("F{number:02}.1"),
            format!("F{number:02}.2"),
        ] {
            let Some(run) = past(&name) else { continue };
            let report = play(&pasted(&run));
            assert_eq!(run.fault, None, "{name}");
            assert_eq!(report.wrong, None, "{name}: {}", explain(&run, &report));
            assert_eq!(report.parted, None, "{name}");
            played += 1;
        }
    }
    assert!(played > 42, "{played}");
}

/// A trace recorded where F01 was put back into the core (scripts/
/// input-mutations.py --trace F01): what is typed while a switch waits goes
/// to the terminal that is shown when it can be sent.
const BROKEN: &str = include_str!("traces/F01.txt");

/// Played with the mistake it fails where it failed, and without it it is
/// right, and differs from the device there.
#[test]
fn a_trace_of_a_broken_core_fails_only_in_a_broken_core() {
    let record: Record = match BROKEN.parse() {
        Ok(record) => record,
        Err(error) => panic!("{error}"),
    };
    let fixed = play(&record);
    assert_eq!(fixed.wrong, None, "{}", fixed.lines.join("\n"));
    let Some(call) = fixed.parted else {
        panic!("it does here what it did there");
    };
    let shown = record.entries[call - 1].outcome.went.map(|went| went.to);
    let Some(yebisu_input::trace::word::Spot::Term(Id(shown))) = shown else {
        panic!("nothing arrived with call {call}");
    };
    let broken = play_with(&record, |at, out| {
        for effect in out.iter_mut().filter(|_| at == call) {
            if let Effect::Send(term, _) = effect {
                term.0 = shown;
            }
        }
    });
    let wrong = broken.wrong.map(|wrong| (wrong.call, wrong.fault));
    assert_eq!(wrong, Some((call, Fault::Misrouted)));
}

/// Three letters and Return at a terminal, a letter in a field, and one
/// that waits for a switch.
const TYPED: &str = "yebisu-input-trace/1 begin live:t1 shown \
    see:1 key:letter=y>t1.1 up:h0 key:letter=y>t1.1 up:h0 key:letter=y>t1.1 up:h0 \
    key:return=y>t1#1 up:h0 see:0 surfaces:0 surface:s1:f1 field:f1 shown \
    see:1 key:letter=y>f1 up:h0 see:0 surfaces:0 shown expected:r1 reach:t1 shown \
    see:1 key:letter=y up:h0 see:0 live:t2 answer:r1:t2 shown>t2.1";

type Out = Vec<Effect<yebisu_input_lab::trace::Term, ()>>;

/// What the judge says if `mistake` changes what comes out of call `at`.
fn judged(at: usize, mistake: impl Fn(&mut Out)) -> Option<(usize, Fault)> {
    let record: Record = match TYPED.parse() {
        Ok(record) => record,
        Err(error) => panic!("{error}"),
    };
    let report = play_with(&record, |call, out| {
        if call == at {
            mistake(out);
        }
    });
    assert_eq!(report.parted, None, "{}", report.lines.join("\n"));
    report.wrong.map(|wrong| (wrong.call, wrong.fault))
}

fn sends(effect: &Effect<yebisu_input_lab::trace::Term, ()>) -> bool {
    matches!(effect, Effect::Send(..))
}

#[test]
fn the_judge_names_the_first_call_that_went_wrong() {
    assert_eq!(judged(0, |_| {}), None);
    // The first letter, the second one, Return, and the answer.
    for call in [4, 6, 10, 32] {
        let lost = judged(call, |out| out.retain(|effect| !sends(effect)));
        assert_eq!(lost, Some((call, Fault::Lost)), "call {call}");
        let elsewhere = judged(call, |out| {
            for effect in out {
                if let Effect::Send(term, _) = effect {
                    term.0 += 1;
                }
            }
        });
        assert_eq!(elsewhere, Some((call, Fault::Misrouted)), "call {call}");
    }
    let twice = judged(6, |out| {
        let again: Out = out.iter().filter(|one| sends(one)).cloned().collect();
        out.extend(again);
    });
    assert_eq!(twice, Some((6, Fault::Doubled)));
}

#[test]
fn a_refusal_is_wrong_where_the_place_is_there() {
    let refused = judged(4, |out| {
        out.retain(|effect| !sends(effect));
        out.push(Effect::Refused(Why::NoCursor));
    });
    assert_eq!(refused, Some((4, Fault::Refused)));
}

/// A held key types in the surface that opened over its place.
#[test]
fn the_judge_sees_a_key_that_goes_on_in_another_place() {
    let trace = "yebisu-input-trace/1 begin live:t1 shown see:1 key:letter=y>t1.1 \
        surfaces:0 surface:s1 field:f1 shown again:letter:h0=y";
    let Ok(record) = trace.parse::<Record>() else {
        panic!("{trace}");
    };
    let mut letter = Out::new();
    let report = play_with(&record, |call, out| match call {
        4 => letter = out.iter().filter(|one| sends(one)).cloned().collect(),
        9 => out.append(&mut letter),
        _ => {}
    });
    let wrong = report.wrong.map(|wrong| (wrong.call, wrong.fault));
    assert_eq!(wrong, Some((9, Fault::GoesOn)));
}

/// Two letters that waited for one terminal arrive in the wrong order.
#[test]
fn the_judge_sees_what_is_overtaken() {
    let trace = "yebisu-input-trace/1 begin live:t1 shown surfaces:0 surface:s1:f1 field:f1 \
        shown surfaces:0 expected:r1 shown see:1 key:letter=y up:h0 key:letter=y up:h0 \
        live:t2 answer:r1:t2 shown>t2.2";
    let Ok(record) = trace.parse::<Record>() else {
        panic!("{trace}");
    };
    let swapped = play_with(&record, |_, out| {
        let texts = out
            .iter()
            .filter(|one| matches!(one, Effect::Send(_, Item::Text(_))));
        if texts.count() == 2 {
            out.reverse();
        }
    });
    let wrong = swapped.wrong.map(|wrong| wrong.fault);
    assert_eq!(
        wrong,
        Some(Fault::Overtaken),
        "{}",
        swapped.lines.join("\n")
    );
}

/// Behind a gap nobody knows what the core held.
#[test]
fn a_trace_with_a_gap_is_played_up_to_it() {
    let trace = "yebisu-input-trace/1 begin live:t1 shown lost:7 key:letter=y";
    let Ok(record) = trace.parse::<Record>() else {
        panic!("{trace}");
    };
    let report = play(&record);
    assert_eq!((report.gap, report.lines.len()), (Some(3), 2));
    assert_eq!(report.wrong, None);
}

/// Somebody else wrote the text. Whatever it says, playing it ends.
#[test]
fn any_order_of_words_can_be_played() -> Result<(), Error> {
    let mut words: Vec<Entry> = Vec::new();
    for seed in 0..40 {
        let run = random(seed, [Timing::Pad, Timing::Queued][seed as usize % 2], 60);
        words.extend(pasted(&run).entries);
    }
    let odd = [
        "mark:-:v99+a99+m99+99hangul+9gap+99pair:999+999",
        "mark:-:b9+c9+t9+o9+g9+r9",
        "mark:999+999:m2+1pair:0+1",
        "insert:back999:g99+99control+cr",
        "insert:0+999:99pair",
        "select:3+999",
        "select:back2",
        "key:letter:h31",
        "key:delete:w7",
        "again:space:h2",
        "up:w999",
        "field:f9:digits:off",
        "surfaces:999",
        "fill:f1:99mixed+nl",
        "paste-text:f2:99hangul",
        "focus:f65535",
        "see:999:away",
        "quiet",
        "drains",
        "tells",
        "caret:f1:3+999",
        "caret:f9:999+0",
        "answer:r1:t1",
        "answer:r1:t2",
        "tap:delete/cs",
    ];
    for word in odd {
        let text = format!("yebisu-input-trace/1 begin {word}");
        let entries = text.parse::<Record>()?.entries;
        words.extend(std::iter::repeat_n(entries, 40).flatten());
    }
    let mut dice = Dice::new(5);
    for _ in 0..200 {
        let record = Record {
            entries: (0..ENTRIES).filter_map(|_| dice.pick(&words)).collect(),
            start: vec![Word::See(true, Count::new(dice.roll(3)))],
            ..Record::default()
        };
        assert_eq!(play(&record).lines.len(), ENTRIES);
    }
    Ok(())
}
