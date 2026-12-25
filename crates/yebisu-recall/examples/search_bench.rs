//! Times the search on this machine.
//!
//! ```text
//! cargo run --release --example search_bench --features write -- build OUT.idx TEXT...
//! cargo run --release --example search_bench --features write -- search THREADS PHRASES INDEX...
//! ```
//!
//! `build` makes one index file of text files, each a terminal of its own whose
//! lines came a second apart. `search` looks for every line of PHRASES in all
//! the files as the app does, three times, and prints the best time of each.

use std::{
    error::Error,
    path::Path,
    sync::{Condvar, Mutex, PoisonError},
    time::Instant,
};
use yebisu_recall::index::{Hunt, IndexFile, Limits, Query};

type Files = Vec<IndexFile<Vec<u8>>>;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["build", out, texts @ ..] => build(out, texts),
        ["search", threads, phrases, files @ ..] if !files.is_empty() => {
            search(threads.parse()?, phrases, files)
        }
        _ => Err("usage: build OUT TEXT... | search THREADS PHRASES INDEX...".into()),
    }
}

#[cfg(not(feature = "write"))]
fn build(_: &str, _: &[&str]) -> Result<(), Box<dyn Error>> {
    Err("this needs --features write".into())
}

#[cfg(feature = "write")]
fn build(out: &str, texts: &[&str]) -> Result<(), Box<dyn Error>> {
    use yebisu_recall::{
        extract::Line,
        index::Builder,
        model::{HostId, Moment, Origin, Place, TerminalUid},
    };
    let started = Instant::now();
    let mut builder = Builder::new()?;
    let mut bytes = 0;
    for path in texts {
        let text = String::from_utf8_lossy(&std::fs::read(path)?).into_owned();
        let uid = TerminalUid::new(HostId([0; 16]), path, "", Moment(0));
        let mut lines = text.lines().enumerate().peekable();
        while let Some((number, text)) = lines.next() {
            let at = Moment(1_000 * number as u64);
            bytes += text.len();
            let line = Line {
                place: Place {
                    uid,
                    at,
                    seq: number as u64,
                },
                until: at,
                text: text.trim_end().to_owned(),
                joins_next: lines.peek().is_some_and(|(_, next)| !next.is_empty()),
            };
            builder.push(Origin::Core, &line)?;
        }
    }
    let file = builder.finish()?;
    std::fs::write(out, &file)?;
    println!(
        "{bytes} bytes of text, {} bytes of index, {:.1} s",
        file.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

fn search(threads: usize, phrases: &str, paths: &[&str]) -> Result<(), Box<dyn Error>> {
    let mut files = Files::new();
    for path in paths {
        files.push(IndexFile::open(std::fs::read(Path::new(path))?)?);
    }
    let resident: usize = files.iter().map(IndexFile::resident).sum();
    println!("{} files, {resident} bytes held in memory", files.len());
    let mut times = Vec::new();
    for phrase in std::fs::read_to_string(phrases)?.lines() {
        let Some(query) = Query::new(phrase) else {
            continue;
        };
        let mut best = f64::MAX;
        let mut shown = String::new();
        for _ in 0..3 {
            let started = Instant::now();
            let hunt = run(&files, &query, threads);
            best = best.min(started.elapsed().as_secs_f64() * 1e3);
            if !hunt.is_complete() {
                return Err("an index file is damaged".into());
            }
            let (more, is_exact) = hunt.more();
            let about = if is_exact { "" } else { "about " };
            shown = format!("{} hits, {about}{more} more", hunt.hits().len());
        }
        println!("{best:8.2} ms  {phrase}  {shown}");
        times.push(best);
    }
    times.sort_by(f64::total_cmp);
    let at = |share: usize| times.get((times.len().saturating_sub(1)) * share / 100);
    for share in [50, 95, 99, 100] {
        println!("p{share}: {:.2} ms", at(share).copied().unwrap_or_default());
    }
    Ok(())
}

fn run(files: &Files, query: &Query, threads: usize) -> Hunt {
    let extents = files.iter().zip(0..).map(|(file, id)| file.extent(id));
    let hunt = Mutex::new(Hunt::new(query.clone(), extents, &Limits::new(50)));
    let lock = || hunt.lock().unwrap_or_else(PoisonError::into_inner);
    let ready = Condvar::new();
    let work = || {
        let mut now = lock();
        loop {
            match now.next_task() {
                Some(task) => {
                    drop(now);
                    let file = files.get(task.file() as usize);
                    let done = file.and_then(|file| task.run(file).ok());
                    now = lock();
                    match done {
                        Some(done) => now.done(done),
                        None => now.failed(task.file()),
                    }
                    ready.notify_all();
                }
                None if now.is_running() => {
                    now = ready.wait(now).unwrap_or_else(PoisonError::into_inner);
                }
                None => return,
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads {
            scope.spawn(work);
        }
        work();
    });
    hunt.into_inner().unwrap_or_else(PoisonError::into_inner)
}
