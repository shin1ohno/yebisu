//! The command line. See README.md.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use tokio::signal::unix::{SignalKind, signal};
use yebisu_bell_trial::generate::{schedule, wide};
use yebisu_bell_trial::profile::Profile;
use yebisu_bell_trial::report::{self, Counts};
use yebisu_bell_trial::schedule::Schedule;
use yebisu_bell_trial::trial::{Bench, Run};
use yebisu_bell_trial::{Error, Result};
use yebisu_bell_trial::{cases, mutants};

const USAGE: &str = "yebisu-bell-trial COMMAND

  list                                  the built-in schedules
  run --bell PROGRAM                    all built-in schedules
      [--case NAME]... [--schedule FILE]...   only these
  generate --seed SEED --count N        random schedules, one JSON per line
      [--out DIR]                       one file each instead
      [--slow]                          also schedules that wait for an expiry
      [--wide]                          with a linked host, ends of turns, and a
                                        device that another one vouches for
      [--bell PROGRAM [options of run]] runs them instead of printing them
      [--sealed]                        prints counts and a commitment only
      [--seed-file FILE]                instead of --seed, out of sight of `ps`
  mutants --bell REFERENCE              tests this runner with broken programs
  help

Options of run:
  --profile FILE   assumptions about the program, as JSON (see README)
  --jobs N         schedules at the same time (2)
  --json FILE      the complete result
  --evidence DIR   what was seen in each schedule, as JSON
  --keep           keep the programs' directories
  --work DIR       where these directories are made (the system's temporary one)

Exit codes: 0 all right; 1 a fault, such as a missing record line; 2 WRONG: an
answer reached a wrong or outdated question, or an attacker got in; 3 a
schedule could not be carried out or the command line is wrong.";

#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    // Leaving through `main` ends the programs under test and removes their
    // directories; dying of the signal would leave both behind.
    tokio::select! {
        outcome = command(&arguments) => outcome.unwrap_or_else(|error| {
            eprintln!("yebisu-bell-trial: {error}");
            ExitCode::from(3)
        }),
        () = interrupted() => {
            eprintln!("yebisu-bell-trial: interrupted, nothing is proven");
            ExitCode::from(3)
        }
    }
}

async fn interrupted() {
    let Ok(mut end) = signal(SignalKind::terminate()) else {
        return std::future::pending().await;
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = end.recv() => {}
    }
}

#[derive(Default)]
struct Options {
    program: Option<PathBuf>,
    cases: Vec<String>,
    schedules: Vec<PathBuf>,
    profile: Option<PathBuf>,
    jobs: Option<usize>,
    json: Option<PathBuf>,
    evidence: Option<PathBuf>,
    keep: bool,
    work: Option<PathBuf>,
    seed: Option<String>,
    count: u64,
    out: Option<PathBuf>,
    slow: bool,
    wide: bool,
    sealed: bool,
}

impl Options {
    fn parse(arguments: &[String]) -> Result<Self> {
        let mut options = Self::default();
        let mut words = arguments.iter();
        while let Some(word) = words.next() {
            let mut value = || {
                words
                    .next()
                    .cloned()
                    .ok_or_else(|| Error::Usage(format!("{word} needs a value")))
            };
            match word.as_str() {
                "--bell" => options.program = Some(value()?.into()),
                "--case" => options.cases.push(value()?),
                "--schedule" => options.schedules.push(value()?.into()),
                "--profile" => options.profile = Some(value()?.into()),
                "--jobs" => options.jobs = Some(number(&value()?)?),
                "--json" => options.json = Some(value()?.into()),
                "--evidence" => options.evidence = Some(value()?.into()),
                "--work" => options.work = Some(value()?.into()),
                "--keep" => options.keep = true,
                "--seed" => options.seed = Some(value()?),
                "--seed-file" => options.seed = Some(seed_file(Path::new(&value()?))?),
                "--count" => options.count = number(&value()?)?,
                "--out" => options.out = Some(value()?.into()),
                "--slow" => options.slow = true,
                "--wide" => options.wide = true,
                "--sealed" => options.sealed = true,
                other => return Err(Error::Usage(format!("unknown option {other}"))),
            }
        }
        Ok(options)
    }

    fn bench(&self) -> Result<Bench> {
        let program = self
            .program
            .as_ref()
            .ok_or_else(|| Error::Usage("--bell PROGRAM is missing".to_owned()))?;
        // The program is started from other directories.
        let program = program.canonicalize().map_err(|source| Error::File {
            action: "find",
            path: program.clone(),
            source,
        })?;
        let profile = match &self.profile {
            Some(path) => Profile::read(path)?,
            None => Profile::default(),
        };
        let mut bench = Bench::new(&program, profile);
        bench.keep = self.keep;
        if let Some(jobs) = self.jobs {
            bench.jobs = jobs;
        }
        if let Some(work) = &self.work {
            // The hooks run in other directories.
            bench.parent = std::path::absolute(work).map_err(|source| Error::File {
                action: "find",
                path: work.clone(),
                source,
            })?;
        }
        Ok(bench)
    }

    fn chosen(&self) -> Result<Vec<Schedule>> {
        if self.cases.is_empty() && self.schedules.is_empty() {
            return cases::all();
        }
        let mut chosen = Vec::new();
        for name in &self.cases {
            chosen.push(
                cases::named(name)
                    .ok_or_else(|| Error::Usage(format!("no built-in schedule {name}")))??,
            );
        }
        for path in &self.schedules {
            let text = std::fs::read_to_string(path).map_err(|source| Error::File {
                action: "read",
                path: path.clone(),
                source,
            })?;
            chosen.push(Schedule::parse(&text, &path.to_string_lossy())?);
        }
        Ok(chosen)
    }

    /// Writes the files that were asked for.
    fn save(&self, runs: &[Run]) -> Result<()> {
        if let Some(path) = &self.json {
            write(path, &serde_json::to_vec_pretty(&report::json(runs))?)?;
        }
        if let Some(directory) = &self.evidence {
            std::fs::create_dir_all(directory).map_err(|source| Error::File {
                action: "create",
                path: directory.clone(),
                source,
            })?;
            for run in runs {
                if let Ok((_, evidence)) = &run.outcome {
                    let path = directory.join(format!("{}.json", run.name));
                    write(&path, &serde_json::to_vec_pretty(evidence)?)?;
                }
            }
        }
        Ok(())
    }
}

fn seed_file(path: &Path) -> Result<String> {
    let text = std::fs::read_to_string(path).map_err(|source| Error::File {
        action: "read",
        path: path.to_owned(),
        source,
    })?;
    Ok(text.trim_end_matches(['\r', '\n']).to_owned())
}

fn number<T: std::str::FromStr>(text: &str) -> Result<T> {
    text.parse()
        .map_err(|_| Error::Usage(format!("{text} is not a number")))
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes).map_err(|source| Error::File {
        action: "write",
        path: path.to_owned(),
        source,
    })
}

async fn generate(options: &Options) -> Result<ExitCode> {
    let seed = options
        .seed
        .as_ref()
        .filter(|seed| !seed.is_empty())
        .ok_or_else(|| Error::Usage("--seed SEED is missing".to_owned()))?;
    if options.count == 0 {
        return Err(Error::Usage("--count N is missing".to_owned()));
    }
    if options.sealed {
        // Each of these would show what the seed stands for.
        let shows = options.program.is_none()
            || options.out.is_some()
            || options.evidence.is_some()
            || options.json.is_some()
            || options.keep;
        if shows {
            let text = "--sealed needs --bell and allows no --out, --json, --evidence or --keep";
            return Err(Error::Usage(text.to_owned()));
        }
        if seed.len() < 16 {
            eprintln!(
                "warning: a commitment to a seed this short can be found by trying all seeds"
            );
        }
    }
    let schedules: Vec<Schedule> = (0..options.count)
        .map(|number| match options.wide {
            true => wide::schedule(seed, number, options.slow),
            false => schedule(seed, number, options.slow),
        })
        .collect();
    if options.program.is_none() {
        for schedule in &schedules {
            match &options.out {
                None => println!("{}", serde_json::to_string(schedule)?),
                Some(directory) => write(
                    &directory.join(format!("{}.json", schedule.name)),
                    &serde_json::to_vec_pretty(schedule)?,
                )?,
            }
        }
        return Ok(ExitCode::SUCCESS);
    }
    let runs = options.bench()?.run_all(&schedules).await?;
    if options.sealed {
        print!("{}", report::sealed(&runs, seed));
    } else {
        print!("{}", report::text(&runs));
        println!("commitment: sha256 {}", report::commitment(seed));
        options.save(&runs)?;
        if let Some(directory) = &options.out {
            for schedule in &schedules {
                let path = directory.join(format!("{}.json", schedule.name));
                write(&path, &serde_json::to_vec_pretty(schedule)?)?;
            }
        }
    }
    Ok(Counts::of(&runs).exit_code())
}

async fn command(arguments: &[String]) -> Result<ExitCode> {
    let Some((command, rest)) = arguments.split_first() else {
        return Err(Error::Usage(USAGE.to_owned()));
    };
    match command.as_str() {
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(ExitCode::SUCCESS)
        }
        "list" => {
            for schedule in cases::all()? {
                println!("{:28} {}", schedule.name, schedule.about);
            }
            Ok(ExitCode::SUCCESS)
        }
        "run" => {
            let options = Options::parse(rest)?;
            let runs = options.bench()?.run_all(&options.chosen()?).await?;
            print!("{}", report::text(&runs));
            options.save(&runs)?;
            Ok(Counts::of(&runs).exit_code())
        }
        "generate" => generate(&Options::parse(rest)?).await,
        "mutants" => {
            let options = Options::parse(rest)?;
            let bench = options.bench()?;
            let hunted = mutants::hunt(&bench.program, bench.jobs).await?;
            let missed = hunted.iter().filter(|caught| !caught.caught).count();
            for caught in &hunted {
                let word = if caught.caught { "caught" } else { "MISSED" };
                let mutant = caught.mutant;
                println!(
                    "{word}  {:26} {:24} {}",
                    mutant.name, mutant.case, mutant.code
                );
                if !caught.caught {
                    println!("        found {}", caught.seen);
                }
            }
            println!("{} broken programs, {missed} missed", hunted.len());
            Ok(ExitCode::from(u8::from(missed > 0)))
        }
        other => Err(Error::Usage(format!("unknown command {other}\n\n{USAGE}"))),
    }
}
