//! Cuts what happened in one terminal into tasks: an agent's turns, the
//! programs that ran under a shell, or the one command it was started for.

use super::{
    command::Command,
    history::{Change, History},
    marks::{Mark, What},
    naming,
    tally::Tally,
};
use crate::model::{Foreground, Moment, Place, Status};
use std::{ops::Range, sync::Arc};

/// An instruction belongs to the turn that starts this soon after it.
const GRACE_MS: u64 = 10_000;
/// The core looks at the foreground program twice a second, so a program's
/// output can be older than the news of the program.
const NEAR_MS: u64 = 60_000;
/// A command under a shell shorter than this is listed only with a result.
const SHORT_MS: u64 = 60_000;

/// One task, before its outcome is known.
#[derive(Debug, Clone)]
pub(super) struct Task {
    pub from: Place,
    pub until: Moment,
    pub end: Ending,
    /// Where the end was reported; `None` while the task is open.
    pub ended_at: Option<Place>,
    pub title: Option<String>,
    /// Another task of this terminal has the same one.
    pub same_title: bool,
    pub instruction: Option<String>,
    /// The newest instruction, when more than one was typed.
    latest: Option<String>,
    /// News of a helper began it, not a person.
    noticed: bool,
    /// Its last words ask for a decision: what is typed next is the answer.
    asked: bool,
    pub command: Option<String>,
    /// The same, as a shell reads it.
    pub run: Option<Arc<Command>>,
    /// The program, when it is not the one the terminal was started with.
    pub program: Option<String>,
    /// Its marks, as indices, and the results of tests and builds in them.
    pub marks: Vec<usize>,
    pub tally: Tally,
    /// Nothing follows it in this terminal.
    pub last: bool,
    /// The last screen of a program that went away before its turn was over.
    pub left: Option<Place>,
}

/// The last thing a task's program said about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Ending {
    Working(Box<Status>),
    Blocked(Box<Status>),
    Error(Box<Status>),
    Done,
    Idle,
    /// A program under a shell gave the prompt back.
    Returned,
    /// It never reported anything and still runs, or its terminal ended.
    Silent,
}

#[derive(Debug, Default)]
pub(super) struct Cut {
    pub tasks: Vec<Task>,
    /// Commands too small to list.
    pub unlisted: u32,
}

pub(super) fn cut(history: &History, marks: &[Mark]) -> Cut {
    let turns = turns(history);
    let argv = &history.known.record.argv;
    let shell = naming::is_shell(argv);
    let mut unlisted = 0;
    let mut tasks = merge(turns, shell, history, marks);
    if shell {
        let (runs, small) = runs(history, marks, &tasks);
        unlisted = small;
        tasks.extend(runs);
        tasks.sort_by_key(|task| (task.from.at, task.from.seq));
    } else if tasks.is_empty() && naming::is_sat_in(argv) {
        unlisted = 1;
    } else if tasks.is_empty() && !spoke(history) {
        tasks.push(whole(history, marks));
    }
    for at in 0..tasks.len() {
        let title = tasks[at].title.as_ref();
        let same = |(other, task): (usize, &Task)| other != at && task.title.as_ref() == title;
        tasks[at].same_title = title.is_some() && tasks.iter().enumerate().any(same);
    }
    if let Some(task) = tasks.last_mut() {
        task.last = true;
    }
    Cut { tasks, unlisted }
}

/// Whether the program ever reported a status.
fn spoke(history: &History) -> bool {
    history.standing.status.is_some()
        || history.changes.iter().any(|change| change.status.is_some())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Word {
    Working,
    Blocked,
    Error,
    Done,
    Idle,
    Gone,
}

/// A status word; one added later changes nothing.
pub(super) fn word(status: Option<&Status>) -> Option<Word> {
    Some(match status.map(|status| status.state.as_str()) {
        None => Word::Gone,
        Some("working") => Word::Working,
        Some("blocked") => Word::Blocked,
        Some("error") => Word::Error,
        Some("done") => Word::Done,
        Some("idle") => Word::Idle,
        Some(_) => return None,
    })
}

/// The statuses of the night, the one it began with included.
pub(super) fn statuses(history: &History) -> impl Iterator<Item = (Place, Option<&Status>)> {
    reports(history).map(|(place, _, status)| (place, status))
}

/// The same, each with the entry before it.
fn reports(history: &History) -> impl Iterator<Item = (Place, Place, Option<&Status>)> {
    let standing = history.standing.status.as_deref().map(|status| {
        let place = history.standing.last.unwrap_or(Place {
            uid: history.uid(),
            at: history.from,
            seq: 0,
        });
        (place, place, Some(status))
    });
    standing.into_iter().chain(history.changes.iter().map(
        |Change {
             place,
             before,
             status,
         }| (*place, *before, status.as_deref()),
    ))
}

struct Turn {
    from: Place,
    until: Moment,
    end: Ending,
    ended_at: Option<Place>,
    title: Option<String>,
    left: Option<Place>,
}

fn turns(history: &History) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    let mut open: Option<Turn> = None;
    let start = |place: Place, end: Ending| Turn {
        from: Place {
            at: place.at.max(history.from),
            ..place
        },
        until: history.to,
        end,
        ended_at: None,
        title: None,
        left: None,
    };
    for (place, before, status) in reports(history) {
        let Some(word) = word(status) else {
            continue;
        };
        let title = status.and_then(naming::status_title);
        let boxed = |status: Option<&Status>| Box::new(status.cloned().unwrap_or_default());
        match word {
            Word::Working | Word::Blocked | Word::Error => {
                let end = match word {
                    Word::Working => Ending::Working(boxed(status)),
                    Word::Blocked => Ending::Blocked(boxed(status)),
                    _ => Ending::Error(boxed(status)),
                };
                let turn = open.get_or_insert_with(|| start(place, end.clone()));
                // The place where it got stuck, not a later repetition of it;
                // but a second question is another place.
                if !same_stop(&turn.end, &end) || turn.ended_at.is_none() {
                    turn.ended_at = (word != Word::Working).then_some(place);
                }
                turn.end = end;
                if let Some(title) = title {
                    turn.title = Some(title.to_owned());
                }
            }
            Word::Done | Word::Idle | Word::Gone => {
                let turn = match open.take() {
                    Some(turn) => turn,
                    // A turn too short to report its beginning.
                    None if word == Word::Done
                        && turns.last().is_none_or(|last| last.end != Ending::Done)
                        && place.at >= history.from =>
                    {
                        start(place, Ending::Done)
                    }
                    None => continue,
                };
                let title = title.map(str::to_owned);
                // A program at rest may go by its own name again.
                let title = match word {
                    Word::Done => title.or_else(|| turn.title.clone()),
                    _ => turn.title.clone().or(title),
                };
                let left = (word == Word::Gone).then_some(before);
                turns.push(Turn {
                    left,
                    ..close(turn, word, place, title)
                });
            }
        }
    }
    turns.extend(open);
    for turn in &mut turns {
        if turn.title.is_none() {
            turn.title = naming::clean_title(history.title_at(turn.until), &history.known.record)
                .map(str::to_owned);
        }
    }
    turns
}

/// Whether a program says again what it had said before.
fn same_stop(one: &Ending, other: &Ending) -> bool {
    match (one, other) {
        (Ending::Working(_), Ending::Working(_)) => true,
        (Ending::Blocked(one), Ending::Blocked(other))
        | (Ending::Error(one), Ending::Error(other)) => {
            one.kind == other.kind && one.msg == other.msg
        }
        _ => false,
    }
}

fn close(turn: Turn, word: Word, place: Place, title: Option<String>) -> Turn {
    // Going idle does not take back an error, and a program that is gone was
    // doing what it last said.
    let keeps = word == Word::Gone || (word == Word::Idle && matches!(turn.end, Ending::Error(_)));
    let end = match word {
        _ if keeps => turn.end,
        Word::Done => Ending::Done,
        _ => Ending::Idle,
    };
    Turn {
        until: place.at,
        ended_at: if keeps {
            turn.ended_at.or(Some(place))
        } else {
            Some(place)
        },
        end,
        title,
        ..turn
    }
}

/// Turns of one task belong together: the same title, or a turn that takes up
/// what the one before left open.
fn merge(turns: Vec<Turn>, shell: bool, history: &History, marks: &[Mark]) -> Vec<Task> {
    let mut tasks: Vec<Task> = Vec::new();
    let mut after = Moment(0);
    let mut turns = turns.into_iter().peekable();
    while let Some(turn) = turns.next() {
        let begun = marks[within(marks, after, turn.from.at.plus(GRACE_MS))]
            .iter()
            .rev()
            .map(|mark| &mark.what)
            .find(|what| matches!(what, What::Instruction(_) | What::Notice(_) | What::Service));
        // `/compact` is no work, and the task before it ended before it.
        if begun == Some(&What::Service) && matches!(turn.end, Ending::Done | Ending::Idle) {
            after = turn.until;
            continue;
        }
        let noticed = matches!(begun, Some(What::Notice(_)));
        let instruction = match begun {
            Some(What::Instruction(text)) => Some(text.clone()),
            _ => None,
        };
        // Under a shell, what came before an agent started is not its work;
        // nor is what an old terminal showed before the night's first turn.
        let start = match (tasks.is_empty(), shell || !history.fresh) {
            (false, _) if !shell => after,
            (true, false) => history.from,
            _ => after.max(Moment(turn.from.at.0.saturating_sub(GRACE_MS))),
        };
        // Its last words may arrive after its report, but what the next turn
        // brought is not its own.
        let mut end = turn.until.plus(GRACE_MS);
        if let Some(next) = turns.peek() {
            end = end.min(next.from.at.max(turn.until));
        }
        let inside: Vec<usize> = within(marks, start, end).collect();
        after = turn.until;
        let task = Task {
            from: turn.from,
            until: turn.until,
            end: turn.end,
            ended_at: turn.ended_at,
            title: turn.title,
            same_title: false,
            latest: instruction.clone(),
            instruction,
            noticed,
            asked: asked(&inside, marks),
            command: None,
            run: None,
            program: None,
            tally: tally(None, &inside, marks),
            marks: inside,
            last: false,
            left: turn.left,
        };
        match tasks.last_mut() {
            Some(before) if same_task(before, &task) => before.extend(task, marks),
            _ => tasks.push(task),
        }
    }
    tasks
}

/// Marks are in the order of their places, as lines are.
fn within(marks: &[Mark], from: Moment, to: Moment) -> Range<usize> {
    let start = marks.partition_point(|mark| mark.place.at < from);
    let end = marks.partition_point(|mark| mark.place.at <= to);
    start..end.max(start)
}

/// Whether the last thing an agent did was to ask for a decision.
fn asked(inside: &[usize], marks: &[Mark]) -> bool {
    inside
        .iter()
        .rev()
        .find_map(|at| match marks[*at].what {
            What::Asked => Some(true),
            What::Command(_) | What::Run(_) | What::Folded(_) => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

fn same_task(before: &Task, next: &Task) -> bool {
    // A supervisor goes on with what it was asked when a helper is done.
    if next.noticed {
        return true;
    }
    // Tests that fail in one turn and pass in the next are one story, by
    // whatever words the next turn began.
    if next.tally.mends(&before.tally) {
        return true;
    }
    let over = matches!(before.end, Ending::Done | Ending::Idle);
    // An agent may draw the same instruction again.
    let told = next.instruction.is_some()
        && next.instruction != before.instruction
        && next.instruction != before.latest;
    // A session keeps its title while one task after the other is typed.
    if over && told && !before.asked {
        return false;
    }
    let resolved = over && before.tally.failing().next().is_none();
    match (&before.title, &next.title) {
        (Some(one), Some(other)) => one == other || (!resolved && !told),
        _ => !resolved || !told || before.asked,
    }
}

impl Task {
    fn extend(&mut self, next: Self, marks: &[Mark]) {
        self.until = next.until;
        self.end = next.end;
        self.ended_at = next.ended_at;
        self.left = next.left;
        self.title = next.title.or(self.title.take());
        self.instruction = self.instruction.take().or(next.instruction);
        self.latest = next.latest.or(self.latest.take());
        self.asked = next.asked;
        if let Some(run) = &next.run {
            self.tally.command(next.from.uid, run, UNSEEN);
        }
        for mark in next.marks {
            if self.marks.last().is_none_or(|last| *last < mark) {
                self.marks.push(mark);
                count(&mut self.tally, marks, mark);
            }
        }
    }
}

/// The line of a command that no line shows.
const UNSEEN: usize = usize::MAX;

/// The results of the runs among some marks, in order; `run` is the command
/// that made them all, when the system said so.
fn tally(run: Option<(Place, &Arc<Command>)>, inside: &[usize], marks: &[Mark]) -> Tally {
    let mut tally = Tally::default();
    if let Some((place, run)) = run {
        tally.command(place.uid, run, UNSEEN);
    }
    for at in inside {
        count(&mut tally, marks, *at);
    }
    tally
}

fn count(tally: &mut Tally, marks: &[Mark], at: usize) {
    let uid = marks[at].place.uid;
    match &marks[at].what {
        What::Command(command) => tally.command(uid, command, at),
        What::Run(summary) => tally.push(uid, summary, at),
        What::Failed(detail) => tally.detail(uid, detail),
        What::Folded(fold) => tally.folded(uid, fold, at),
        _ => {}
    }
}

/// The terminal as one task: a command, or an agent that reports nothing.
fn whole(history: &History, marks: &[Mark]) -> Task {
    let record = &history.known.record;
    let command = naming::command(&record.argv);
    let agent = naming::is_agent(&record.argv);
    let run = (!agent && !command.is_empty()).then(|| {
        let line = command.clone();
        Arc::new(Command::of(&record.argv, line, &record.cwd, &record.cwd))
    });
    let all: Vec<usize> = (0..marks.len()).collect();
    let first = history.first();
    Task {
        from: first,
        until: history.to,
        end: Ending::Silent,
        ended_at: history.ended.as_ref().map(|end| end.place),
        title: naming::clean_title(history.title_at(history.to), record).map(str::to_owned),
        same_title: false,
        instruction: marks.iter().find_map(|mark| match &mark.what {
            What::Instruction(text) => Some(text.clone()),
            _ => None,
        }),
        latest: None,
        noticed: false,
        asked: asked(&all, marks),
        command: (!agent && !command.is_empty()).then_some(command),
        program: None,
        tally: tally(run.as_ref().map(|run| (first, run)), &all, marks),
        run,
        marks: all,
        last: false,
        left: None,
    }
}

struct Run<'a> {
    from: Place,
    until: Option<Place>,
    program: &'a Foreground,
}

/// The programs that ran in the foreground of a shell, one task per kind of
/// command, and the number of those too small to list.
fn runs(history: &History, marks: &[Mark], turns: &[Task]) -> (Vec<Task>, u32) {
    let mut runs: Vec<Run<'_>> = Vec::new();
    let mut open = false;
    let first = history.first();
    let standing = history
        .standing
        .foreground
        .as_deref()
        .map(|program| (first, Some(program)));
    let programs = standing.into_iter().chain(
        history
            .programs
            .iter()
            .map(|entry| (entry.place, entry.program.as_deref())),
    );
    for (place, program) in programs {
        let running = program.filter(|program| !naming::is_prompt(program));
        if let Some(run) = runs.last_mut()
            && open
        {
            if running
                .is_some_and(|now| now.argv == run.program.argv && now.name == run.program.name)
            {
                continue;
            }
            run.until = Some(place);
        }
        open = running.is_some();
        runs.extend(running.map(|program| Run {
            from: place,
            until: None,
            program,
        }));
    }
    let to = history.to;
    let covered = |from: Moment, until: Moment| {
        turns
            .iter()
            .any(|turn| turn.from.at <= until && turn.until >= from)
    };
    let mut taken = vec![false; marks.len()];
    for at in turns.iter().flat_map(|turn| &turn.marks) {
        taken[*at] = true;
    }
    let mut free: Vec<usize> = (0..marks.len()).filter(|at| !taken[*at]).collect();
    let mut tasks: Vec<(String, u64, Task)> = Vec::new();
    let mut small = 0;
    for run in runs {
        let until = run.until.map_or(to, |place| place.at);
        if covered(run.from.at, until) {
            continue;
        }
        let near = within(
            marks,
            Moment(run.from.at.0.saturating_sub(NEAR_MS)),
            until.plus(NEAR_MS),
        );
        let mut mine = Vec::new();
        free.retain(|at| {
            let taken = near.contains(at);
            mine.extend(taken.then_some(*at));
            !taken
        });
        let argv = &run.program.argv;
        let line = if argv.is_empty() {
            run.program.name.clone()
        } else {
            naming::command(argv)
        };
        let command = Arc::new(Command::of(
            argv,
            line.clone(),
            &run.program.cwd,
            &history.known.record.cwd,
        ));
        // What an editor or a pager shows happened to somebody else.
        if command.shows_only || naming::is_sat_in(argv) && !naming::may_work(argv) {
            small += 1;
            continue;
        }
        if naming::is_sat_in(argv) && mine.is_empty() {
            small += 1;
            continue;
        }
        let task = Task {
            from: run.from,
            until,
            end: if run.until.is_some() {
                Ending::Returned
            } else {
                Ending::Silent
            },
            ended_at: run.until,
            title: None,
            same_title: false,
            instruction: None,
            latest: None,
            noticed: false,
            asked: false,
            command: Some(line),
            program: Some(if argv.is_empty() {
                run.program.name.clone()
            } else {
                naming::program(argv).to_owned()
            }),
            tally: tally(Some((run.from, &command)), &mine, marks),
            run: Some(command),
            marks: mine,
            last: false,
            left: None,
        };
        let key = if argv.is_empty() {
            run.program.name.clone()
        } else {
            naming::command_key(argv)
        };
        let length = until.since(run.from.at);
        match tasks.iter_mut().find(|(known, ..)| *known == key) {
            Some((_, total, before)) => {
                *total = total.saturating_add(length);
                before.extend(task, marks);
            }
            None => tasks.push((key, length, task)),
        }
    }
    let mut kept: Vec<Task> = Vec::new();
    for (_, length, task) in tasks {
        if length >= SHORT_MS || !task.marks.is_empty() || task.ended_at.is_none() {
            kept.push(task);
        } else {
            small += 1;
        }
    }
    // Results of commands too quick for the core to notice, such as a commit.
    free.retain(|at| {
        matches!(
            marks[*at].what,
            What::Commit { .. } | What::PullRequest { .. } | What::Run(_)
        )
    });
    if let (Some(one), Some(other)) = (free.first(), free.last()) {
        let place = marks[*other].place;
        kept.push(Task {
            from: marks[*one].place,
            until: place.at,
            end: Ending::Returned,
            ended_at: Some(place),
            title: naming::clean_title(history.title_at(place.at), &history.known.record)
                .map(str::to_owned),
            same_title: false,
            instruction: None,
            latest: None,
            noticed: false,
            asked: false,
            command: None,
            run: None,
            program: None,
            tally: tally(None, &free, marks),
            marks: free,
            last: false,
            left: None,
        });
    }
    (kept, small)
}
