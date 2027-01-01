//! What the recorder costs. Not run by default: the numbers mean something only
//! on a quiet host. `cargo test -p yebisu-recorder --test capture -- --ignored
//! --nocapture --test-threads 1`

use crate::{
    host::{Client, Host, Plan, Print, binary, ok, some, until},
    oracle::{is_exact, judge},
    recorder::{Outside, ended, usage},
    tape::Tape,
};
use serde_json::json;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn core(client: &mut Client) -> u32 {
    let status = ok(client.call("server.status", &json!({})));
    some(
        status["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok()),
        "pid",
    )
}

/// Processor time and memory with 20 terminals at 64 KB/s for 20 seconds.
#[test]
#[ignore = "a measurement"]
fn twenty_terminals_at_64_kilobytes_a_second() {
    let Some(binary) = binary() else { return };
    for (name, lines, pause) in [
        ("frames of 1 KB at 60 Hz", 16, 16),
        ("a line a millisecond", 1, 1),
    ] {
        let host = Host::start(binary.clone());
        let mut client = Client::new(&host);
        let core = core(&mut client);
        let recorder = Outside::start(&host);
        let plan = Plan {
            count: 20 * 1000 * lines / pause,
            lines,
            pause,
            linger: 1,
            ..Plan::default()
        };
        let prints: Vec<_> = (0..20).map(|_| host.print(&mut client, &plan)).collect();
        thread::sleep(Duration::from_secs(1));
        let (before, idle, _) = recorder.usage();
        let core_before = usage(core).0;
        prints.iter().for_each(Print::go);
        let since = Instant::now();
        until("the lines", 60, || {
            thread::sleep(Duration::from_millis(100));
            prints
                .iter()
                .all(|print| print.printed() >= u64::from(plan.count) * 64)
        });
        let seconds = since.elapsed().as_secs_f64();
        let ((after, now, most), core_after) = (recorder.usage(), usage(core).0);
        ended(&recorder.tapes, 20);
        println!(
            "{name}: {seconds:.1} s, recorder {:.2}% of a core, {} MB (idle {}, most {}), core {:.2}%",
            (after - before) / seconds * 100.0,
            now / 1024,
            idle / 1024,
            most / 1024,
            (core_after - core_before) / seconds * 100.0,
        );
        let mut total = (0, 0, 0);
        for print in &prints {
            let tape = Tape::of(&recorder.tapes, &print.address);
            let verdict = judge(&tape, print);
            total.0 += verdict.lost;
            total.1 += verdict.undeclared;
            total.2 += usize::from(is_exact(&tape, print));
        }
        println!(
            "  lost {}, undeclared {}, byte for byte {}/20",
            total.0, total.1, total.2
        );
        recorder.kill();
        assert_eq!((total.0, total.1, total.2), (0, 0, 20));
    }
}

/// How much longer a program printing 53 MB runs beside a recorder, and beside
/// a viewer that does nothing but read.
#[test]
#[ignore = "a measurement"]
fn a_program_printing_53_megabytes() {
    let Some(binary) = binary() else { return };
    const BESIDE: [&str; 3] = ["nobody", "a viewer", "the recorder"];
    let mut times = [const { Vec::new() }; 3];
    for round in 0..30 {
        let beside = round % 3;
        let host = Host::start(binary.clone());
        let mut client = Client::new(&host);
        let recorder = (beside == 2).then(|| Outside::start(&host));
        // `cat` writes as fast as the terminal takes it.
        let text = host.path("text");
        let letters = "abcdefghijklmnopqrstuvwxyz".repeat(2);
        let line = |n: u32| format!("L{n:09} {letters}\n");
        ok(fs::write(&text, (0..828_000).map(line).collect::<String>()));
        let (go, time) = (host.path("go"), host.path("time"));
        let script = format!(
            "import os,subprocess,time\nwhile not os.path.exists({go:?}): time.sleep(0.01)\n\
             a=time.monotonic();subprocess.run(['cat',{text:?}]);\
             open({time:?},'w').write(str(time.monotonic()-a))"
        );
        let argv = ["python3".to_owned(), "-c".to_owned(), script];
        let address = client.run(&argv, &json!({}));
        let viewer = (beside == 1).then(|| {
            let (viewer, address) = (Client::new(&host), address.clone());
            thread::spawn(move || viewer.watch(&address))
        });
        thread::sleep(Duration::from_millis(500));
        ok(fs::write(&go, ""));
        until("the end", 120, || client.ended(&address));
        times[beside].push(ok(ok(fs::read_to_string(&time)).parse::<f64>()));
        if let Some(viewer) = viewer {
            viewer
                .join()
                .unwrap_or_else(|_| panic!("the viewer failed"));
        }
        if let Some(recorder) = recorder {
            ended(&recorder.tapes, 1);
            let holes = Tape::of(&recorder.tapes, &address).holes();
            println!(
                "  round {round}: {} holes, recorder {:.2} s",
                holes.len(),
                recorder.usage().0
            );
            recorder.kill();
        }
    }
    for (name, times) in BESIDE.iter().zip(&mut times) {
        times.sort_by(f64::total_cmp);
        println!(
            "beside {name}, s: {times:.3?} median {:.3}",
            times[times.len() / 2]
        );
    }
}
