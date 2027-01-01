//! The process ends between two files. Whatever the next launch finds, it takes no
//! result back and blames the app for nothing that the owner did.
use super::{hour_tests::*, relaunch_tests::*, tests::*, *};
use crate::device_check::{
    bench_tests::*,
    runner_step::Phase,
    store::{RESULTS, STATE},
};
use gpui::TestAppContext;
use std::{path::Path, time::Duration};

/// The files of a session by their names, as they were at one moment.
type Files = Vec<(std::ffi::OsString, Vec<u8>)>;

fn kept(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn put(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
}

/// The owner swipes the app away right after it left the screen: the state is
/// written by then, the results are not.
#[gpui::test]
fn a_swipe_between_the_state_and_the_results_is_no_crash(cx: &mut TestAppContext) {
    let bench = Bench::new("kill-swipe");
    let mut second = cx.clone();
    {
        let (view, cx) = bench.launch(catalog_from("restart"), cx);
        let _wire = answer_dials(&view, cx);
        first_turn(&view, cx);
        received("before");
        poll_ahead(&view, cx, Duration::ZERO);
        files_written(&view, cx);
        let results = kept(&bench.session().join(RESULTS));
        quit(&view, cx, Some(AppLifecyclePhase::Inactive));
        put(&bench.session().join(RESULTS), &results);
    }
    let (view, cx) = bench.launch(catalog_from("restart"), &mut second);
    assert_eq!(gesture(&view, cx), ("restart".into(), 1));
    assert_eq!(phase(&view, cx), Phase::Doing, "it goes on by itself");
}

/// The last results are written, and the state is not gone yet.
#[gpui::test]
fn an_end_before_the_state_is_gone_leaves_nothing_to_do(cx: &mut TestAppContext) {
    let bench = Bench::new("kill-finish");
    let mut second = cx.clone();
    let results;
    {
        let (view, cx) = bench.launch(words(), cx);
        first_turn(&view, cx);
        types(&view, cx, "a");
        types(&view, cx, "b");
        // Nobody did the last one, and that is no failure.
        received("");
        poll_ahead(&view, cx, Duration::ZERO);
        files_written(&view, cx);
        let state = kept(&bench.session().join(STATE));
        press(&view, cx, Press::Keep);
        summary_of(&view, cx);
        files_written(&view, cx);
        results = bench.results();
        view.update(cx, |this, _| this.device_check = DeviceCheck::default());
        put(&bench.session().join(STATE), &state);
    }
    let (view, cx) = bench.launch(words(), &mut second);
    let line = on_the_start_page(&view, cx);
    assert_eq!(line, "", "the session had ended");
    files_written(&view, cx);
    assert_eq!(bench.results(), results);
}

/// Every moment at which the process can end while three gestures are played: the
/// files as they were after each step, each with a launch of its own. A result that
/// was written once is there for good, and the session goes on without a gap.
#[gpui::test]
fn no_end_of_the_process_takes_a_result_back(cx: &mut TestAppContext) {
    let bench = Bench::new("kill-steps");
    let second = cx.clone();
    let mut moments: Vec<(String, Files)> = Vec::new();
    let name;
    {
        let (view, cx) = bench.launch(words(), cx);
        let mut keep = |what: &str, cx: &mut gpui::VisualTestContext| {
            files_written(&view, cx);
            let files = std::fs::read_dir(bench.session()).into_iter().flatten();
            let files = files.filter_map(|entry| Some(entry.ok()?.path()));
            let files = files.filter(|path| path.is_file());
            let files = files.filter_map(|path| Some((path.file_name()?.to_owned(), kept(&path))));
            moments.push((what.to_owned(), files.collect()));
        };
        press(&view, cx, Press::Begin);
        keep("the setup page", cx);
        press(&view, cx, Press::Ready);
        owners_turn(&view, cx);
        keep("the first turn", cx);
        types(&view, cx, "a");
        keep("a passed", cx);
        received("x");
        poll_ahead(&view, cx, Duration::ZERO);
        keep("b is wrong", cx);
        press(&view, cx, Press::Keep);
        keep("b failed", cx);
        press(&view, cx, Press::Pause);
        rest(&view, cx);
        keep("a pause", cx);
        press(&view, cx, Press::Redo("b".into()));
        keep("back at b", cx);
        press(&view, cx, Press::Ready);
        owners_turn(&view, cx);
        types(&view, cx, "b");
        keep("b passed", cx);
        press(&view, cx, Press::Cannot("今日は時間がない"));
        summary_of(&view, cx);
        keep("the end", cx);
        name = bench.session();
        view.update(cx, |this, _| this.device_check = DeviceCheck::default());
    }
    // Each file is replaced as a whole, in this order: the log grows, then the
    // state, then the results.
    let order = ["events.jsonl", STATE, RESULTS];
    for at in 1..moments.len() {
        for written in 0..=order.len() {
            let what = format!("before {}, {written} files written", moments[at].0);
            let _ = std::fs::remove_dir_all(&name);
            std::fs::create_dir_all(&name).unwrap_or_else(|error| panic!("{error}"));
            for (index, file) in order.iter().enumerate() {
                let from = if index < written { at } else { at - 1 };
                let found = moments[from].1.iter().find(|(name, _)| name == file);
                if let Some((_, bytes)) = found {
                    put(&name.join(file), bytes);
                }
            }
            let claims = |path: &Path| -> Vec<serde_json::Value> {
                let all = json(path)["claims"].as_array().cloned();
                all.unwrap_or_default()
            };
            let before = claims(&name.join(RESULTS));
            let mut cx = second.clone();
            let (view, cx) = bench.launch(words(), &mut cx);
            wait(
                &view,
                cx,
                "the start page",
                |this| matches!(&this.device_check.card, Some(Card::Start(start)) if start.ready),
            );
            let unfinished = view.update(cx, |this, _| match &this.device_check.card {
                Some(Card::Start(start)) => start.unfinished.is_some(),
                _ => false,
            });
            if unfinished {
                press(&view, cx, Press::GoOn);
                files_written(&view, cx);
            }
            let after = claims(&name.join(RESULTS));
            let lost: Vec<_> = before.iter().filter(|one| !after.contains(one)).collect();
            assert!(lost.is_empty(), "{what}: {lost:#?}");
            assert_eq!(
                bench.log().first().map(|event| event.seq),
                Some(1),
                "{what}"
            );
            view.update(cx, |this, _| this.device_check = DeviceCheck::default());
        }
    }
}
