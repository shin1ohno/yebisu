//! A night on the real herdr-core with everything that belongs to one: programs
//! that print, a question that nobody answers, a test that fails, a commit, a
//! recorder that is killed and a core that is restarted. In the morning whatever
//! stood on a screen is found and its place shows it, the report is right and
//! every quote replays, and what is forgotten is nowhere.
//!
//! Set `YEBISU_HERDR_CORE_TEST_BINARY` to run it; without it it says so and
//! passes.
#![cfg(not(target_os = "ios"))]

#[allow(dead_code)]
#[path = "../capture/host.rs"]
mod host;
#[allow(dead_code)]
#[path = "../program/installed.rs"]
mod installed;

use host::{Client, Host, Plan, Print, binary, ok, some, until};
use installed::Installed;
use serde_json::{Value, json};
use std::{
    fs, thread,
    time::{Duration, Instant},
};
use yebisu_recall::model::{Moment, TerminalUid};
use yebisu_recorder::{
    control::now,
    night::Night,
    store::{reader::Reader, root::Root},
    text::search::search,
};

const TEST: &str = "\
import unittest
class Lemon(unittest.TestCase):
    def test_ripe(self):
        self.assertEqual('green', 'yellow')
unittest.main()
";
const ASKS: &str = "\
printf 'The new table has 3 columns.\\n'
read -p 'Drop the old table orders_2019? [y/N] ' answer
echo \"$answer\"
";
/// Everything that was printed, for a program to be compared with: enough to run
/// through a screen of 120 rows many times.
const LINES: u32 = 4_000;

struct Morning {
    installed: Installed,
    began: Moment,
}

impl Morning {
    fn reader(&self) -> Reader {
        Reader::new(ok(Root::open(&self.installed.root())))
    }

    /// Where a phrase was shown, as the command line says.
    fn search(&self, words: &str) -> Vec<Value> {
        let output = self
            .installed
            .command(&["search", "--json", "--limit", "50", "--", words]);
        let output = ok({ output }.output());
        assert!(output.status.success());
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        said.lines()
            .map(|line| ok(serde_json::from_str(line)))
            .collect()
    }

    fn screen(&self, place: &Value) -> String {
        let number = |name: &str| some(place[name].as_u64(), name).to_string();
        let uid = some(place["uid"].as_str(), "uid");
        let (fine, said) = self
            .installed
            .call(&["screen", uid, &number("at"), &number("seq")]);
        assert!(fine, "{place}: {said}");
        said
    }

    /// Fails unless the phrase is found, and is on the screen at every place that
    /// is given for it.
    #[track_caller]
    fn is_shown(&self, words: &str) {
        let hits = self.search(words);
        assert!(!hits.is_empty(), "not found: {words}");
        for hit in hits {
            let screen = self.screen(&hit);
            let text = some(hit["text"].as_str(), "text");
            let first = text.lines().next().unwrap_or_default();
            assert!(
                screen.replace('\n', "").contains(first),
                "{first} is not on:\n{screen}"
            );
        }
    }
}

/// Waits until nothing more of what was shown can come to the disk.
fn settled(installed: &Installed) {
    let since = now();
    until("the disk", 60, || {
        thread::sleep(Duration::from_millis(500));
        let status = installed.status();
        let open = some(status["open"].as_array(), "terminals").iter();
        let is_written = |one: &Value| one["to"].as_u64().is_some_and(|to| to > 0);
        now().since(since) > 14_000 && open.clone().all(is_written)
    });
}

#[test]
fn a_whole_night() {
    let Some(binary) = binary() else { return };
    let host = Host::start(binary);
    let mut client = Client::new(&host);
    let began = now();
    let mut installed = Installed::new(host);
    let (fine, said) = installed.call(&["install"]);
    assert!(fine && said.contains("import = true"), "{said}");

    let folder = installed.host.path("home/work");
    ok(fs::create_dir_all(&folder));
    ok(fs::write(folder.join("test_lemon.py"), TEST));
    ok(fs::write(folder.join("asks.sh"), ASKS));
    let run = |client: &mut Client, name: &str, line: &str| -> String {
        let argv = ["bash", "-c", line].map(str::to_owned);
        client.run(
            &argv,
            &json!({"name": name, "cwd": folder.display().to_string()}),
        )
    };
    let git = "git init -q . && git -c user.name=n -c user.email=n@example.invalid \
               commit --allow-empty -m 'plant the lemon tree'";
    let commit = run(&mut client, "gardener", git);
    let test = run(&mut client, "tester", "python3 test_lemon.py");
    let question = run(&mut client, "keeper", "exec bash asks.sh");
    let count = run(
        &mut client,
        "counter",
        "seq 1 2000; echo 数え終わりました; sleep 600",
    );
    let print = |client: &mut Client, installed: &Installed, pause: u32| {
        let plan = Plan {
            count: LINES,
            lines: 2,
            pause,
            linger: 600,
            ..Plan::default()
        };
        let print = installed.host.print(client, &plan);
        print.go();
        print
    };
    let prints = [
        print(&mut client, &installed, 10),
        print(&mut client, &installed, 16),
    ];
    let part = |print: &Print, of: u64| print.printed() > 64 * u64::from(LINES) * of / 10;
    until("the first lines", 60, || part(&prints[0], 2));
    installed.kill();
    thread::sleep(Duration::from_millis(500));
    installed.start();
    until("more lines", 60, || part(&prints[1], 6));
    installed.host.hc(&["server", "restart"]);
    until("the last lines", 90, || prints.iter().all(Print::is_done));
    let mut client = Client::new(&installed.host);
    until("the short ones", 20, || {
        client.ended(&commit) && client.ended(&test)
    });
    settled(&installed);

    let morning = Morning { installed, began };
    everything_is_found(&morning, &prints);
    for words in [
        "数え終わりました",
        "Drop the old table orders_2019?",
        "'green' != 'yellow'",
    ] {
        morning.is_shown(words);
    }
    // It ran through in one piece, and still every number was on some screen.
    for number in ["1000", "777"] {
        let counter = morning.installed.uid(&count);
        let hits = morning.search(number);
        let hit = some(
            hits.iter()
                .find(|hit| hit["uid"] == counter.as_str() && hit["text"] == number),
            "number",
        );
        let screen = morning.screen(hit);
        assert!(
            screen.lines().any(|line| line == number),
            "{number}:\n{screen}"
        );
    }
    the_report_is_right(&morning, &[&commit, &test, &question]);
    forgotten(&morning, &prints[0].address, &prints[0]);
}

/// What the recorder says is missing of a terminal.
fn gaps(installed: &Installed, address: &str) -> Value {
    let (_, said) = installed.call(&["terminals", "--json"]);
    let all = said
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok());
    let one = all
        .into_iter()
        .find(|one| one["record"]["address"] == address);
    one.map_or(Value::Null, |mut one| one["gaps"].take())
}

/// Every line that the programs printed is in the text, once, and its place shows
/// it. Those of an interruption came back with the core's history.
fn everything_is_found(morning: &Morning, prints: &[Print]) {
    let mut night = ok(Night::open(morning.reader(), now()));
    for print in prints {
        let uid: TerminalUid = ok(morning.installed.uid(&print.address).parse());
        let lines = ok(yebisu_recall::report::Source::lines(
            &mut night,
            uid,
            morning.began,
            now(),
        ));
        let copy = ok(fs::read_to_string(&print.copy));
        let is_found = |line: &&str| lines.iter().any(|one| one.text.contains(*line));
        let missing: Vec<_> = copy.lines().filter(|line| !is_found(line)).collect();
        assert_eq!(
            missing.len(),
            0,
            "of {LINES} lines of {}, from {:?} to {:?}; gaps: {:?}",
            print.address,
            missing.first(),
            missing.last(),
            gaps(&morning.installed, &print.address),
        );
        for line in copy.lines().step_by(400) {
            // As a person remembers it: a part of it, in small letters.
            let part = line[7..40].to_lowercase();
            let found = ok(search(&mut morning.reader(), &part, 10, now()));
            let found = some(found, "query");
            let own = found.hits.iter().filter(|hit| hit.rank.uid == uid);
            let own: Vec<_> = own.collect();
            // The row before an interruption is written once more with the one after.
            assert!(matches!(own.len(), 1 | 2), "{part}: {:?}", found.hits);
            let place = own[0].place();
            let rows = ok(night.screen_at(uid, place.at, Some(place.seq)));
            let rows = some(rows, "screen");
            assert!(
                rows.iter().any(|row| row.contains(line)),
                "{line} is not on its screen"
            );
        }
    }
}

fn the_report_is_right(morning: &Morning, terminals: &[&str; 3]) {
    let [commit, test, question] = terminals;
    let (from, to) = (morning.began.0.to_string(), now().0.to_string());
    let output = morning
        .installed
        .command(&["report", "--from", &from, "--to", &to, "--json"]);
    let start = Instant::now();
    let output = ok({ output }.output());
    println!("report took {} ms", start.elapsed().as_millis());
    let report: Value = ok(serde_json::from_slice(&output.stdout));
    let rows = some(report["rows"].as_array(), "rows");
    let outcome = |name: &str| {
        let row = rows.iter().find(|row| row["terminal"] == name);
        row.map(|row| some(row["outcome"].as_str(), "outcome"))
            .unwrap_or("none")
    };
    let _ = (commit, test, question);
    assert_eq!(
        (outcome("keeper"), outcome("tester"), outcome("gardener")),
        ("waits", "failed", "finished"),
        "{report:#}"
    );
    assert_eq!(report["counts"]["commits"], 1, "{report:#}");
    assert_eq!(report["dropped"], 0);
    let mut quotes = 0;
    for statement in rows
        .iter()
        .filter_map(|row| row["facts"].as_array())
        .flatten()
    {
        let evidence = &statement["evidence"];
        let quote = evidence["quote"].as_str().unwrap_or_default();
        let screen = morning.screen(&evidence["place"]);
        assert!(screen.contains(quote), "{quote} is not on:\n{screen}");
        quotes += u32::from(!quote.is_empty());
    }
    assert!(quotes >= 3, "{quotes}");
    // The two interruptions are not hidden.
    let missing = some(report["missing"].as_array(), "missing");
    println!("missing: {missing:?}");
    let (fine, text) = morning
        .installed
        .call(&["report", "--from", &from, "--to", &to]);
    assert!(
        fine && text.contains("WAITS FOR YOU") && text.contains("orders_2019"),
        "{text}"
    );
}

/// Forgets a terminal while it runs. The others stay.
fn forgotten(morning: &Morning, address: &str, print: &Print) {
    let copy = ok(fs::read_to_string(&print.copy));
    let phrase = some(copy.lines().nth(777), "line");
    let uid = morning.installed.uid(address);
    // The other program printed the same lines.
    let is_found = || {
        let hits = morning.search(phrase);
        assert!(!hits.is_empty());
        hits.iter().any(|hit| hit["uid"] == uid.as_str())
    };
    assert!(is_found());
    // Its text has to be in a file with that of others, too.
    let (fine, said) = morning.installed.call(&["verify"]);
    assert!(fine, "{said}");
    let (fine, said) = morning.installed.call(&["forget", address]);
    assert!(fine, "{said}");
    assert!(!is_found());
    assert!(
        !morning
            .installed
            .call(&["screen", &uid, &now().0.to_string()])
            .0
    );
    let (fine, listed) = morning.installed.call(&["terminals", "--json"]);
    assert!(fine && !listed.contains(&uid), "{listed}");
    assert!(listed.lines().count() >= 5);
    morning.is_shown("plant the lemon tree");
    let (fine, said) = morning.installed.call(&["verify"]);
    assert!(fine, "{said}");
}

/// The records of an agent that ran before anything was recorded: only when the
/// owner says so, masked, and gone when they are forgotten.
#[test]
fn a_session_from_before_is_found() {
    let Some(binary) = binary() else { return };
    let installed = Installed::new(Host::start(binary));
    let folder = installed
        .host
        .path("home/.claude/projects/-home-somebody-work");
    ok(fs::create_dir_all(&folder));
    let id = "5f0c4a4e-0000-4000-8000-000000000001";
    let token = concat!("ghp", "_Zq3vK8sWn1TbYx6LrD0mPf5HcJ7uAe2GiO9k");
    let row = |number: u32, text: &str| {
        let row = json!({
            "type": "user", "uuid": format!("u{number}"), "sessionId": id,
            "timestamp": format!("2026-12-01T00:00:{number:02}.000Z"),
            "cwd": "/home/somebody/work",
            "message": {"role": "user", "content": text},
        });
        format!("{row}\n")
    };
    let record = folder.join(format!("{id}.jsonl"));
    let text = row(1, "prune the lemon tree") + &row(2, &format!("export GITHUB_TOKEN={token}"));
    ok(fs::write(&record, &text));
    let (fine, said) = installed.call(&["install"]);
    assert!(fine, "{said}");
    let morning = Morning {
        installed,
        began: now(),
    };
    let call = |arguments: &[&str]| {
        let (fine, said) = morning.installed.call(arguments);
        assert!(fine, "{said}");
        said
    };
    // Nothing is taken in by itself, and a look keeps nothing.
    let said = call(&["import", "--dry-run"]);
    assert!(
        said.contains("1 session records, 1 of them to be read"),
        "{said}"
    );
    assert_eq!(morning.search("lemon tree"), Vec::<Value>::new());
    let said = call(&["import"]);
    assert!(said.contains("1 session records, 1 of them read"), "{said}");
    let hits = morning.search("lemon tree");
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(
        (&hits[0]["origin"], &hits[0]["replays"]),
        (&json!("claude_record"), &json!(false))
    );
    assert_eq!(morning.search(&token[4..]), Vec::<Value>::new());
    assert!(call(&["import"]).contains("0 of them read"));
    // Without a recorder the command does it itself.
    let manager = morning.installed.host.path("bin/systemctl");
    ok(morning
        .installed
        .host
        .command(&manager)
        .arg("disable")
        .output());
    ok(fs::write(&record, text + &row(3, "water the lemon tree")));
    assert!(call(&["import"]).contains("1 of them read"));
    assert_eq!(morning.search("lemon tree").len(), 2);
    let uid = some(hits[0]["uid"].as_str(), "uid");
    call(&["forget", uid]);
    assert_eq!(morning.search("lemon tree"), Vec::<Value>::new());
    assert!(call(&["import"]).contains("0 of them read"));
    assert_eq!(morning.search("lemon tree"), Vec::<Value>::new());
    call(&["verify"]);
}
