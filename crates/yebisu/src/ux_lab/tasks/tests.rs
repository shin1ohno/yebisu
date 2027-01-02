//! The fleets are repeatable and believable, every question can be decided
//! from the screen alone, and the score says what happened.
use super::{
    score::{Errors, Facts, Score, score},
    *,
};
use crate::ux_lab::{
    agent::Agent,
    face::{columns, plain},
    fleet::{AgentSpec, Happened, Phase, Question},
    goal::{Belief, Outcome, Report},
    world::{Entry, Shown, World, address},
};

const SEEDS: std::ops::Range<u64> = 0..60;

fn task(name: &str, seed: u64) -> Setup {
    make(name, seed, 0.0).unwrap_or_else(|| panic!("no task {name}"))
}

/// Every terminal of a fleet with its place.
fn terminals(fleet: &FleetSpec) -> Vec<(Place, &AgentSpec)> {
    let mut found = Vec::new();
    for host in &fleet.hosts {
        let tabs = host.spaces.iter().flat_map(|space| &space.tabs);
        for (at, agent) in tabs.flatten().enumerate() {
            found.push(((host.name.clone(), address(at + 1)), agent));
        }
    }
    found
}

fn questions(agent: &AgentSpec) -> impl Iterator<Item = &Question> {
    agent.plan.iter().filter_map(|step| match step {
        Step::Ask(question) => Some(question),
        _ => None,
    })
}

fn meant(goal: &Goal) -> &[Meant] {
    match goal {
        Goal::Answer { meant, .. } | Goal::Recover { meant, .. } => meant,
        _ => &[],
    }
}

fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The rows a terminal of `cols` columns shows of a question.
fn rows(agent: &AgentSpec, question: &Question, cols: u16) -> Vec<String> {
    let spec = AgentSpec {
        plan: vec![Step::Ask(question.clone())],
        past: Vec::new(),
        size: Some((cols, 46)),
        ..agent.clone()
    };
    let mut agent = Agent::new(spec, "/home/owner/src/x", 0.0, &mut Vec::new());
    let shown = plain(&agent.paint(true));
    let row = |row: &str| squeezed(&row.replace('│', " "));
    shown.split("\r\n").map(row).collect()
}

#[test]
fn the_same_seed_makes_the_same_task() {
    for name in TASKS {
        let text = |seed| format!("{:?}", task(name, seed));
        assert_eq!(text(7), text(7), "{name}");
        assert_ne!(text(7), text(8), "{name}");
    }
    assert!(make("no-such-task", 1, 0.0).is_none());
}

#[test]
fn a_fleet_has_five_hosts_and_fifty_agents() {
    for seed in SEEDS {
        for name in TASKS {
            let setup = task(name, seed);
            let hosts = &setup.fleet.hosts;
            assert_eq!(hosts.len(), 5);
            for host in hosts {
                assert!((2..=4).contains(&host.spaces.len()), "{name} {seed}");
                assert!(
                    host.spaces
                        .iter()
                        .all(|s| s.tabs.iter().all(|t| !t.is_empty()))
                );
            }
            let all = terminals(&setup.fleet);
            let agents: Vec<_> = all.iter().filter(|(_, a)| !a.app.is_empty()).collect();
            assert_eq!((agents.len(), all.len()), (50, 55), "{name} {seed}");
            assert!(
                agents
                    .iter()
                    .all(|(_, a)| !a.title.is_empty() && !a.plan.is_empty())
            );
            // The machine gives the same addresses as the task counted on.
            let world = World::new(&setup.fleet);
            for (place, spec) in &all {
                let title = world.agent(&place.0, &place.1, |agent| agent.spec.title.clone());
                assert_eq!(title.as_ref(), Some(&spec.title));
            }
            let japanese = agents
                .iter()
                .filter(|(_, a)| talk::japanese(&a.title))
                .count();
            assert!((10..=40).contains(&japanese), "{name} {seed}: {japanese}");
        }
    }
}

#[test]
fn every_question_can_be_decided_from_its_screen() {
    let (mut all, mut told) = (0, 0);
    for seed in SEEDS {
        for name in ["notice-one", "clear-ten", "recover"] {
            let setup = task(name, seed);
            let meant = meant(&setup.goal);
            let mut asked = 0;
            for (place, agent) in terminals(&setup.fleet) {
                for question in questions(agent) {
                    asked += 1;
                    assert!(setup.truth.agents.contains(&place));
                    for cols in [54, 80, 124] {
                        let rows = rows(agent, question, cols);
                        let text = rows.join(" ");
                        let read =
                            |m: &&Meant| m.after_reading.iter().all(|w| text.contains(w.as_str()));
                        let fits: Vec<_> = meant.iter().filter(read).collect();
                        assert_eq!(fits.len(), 1, "{name} {seed} {cols}: {text}\n{fits:?}");
                        // Each of the words stands in one row.
                        let in_row = |w: &String| rows.iter().any(|row| row.contains(w.as_str()));
                        assert!(fits[0].after_reading.iter().all(in_row), "{cols}: {rows:?}");
                        // What the owner means is what the fleet calls right.
                        let option = question.want.map(|want| question.options[want - 1].clone());
                        assert_eq!(fits[0].option, option);
                        assert_eq!(fits[0].text, question.text);
                        assert!(option.is_some() != question.text.is_some());
                        if let Some(option) = option {
                            assert!(text.contains(&option), "{cols}: {option} in {text}");
                            let same = question.options.iter().filter(|o| **o == option);
                            assert_eq!(same.count(), 1);
                        }
                    }
                    let msg = |m: &Meant| {
                        m.after_reading
                            .iter()
                            .all(|w| question.msg.contains(w.as_str()))
                    };
                    told += usize::from(meant.iter().any(msg));
                }
                // Nothing else on that terminal reads like another question.
                let past = plain(&agent.past.join(" "));
                let echo = |m: &&Meant| m.after_reading.iter().all(|w| past.contains(w.as_str()));
                assert_eq!(meant.iter().filter(echo).count(), 0);
            }
            assert_eq!(asked, meant.len(), "{name} {seed}");
            all += asked;
        }
    }
    // The status report seldom settles it: only Codex puts a command into it,
    // cut, and few commands are that short.
    assert!(told * 20 < all, "{told} of {all}");
}

#[test]
fn ten_wait_from_the_start_on_several_hosts() {
    for seed in SEEDS {
        let setup = task("clear-ten", seed);
        let mut hosts = std::collections::BTreeSet::new();
        let (mut now, mut later, mut texts) = (0, 0, 0);
        for (place, agent) in terminals(&setup.fleet) {
            for question in questions(agent) {
                texts += usize::from(question.text.is_some());
                match agent.plan.first() {
                    Some(Step::Ask(_)) => {
                        now += 1;
                        hosts.insert(place.0.clone());
                    }
                    _ => later += 1,
                }
            }
        }
        assert_eq!((now, later), (10, 3), "seed {seed}");
        assert!(hosts.len() >= 4 && texts >= 2, "seed {seed}: {hosts:?}");
    }
}

#[test]
fn goals_name_agents_that_can_be_found() {
    for seed in SEEDS {
        for name in [
            "compare",
            "prompt-ja",
            "copy-line",
            "open-link",
            "find-back",
        ] {
            let setup = task(name, seed);
            let all = terminals(&setup.fleet);
            let of = |place: &Place| all.iter().find(|(p, _)| p == place).map(|(_, a)| *a);
            let target = of(&setup.truth.agents[0]).unwrap_or_else(|| panic!("{name} {seed}"));
            let count = |title: &str| all.iter().filter(|(_, a)| a.title.contains(title)).count();
            match &setup.goal {
                Goal::Compare { first, second } => {
                    let beside = of(&setup.truth.agents[1]).map(|a| a.title.clone());
                    assert_eq!((&target.title, beside.as_ref()), (first, Some(second)));
                    let tabs = setup
                        .fleet
                        .hosts
                        .iter()
                        .flat_map(|h| &h.spaces)
                        .flat_map(|s| &s.tabs);
                    let holds = |tab: &&Vec<AgentSpec>| tab.iter().any(|a| a.title == *first);
                    let together = tabs
                        .filter(holds)
                        .any(|tab| tab.iter().any(|a| a.title == *second));
                    assert!(together, "{name} {seed}");
                }
                Goal::Find { hint, .. } => {
                    assert_eq!(count(hint), 1, "{seed}: {hint}");
                    assert!(target.title.contains(hint.as_str()));
                }
                Goal::Prompt { agent, .. } => assert_eq!(&target.title, agent),
                Goal::Copy { agent, marker } | Goal::Link { agent, marker } => {
                    assert_eq!(&target.title, agent);
                    let lines = target
                        .past
                        .iter()
                        .filter(|line| line.contains(marker.as_str()));
                    let lines: Vec<_> = lines.collect();
                    assert_eq!(lines.len(), 1);
                    assert!(lines[0].contains(&setup.truth.text) && columns(lines[0]) < 80);
                }
                goal => panic!("{goal:?}"),
            }
        }
    }
}

fn entry(at: f64, place: &Place, what: Happened) -> Entry {
    let (host, agent) = place.clone();
    Entry {
        at,
        host,
        agent,
        what,
    }
}

fn waits(at: f64, place: &Place) -> Entry {
    entry(
        at,
        place,
        Happened::Phase {
            phase: Phase::Waiting,
        },
    )
}

fn answers(at: f64, place: &Place, right: bool) -> Entry {
    let answer = "1".into();
    entry(
        at,
        place,
        Happened::Answered {
            step: 0,
            answer,
            right,
        },
    )
}

fn facts(log: Vec<Entry>) -> Facts {
    Facts {
        start: 6.0,
        end: 40.0,
        log,
        ..Facts::default()
    }
}

fn sure() -> Outcome {
    let belief = Belief {
        done: true,
        ..Belief::default()
    };
    Outcome {
        belief,
        ..Outcome::default()
    }
}

fn place(host: &str, terminal: &str) -> Place {
    (host.into(), terminal.into())
}

#[test]
fn an_answer_is_scored_by_its_own_question() {
    let setup = task("notice-one", 3);
    let (target, other) = (setup.truth.agents[0].clone(), place("nowhere", "t1"));
    let run = |log| score(&setup, &facts(log), &sure());
    let good = run(vec![waits(10.0, &target), answers(12.5, &target, true)]);
    let want = Score {
        done: true,
        seconds: 34.0,
        idle_seconds: 4.0,
        answer_seconds: vec![2.5],
        ..Score::default()
    };
    assert_eq!(good, want);
    let wrong = run(vec![waits(10.0, &target), answers(12.5, &target, false)]);
    assert!(wrong.done);
    assert_eq!(
        wrong.errors,
        Errors {
            wrong_answer: 1,
            ..Errors::default()
        }
    );
    // The digit went to an agent that asked nothing, and one stayed there.
    let prompt = Happened::Prompted {
        text: "1".into(),
        pictures: 0,
    };
    let log = vec![waits(10.0, &target), entry(12.0, &other, prompt)];
    let mut lost = facts(log);
    lost.unsent = vec![(other.0.clone(), other.1.clone(), "12".into())];
    let lost = score(&setup, &lost, &Outcome::default());
    assert!(!lost.done);
    assert_eq!(
        lost.errors,
        Errors {
            wrong_agent: 1,
            stray_keys: 2,
            ..Errors::default()
        }
    );
    assert_eq!(lost.missed, 1);
}

#[test]
fn a_waiting_agent_is_missed_only_after_it_had_time_to_be_seen() {
    let setup = task("clear-ten", 3);
    let agents = &setup.truth.agents;
    let mut log: Vec<Entry> = agents[..10].iter().map(|a| waits(0.0, a)).collect();
    log.extend(agents[..10].iter().map(|a| answers(20.0, a, true)));
    log.push(waits(15.0, &agents[10]));
    log.push(waits(35.0, &agents[11]));
    let ended = score(&setup, &facts(log.clone()), &sure());
    // All thirteen have to be answered, whatever a design puts last.
    assert!(!ended.done);
    // One had 25 seconds, the other five.
    assert_eq!(ended.missed, 1);
    let noticed = Outcome {
        noticed: vec![1.0; 11],
        ..sure()
    };
    assert_eq!(score(&setup, &facts(log), &noticed).missed, 0);
    // From the start of the task, not from before it.
    assert_eq!(ended.answer_seconds, vec![14.0; 10]);
}

#[test]
fn a_report_is_checked_by_name_and_state() {
    let setup = task("morning", 3);
    let truth = setup.truth.states.clone();
    assert!(truth.iter().filter(|(_, s)| *s == State::Waiting).count() == 7);
    let run = |states: Vec<(String, State)>| {
        let told = states.into_iter().map(|(name, state)| Report {
            name,
            place: None,
            state,
        });
        let belief = Belief {
            states: told.collect(),
            done: true,
            shown: None,
        };
        score(
            &setup,
            &facts(Vec::new()),
            &Outcome {
                belief,
                ..Outcome::default()
            },
        )
    };
    assert_eq!(
        (run(truth.clone()).missed, run(truth.clone()).done),
        (0, true)
    );
    assert_eq!(run(truth[1..].to_vec()).missed, 1);
    let mut wrong = truth.clone();
    wrong[0].1 = State::Working;
    assert_eq!(run(wrong).missed, 1);
    // A row that was cut still names its agent.
    let mut cut = truth;
    cut[1].0 = format!("{} · tab 3 · p…", cut[1].0);
    let at = cut
        .iter()
        .position(|(name, _)| name.chars().count() > 12)
        .unwrap_or(0);
    cut[at].0 = format!("{}…", cut[at].0.chars().take(12).collect::<String>());
    assert_eq!(run(cut).missed, 0);
}

/// Few letters of a name are enough only where they fit one agent alone.
#[test]
fn a_cut_name_counts_when_it_tells_one_agent() {
    let mut setup = task("morning", 3);
    let place = setup.truth.agents[0].clone();
    for (at, (title, _)) in setup.truth.states.iter_mut().enumerate() {
        *title = format!("Agent {at}");
    }
    let mut spaces = Vec::new();
    for host in &mut setup.fleet.hosts {
        let host_name = host.name.clone();
        for space in &mut host.spaces {
            for agent in space.tabs.iter_mut().flatten() {
                agent.title = "Something else".into();
            }
            spaces.push((host_name.clone(), space.name.clone()));
        }
    }
    let name = |setup: &mut Setup, at: usize, title: &str| {
        let (host, space) = &spaces[at];
        let hosts = setup.fleet.hosts.iter_mut();
        let of = hosts
            .filter(|h| h.name == *host)
            .flat_map(|h| &mut h.spaces);
        let mut of = of.filter(|s| s.name == *space).flat_map(|s| &mut s.tabs);
        if let Some(agent) = of.find_map(|tab| tab.iter_mut().find(|a| !a.app.is_empty())) {
            agent.title = title.into();
        }
    };
    setup.truth.states = vec![("Fix the login page".into(), State::Failed)];
    setup.truth.agents = vec![place];
    name(&mut setup, 0, "Fix the login page");
    let missed = |setup: &Setup, place: Option<String>| {
        let told = Report {
            name: "Fix the…".into(),
            place,
            state: State::Failed,
        };
        let belief = Belief {
            states: vec![told],
            done: true,
            shown: None,
        };
        let outcome = Outcome {
            belief,
            ..Outcome::default()
        };
        score(setup, &facts(Vec::new()), &outcome).missed
    };
    assert_eq!(missed(&setup, None), 0);
    // Another one in another space: now the place has to tell them apart.
    name(&mut setup, 1, "Fix the timezone");
    let at = |at: usize| Some(format!("{} · {}", spaces[at].1, spaces[at].0));
    assert_eq!(missed(&setup, None), 1);
    assert_eq!(missed(&setup, at(0)), 0);
}

#[test]
fn only_time_in_which_somebody_waits_counts() {
    let setup = task("clear-ten", 3);
    let agents = &setup.truth.agents;
    let asks = |place: &Place| {
        let all = terminals(&setup.fleet);
        let agent = all.into_iter().find(|(at, _)| at == place);
        let steps = agent
            .map(|(_, agent)| agent.plan.clone())
            .unwrap_or_default();
        let step = steps.iter().position(|step| matches!(step, Step::Ask(_)));
        let Some(Step::Ask(question)) = step.map(|at| steps[at].clone()) else {
            panic!("{place:?} asks nothing");
        };
        (step.unwrap_or_default(), question)
    };
    let answered = |at: f64, place: &Place| {
        let (step, _) = asks(place);
        let (answer, right) = ("1".into(), true);
        let what = Happened::Answered {
            step,
            answer,
            right,
        };
        entry(at, place, what)
    };
    let log = vec![
        waits(0.0, &agents[0]),
        waits(0.0, &agents[3]),
        answered(10.0, &agents[0]),
        answered(18.0, &agents[3]),
        waits(25.0, &agents[10]),
        answered(28.0, &agents[10]),
    ];
    let touched = vec![1.0, 2.0, 5.0, 6.0, 7.0, 8.0, 21.0];
    let outcome = Outcome { touched, ..sure() };
    let ended = score(&setup, &facts(log), &outcome);
    // Nobody waited from 18 to 25; after the last answer nothing is idle.
    assert!((ended.idle_seconds - 7.0).abs() < 1e-9);
    let costs = ended.answers.iter();
    let costs: Vec<_> = costs.map(|c| (c.kind, c.seconds, c.touches)).collect();
    assert_eq!(
        costs,
        [("allow", 4.0, 2), ("write", 8.0, 4), ("allow", 3.0, 1)]
    );
    assert_eq!(asks(&agents[3]).1.options.len(), 0);
}

fn view(at: f64, host: &str, terminals: &[&str]) -> Shown {
    let terminals = terminals.iter().map(|t| (*t).into()).collect();
    Shown {
        at,
        host: host.into(),
        terminals,
    }
}

#[test]
fn finding_needs_the_right_agent_and_the_way_back() {
    let mut setup = task("find-back", 3);
    setup.truth.agents = vec![place("mini", "t4")];
    let run = |shown| {
        score(
            &setup,
            &Facts {
                shown,
                ..facts(Vec::new())
            },
            &sure(),
        )
    };
    let home = view(2.0, "studio", &["t1"]);
    let found = [
        home.clone(),
        view(9.0, "mini", &["t4"]),
        view(12.0, "studio", &["t1"]),
    ];
    assert!(run(found.to_vec()).done);
    let stayed = run(found[..2].to_vec());
    assert_eq!((stayed.done, stayed.errors), (false, Errors::default()));
    let wrong = run(vec![
        home,
        view(9.0, "mini", &["t5"]),
        view(12.0, "studio", &["t1"]),
    ]);
    assert_eq!((wrong.done, wrong.errors.wrong_agent), (false, 1));
}

#[test]
fn comparing_needs_both_at_once_then_one_and_nothing_left_open() {
    let mut setup = task("compare", 3);
    setup.truth.agents = vec![place("mini", "t4"), place("mini", "t5")];
    let start = view(2.0, "studio", &["t1"]);
    let both = view(9.0, "mini", &["t4", "t5"]);
    let one = view(15.0, "mini", &["t5"]);
    let run = |shown: &[&Shown], log| {
        let shown = shown.iter().map(|view| (*view).clone()).collect();
        score(
            &setup,
            &Facts {
                shown,
                ..facts(log)
            },
            &sure(),
        )
    };
    assert!(run(&[&start, &both, &one], Vec::new()).done);
    assert!(!run(&[&start, &both], Vec::new()).done);
    let extra = place("mini", "t9");
    let opened = vec![entry(8.0, &extra, Happened::Opened)];
    assert!(!run(&[&start, &both, &one], opened.clone()).done);
    let closed = [opened, vec![entry(20.0, &extra, Happened::Closed)]].concat();
    assert_eq!(
        run(&[&start, &both, &one], closed).errors,
        Errors::default()
    );
    let killed = vec![entry(20.0, &setup.truth.agents[0], Happened::Closed)];
    assert_eq!(run(&[&start, &both, &one], killed).errors.wrong_agent, 1);
}

#[test]
fn starting_prompting_copying_and_opening_are_checked_at_the_world() {
    let mut setup = task("start-agent", 3);
    setup.goal = Goal::Start {
        host: "mini".into(),
        app: "codex".into(),
    };
    let new = place("mini", "t20");
    let mut began = facts(vec![
        entry(9.0, &new, Happened::Opened),
        entry(
            12.0,
            &new,
            Happened::Ran {
                command: "codex".into(),
            },
        ),
        entry(
            12.0,
            &new,
            Happened::Started {
                app: "codex".into(),
            },
        ),
    ]);
    let elsewhere = score(&setup, &began, &sure());
    assert_eq!((elsewhere.done, elsewhere.errors.wrong_agent), (false, 1));
    began.in_new_spaces = vec![new];
    let started = score(&setup, &began, &sure());
    assert_eq!((started.done, started.errors), (true, Errors::default()));

    let setup = task("prompt-ja", 3);
    let sent = |place: &Place, pictures| {
        let text = setup.truth.text.clone();
        let log = vec![entry(30.0, place, Happened::Prompted { text, pictures })];
        score(&setup, &facts(log), &sure())
    };
    assert!(sent(&setup.truth.agents[0], 1).done);
    let bare = sent(&setup.truth.agents[0], 0);
    assert_eq!((bare.done, bare.errors.wrong_answer), (false, 1));
    assert_eq!(sent(&place("nowhere", "t1"), 1).errors.wrong_agent, 1);

    let setup = task("copy-line", 3);
    let copied = |clipboard: &str| {
        let clipboard = clipboard.to_owned();
        score(
            &setup,
            &Facts {
                clipboard,
                ..facts(Vec::new())
            },
            &sure(),
        )
    };
    assert!(copied(&setup.truth.text).done);
    assert_eq!(copied("another line").errors.wrong_answer, 1);

    let setup = task("open-link", 3);
    let host = setup.truth.text.split('/').nth(2).unwrap_or_default();
    let opened = |host: &str| {
        let said = vec![(20.0, format!("Opening {host} in the browser"))];
        score(
            &setup,
            &Facts {
                said,
                ..facts(Vec::new())
            },
            &sure(),
        )
    };
    assert!(opened(host).done);
    assert_eq!(opened("logs.example.dev").errors.wrong_answer, 1);
}

/// An outage is part of the plan of the machine, and its agents go on.
#[test]
fn a_question_during_an_outage_keeps_its_time() {
    let setup = task("recover", 3);
    let host = &setup.fleet.hosts[0];
    let (from, until) = host.down[0];
    let asks = terminals(&setup.fleet)
        .into_iter()
        .find(|(p, _)| *p == setup.truth.agents[0]);
    let first = asks.and_then(|(_, agent)| agent.plan.first().cloned());
    let Some(Step::Work { secs, .. }) = first else {
        panic!("{first:?}");
    };
    assert!(from < secs && secs < until && setup.truth.agents[0].0 == host.name);
    // Nobody can answer before the host is back.
    let log = vec![waits(secs, &setup.truth.agents[0])];
    let ended = Facts {
        end: until + 9.0,
        ..facts(log)
    };
    let idle = score(&setup, &ended, &sure()).idle_seconds;
    assert!((idle - (until - 6.0)).abs() < 0.001, "{idle}");
}
