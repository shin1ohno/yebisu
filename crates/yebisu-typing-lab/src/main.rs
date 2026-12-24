//! `yebisu-typing-lab record | replay | explain`; see README.md.

use serde_json::json;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::{AtomicUsize, Ordering},
};
use yebisu_typing_lab::{
    Error, Result,
    explain::explain,
    net::{App, Profile},
    predictor::Kind,
    record::{Options, record_to},
    report::{Loaded, Setup, Totals, headings, line, score, title},
};

const USAGE: &str = "\
yebisu-typing-lab record --script <file.json> --out <file.jsonl> [--hc <herdr-core>]
                         [--programs <dir>] [--typists <dir>] [--uplink <net>]
yebisu-typing-lab replay --net <net,...|all> [--engine none|predict|oracle] [--app new|old|<ms,ms>]
                         [--no-receipts] [--no-hints] [--json] [--files] [--jobs <n>] <files or dirs...>
yebisu-typing-lab explain --net <net> [--engine ...] [--app ...] [--no-receipts] [--no-hints] [--all] <file>

<net> is rtt<ms>, rtt<ms>-lossy or rtt<ms>-stall, with an optional @<seed>.
YEBISU_LAB_HC, YEBISU_LAB_PROGRAMS and YEBISU_LAB_TYPISTS stand for --hc,
--programs and --typists.";

/// Options with a value, options without one, and the rest.
struct Arguments {
    values: BTreeMap<String, String>,
    flags: Vec<String>,
    rest: Vec<PathBuf>,
}

impl Arguments {
    fn parse(
        mut args: impl Iterator<Item = String>,
        valued: &[&str],
        flags: &[&str],
    ) -> Result<Self> {
        let mut parsed = Self {
            values: BTreeMap::new(),
            flags: Vec::new(),
            rest: Vec::new(),
        };
        while let Some(arg) = args.next() {
            if valued.contains(&arg.as_str()) {
                let value = args
                    .next()
                    .ok_or_else(|| Error::Usage(format!("{arg} needs a value")))?;
                parsed.values.insert(arg, value);
            } else if flags.contains(&arg.as_str()) {
                parsed.flags.push(arg);
            } else if arg.starts_with('-') {
                return Err(Error::Usage(format!("unknown option {arg}\n{USAGE}")));
            } else {
                parsed.rest.push(arg.into());
            }
        }
        Ok(parsed)
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn required(&self, name: &str) -> Result<&str> {
        self.value(name)
            .ok_or_else(|| Error::Usage(format!("{name} is missing\n{USAGE}")))
    }

    fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|flag| flag == name)
    }

    fn path(&self, name: &str, variable: &str, default: &str) -> PathBuf {
        self.value(name)
            .map(PathBuf::from)
            .or_else(|| std::env::var_os(variable).map(PathBuf::from))
            .unwrap_or_else(|| default.into())
    }

    fn setup(&self) -> Result<Setup> {
        Ok(Setup {
            app: App::parse(self.value("--app").unwrap_or("new"))?,
            engine: Kind::parse(self.value("--engine").unwrap_or("predict"))?,
            receipts: !self.flag("--no-receipts") && !self.flag("--no-hints"),
            hints: !self.flag("--no-hints"),
        })
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("yebisu-typing-lab: {error}");
            let mut source = std::error::Error::source(&error);
            while let Some(cause) = source {
                eprintln!("  caused by: {cause}");
                source = cause.source();
            }
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("record") => run_record(args),
        Some("replay") => run_replay(args),
        Some("explain") => run_explain(args),
        _ => Err(Error::Usage(USAGE.to_owned())),
    }
}

fn run_record(args: impl Iterator<Item = String>) -> Result<()> {
    let valued = [
        "--script",
        "--out",
        "--hc",
        "--programs",
        "--typists",
        "--uplink",
    ];
    let args = Arguments::parse(args, &valued, &[])?;
    let options = Options {
        hc: args.path("--hc", "YEBISU_LAB_HC", "herdr-core"),
        programs: args.path(
            "--programs",
            "YEBISU_LAB_PROGRAMS",
            "tools/typing-lab/programs",
        ),
        typists: args.path("--typists", "YEBISU_LAB_TYPISTS", "."),
        uplink: args.value("--uplink").map(Profile::parse).transpose()?,
    };
    let told = record_to(
        Path::new(args.required("--script")?),
        Path::new(args.required("--out")?),
        &options,
    )?;
    println!("{told}");
    Ok(())
}

/// The recordings in `paths`, directories searched, by name.
fn recordings(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    fn search(path: &Path, found: &mut Vec<PathBuf>) -> Result<()> {
        if !path.is_dir() {
            found.push(path.to_owned());
            return Ok(());
        }
        let mut entries = std::fs::read_dir(path)
            .and_then(|entries| {
                entries
                    .map(|entry| Ok(entry?.path()))
                    .collect::<std::io::Result<Vec<_>>>()
            })
            .map_err(Error::at(path))?;
        entries.sort();
        for entry in entries {
            if entry.is_dir() || entry.extension().is_some_and(|kind| kind == "jsonl") {
                search(&entry, found)?;
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    for path in paths {
        search(path, &mut found)?;
    }
    if found.is_empty() {
        return Err(Error::Usage(format!("no recordings given\n{USAGE}")));
    }
    Ok(found)
}

/// Does `work` for every number below `count` on up to `jobs` threads.
fn parallel<T: Send>(count: usize, jobs: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..jobs.clamp(1, count.max(1)))
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= count {
                            return done;
                        }
                        done.push((index, work(index)));
                    }
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| match thread.join() {
                Ok(done) => done,
                Err(panic) => std::panic::resume_unwind(panic),
            })
            .collect()
    });
    done.sort_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, value)| value).collect()
}

fn run_replay(args: impl Iterator<Item = String>) -> Result<()> {
    let args = Arguments::parse(
        args,
        &["--net", "--engine", "--app", "--jobs"],
        &["--json", "--files", "--no-receipts", "--no-hints"],
    )?;
    let profiles = Profile::list(args.required("--net")?)?;
    let setup = args.setup()?;
    let paths = recordings(&args.rest)?;
    let jobs = args
        .value("--jobs")
        .map_or(Ok(4), str::parse)
        .map_err(|_| Error::Usage("--jobs needs a number".to_owned()))?;
    let results = parallel(paths.len(), jobs, |index| {
        let loaded = Loaded::read(&paths[index])?;
        let scores: Vec<Totals> = profiles
            .iter()
            .map(|profile| score(&loaded, profile, &setup))
            .collect();
        Ok((loaded, scores))
    })
    .into_iter()
    .collect::<Result<Vec<_>>>()?;

    let mut nets = Vec::new();
    for (index, profile) in profiles.iter().enumerate() {
        let mut programs: BTreeMap<String, Totals> = BTreeMap::new();
        let mut total = Totals::default();
        for (loaded, scores) in &results {
            let program = title(&loaded.session.header);
            programs.entry(program).or_default().add(&scores[index]);
            total.add(&scores[index]);
        }
        if args.flag("--json") {
            let files: Vec<_> = results
                .iter()
                .map(|(loaded, scores)| {
                    json!({
                        "file": loaded.path,
                        "name": loaded.session.header.name,
                        "program": title(&loaded.session.header),
                        "lang": loaded.session.header.lang,
                        "redraw_ms": loaded.truths.redraw as f64 / 1000.0,
                        "score": scores[index].json(),
                    })
                })
                .collect();
            let programs: BTreeMap<_, _> = programs
                .iter()
                .map(|(name, totals)| (name, totals.json()))
                .collect();
            nets.push(json!({
                "net": profile.name,
                "files": files,
                "programs": programs,
                "total": total.json(),
            }));
            continue;
        }
        println!(
            "\n{} | engine {} | app {}",
            profile.name,
            setup.engine.name(),
            setup.app.name
        );
        println!("{}", headings());
        if args.flag("--files") {
            for (loaded, scores) in &results {
                println!("{}", line(&loaded.session.header.name, &scores[index]));
            }
            println!();
        }
        for (name, totals) in &programs {
            println!("{}", line(name, totals));
        }
        println!("{}", line("TOTAL", &total));
    }
    if args.flag("--json") {
        let report = json!({
            "engine": setup.engine.name(),
            "app": setup.app.name,
            "receipts": setup.receipts,
            "hints": setup.hints,
            "nets": nets,
        });
        println!("{report}");
    }
    Ok(())
}

fn run_explain(args: impl Iterator<Item = String>) -> Result<()> {
    let args = Arguments::parse(
        args,
        &["--net", "--engine", "--app"],
        &["--all", "--no-receipts", "--no-hints"],
    )?;
    let profile = Profile::parse(args.required("--net")?)?;
    let setup = args.setup()?;
    let [file] = args.rest.as_slice() else {
        return Err(Error::Usage(format!("explain needs one file\n{USAGE}")));
    };
    let loaded = Loaded::read(file)?;
    print!("{}", explain(&loaded, &profile, &setup, args.flag("--all")));
    Ok(())
}
