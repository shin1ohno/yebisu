//! What the demo herd holds when it starts: two made-up machines, an agent in
//! every state, and the `herdr-app` document that places them.
use super::{
    MACHINE, OTHER_MACHINE,
    agent::Agent,
    line::Line,
    record::{AgentState, Record},
    script,
    shell::Shell,
    terminal::{Program, Terminal},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The size of a terminal nobody has looked at.
pub(super) const SIZE: (u16, u16) = (80, 24);

const SHOP: Place = Place(
    "sp000000000000000000000000de0001",
    "tb000000000000000000000000de0001",
);
const SITE: Place = Place(
    "sp000000000000000000000000de0002",
    "tb000000000000000000000000de0002",
);
const NOTES: Place = Place(SENSORS, "tb000000000000000000000000de0003");
const IMPORT: Place = Place(SENSORS, "tb000000000000000000000000de0004");
const FILTER: Place = Place(SENSORS, "tb000000000000000000000000de0005");
const SENSORS: &str = "sp000000000000000000000000de0003";

/// A space and a tab of the document.
#[derive(Clone, Copy)]
struct Place(&'static str, &'static str);

/// A live terminal with nothing reported yet.
pub(super) fn record(address: String, cwd: &str, pid: i32, created_ms: u64) -> Record {
    Record {
        address,
        argv: Vec::new(),
        cols: SIZE.0,
        rows: SIZE.1,
        created_ms,
        cwd: cwd.to_owned(),
        exit_code: None,
        finished_ms: None,
        foreground: None,
        keep: true,
        labels: BTreeMap::new(),
        name: None,
        parent: None,
        pid,
        reason: None,
        status: None,
        status_ms: created_ms,
        title: None,
        turn: 0,
    }
}

struct Seed {
    address: &'static str,
    cwd: &'static str,
    place: Place,
    /// The last turn a person has seen.
    seen: u64,
    parent: Option<&'static str>,
    agent: Option<Agent>,
    printed: Vec<Line>,
}

/// The terminals the demo starts with.
pub(super) fn terminals(now_ms: u64) -> Vec<Terminal> {
    seeds(now_ms)
        .into_iter()
        .zip(4_201..)
        .map(|(seed, pid)| {
            let mut record = record(seed.address.to_owned(), seed.cwd, pid, now_ms);
            let machine = record.machine().to_owned();
            let program = match seed.agent {
                Some(agent) => Program::Agent(Box::new(agent)),
                None => Program::Shell(Shell::new(&machine, seed.cwd)),
            };
            let app = match &program {
                Program::Agent(agent) => agent.status().app,
                _ => Shell::new(&machine, seed.cwd).name().to_owned(),
            };
            record.argv = vec![app];
            record.parent = seed.parent.map(str::to_owned);
            record.labels = [
                ("herdr.space", seed.place.0.to_owned()),
                ("herdr.tab", seed.place.1.to_owned()),
                ("herdr.seen", seed.seen.to_string()),
            ]
            .map(|(name, value)| (name.to_owned(), value))
            .into();
            Terminal::new(record, program, seed.printed)
        })
        .collect()
}

fn seeds(now_ms: u64) -> Vec<Seed> {
    let shell = |address, cwd, place| Seed {
        address,
        cwd,
        place,
        seen: 0,
        parent: None,
        agent: None,
        printed: vec![],
    };
    let agent = |address, cwd, place, seen, agent, printed| Seed {
        seen,
        agent: Some(agent),
        printed,
        ..shell(address, cwd, place)
    };
    let helper = |seed: Seed| Seed {
        parent: Some("lab/t2"),
        ..seed
    };
    let sensors = "/home/demo/sensors";
    vec![
        agent(
            "t1",
            "/home/demo/shop",
            SHOP,
            2,
            Agent::new(
                "claude",
                AgentState::Blocked,
                "Fix the checkout total",
                "Run cargo test -p checkout?",
                2,
            ),
            script::said(
                "The checkout total is one yen off with tax. Can you fix it?",
                &[
                    "The total rounds each line, and then the sum again.",
                    "I now round once, at the end, in src/cart.rs.",
                    "I want to run the tests.",
                ],
            ),
        ),
        shell("t2", "/home/demo/shop", SHOP),
        agent(
            "t3",
            "/home/demo/site",
            SITE,
            0,
            Agent::new(
                "codex",
                AgentState::Working,
                "Move the site to the new layout",
                &script::moving(40),
                0,
            )
            .busy(script::long_job(now_ms, 40), Some(40)),
            script::said(
                "Move every page to the new layout.",
                &["I found 10 pages. I move them one at a time."],
            ),
        ),
        agent(
            "lab/t1",
            sensors,
            NOTES,
            2,
            Agent::new(
                "claude",
                AgentState::Done,
                "Write the calibration notes",
                "Wrote docs/calibration.md",
                3,
            ),
            script::said(
                "センサーの校正手順をまとめて。",
                &[
                    "docs/calibration.md に手順を 6 つ書きました。",
                    "3 番目の温度だけ、値を確認してください。",
                ],
            ),
        ),
        agent(
            "lab/t2",
            sensors,
            IMPORT,
            1,
            Agent::new(
                "claude",
                AgentState::Idle,
                "Plan the data import",
                "Waiting for two helpers",
                1,
            ),
            script::said(
                "Plan the import of last spring's data.",
                &["I started two helpers. I go on when you have read their results."],
            ),
        ),
        helper(agent(
            "lab/t3",
            sensors,
            IMPORT,
            0,
            Agent::new(
                "claude",
                AgentState::Working,
                "Read the CSV samples",
                "Reading samples",
                0,
            )
            .busy(script::helper(now_ms), None),
            script::said("Read the CSV samples and list the columns.", &[]),
        )),
        helper(agent(
            "lab/t4",
            sensors,
            IMPORT,
            1,
            Agent::new(
                "claude",
                AgentState::Idle,
                "Check the units",
                "All values are in °C",
                1,
            ),
            script::said("Check the units.", &["All values are in °C."]),
        )),
        agent(
            "lab/t5",
            sensors,
            FILTER,
            0,
            Agent::new(
                "codex",
                AgentState::Error,
                "Tune the spike filter",
                "The model is overloaded (529)",
                0,
            ),
            script::said("Make the filter ignore single spikes.", &[]),
        ),
        shell("lab/t6", sensors, FILTER),
    ]
}

/// The document that places the seeded terminals, as the official app
/// writes it.
pub(super) fn document() -> Value {
    let block = |number: u32, terminal: &str| json!({"id": format!("p{number:032x}"), "type": "block", "content": {"terminal": terminal}});
    let tab = |place: Place, name: &str, kind: &str, children: Vec<Value>| {
        json!({"id": place.1, "name": name,
            "root": {"id": place.1, "type": kind, "children": children}})
    };
    let space = |id: &str, name: String, folder: &str, tabs: Vec<Value>| json!({"id": id, "name": name, "folder": folder, "tabs": tabs});
    let helpers = json!({"id": format!("s{:032x}", 0xde_0001), "type": "column",
        "children": [block(0xde_0006, "lab/t3"), block(0xde_0007, "lab/t4")]});
    let import = vec![block(0xde_0005, "lab/t2"), helpers];
    let filter = vec![block(0xde_0008, "lab/t5"), block(0xde_0009, "lab/t6")];
    let shop = vec![block(0xde_0001, "t1"), block(0xde_0002, "t2")];
    json!({"spaces": [
        space(SHOP.0, format!("{MACHINE} · shop"), "/home/demo/shop",
            vec![tab(SHOP, "checkout", "row", shop)]),
        space(SITE.0, format!("{MACHINE} · site"), "/home/demo/site",
            vec![tab(SITE, "layout", "row", vec![block(0xde_0003, "t3")])]),
        space(SENSORS, format!("{OTHER_MACHINE} · sensors"), "/home/demo/sensors", vec![
            tab(NOTES, "notes", "row", vec![block(0xde_0004, "lab/t1")]),
            tab(IMPORT, "import", "row", import),
            tab(FILTER, "filter", "column", filter),
        ]),
    ]})
}
