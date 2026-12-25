//! The public table: the old app beside the new one, by group of programs.

use crate::{
    Result,
    net::{App, Profile},
    predictor::Kind,
    recording::Header,
    report::{Loaded, Setup, Totals, score},
};
use serde_json::{Map, Value, json};

/// The app before predicted echo.
pub const OLD_COMMIT: &str = "2c5fd08";

/// The groups in the order they are shown. A session with Japanese commits is
/// in its program's group too; the total counts it once.
const GROUPS: [(&str, &str); 8] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("vim", "vim"),
    ("shells", "Shells"),
    ("others", "Other editors and prompts"),
    ("japanese", "Japanese commits"),
    ("passwords", "Password prompts"),
    ("all", "All sessions"),
];

fn is_in(group: &str, header: &Header) -> bool {
    let program = match header.program.as_str() {
        "claude" => "claude",
        "codex" => "codex",
        "vim" => "vim",
        "bash" | "fish" | "zsh" => "shells",
        "password" => "passwords",
        _ => "others",
    };
    match group {
        "all" => true,
        "japanese" => header.lang.contains("ja"),
        _ => group == program,
    }
}

/// One JSON for all networks. `commit` names the engine that was built in.
pub fn numbers(
    loaded: &[Loaded],
    profiles: &[Profile],
    commit: &str,
    run: impl Fn(usize, &(dyn Fn(usize) -> [Totals; 2] + Sync)) -> Vec<[Totals; 2]>,
) -> Result<Value> {
    let old = Setup {
        app: App::parse("old")?,
        engine: Kind::None,
        receipts: false,
        hints: false,
    };
    let new = Setup {
        app: App::parse("new")?,
        engine: Kind::Predict,
        receipts: true,
        hints: true,
    };
    let mut nets = Vec::new();
    for profile in profiles {
        let scores = run(loaded.len(), &|index| {
            [&old, &new].map(|setup| score(&loaded[index], profile, setup))
        });
        let mut groups = Vec::new();
        for (id, name) in GROUPS {
            let mut sums = [Totals::default(), Totals::default()];
            for (session, scores) in loaded.iter().zip(&scores) {
                if is_in(id, &session.session.header) {
                    for (sum, score) in sums.iter_mut().zip(scores) {
                        sum.add(score);
                    }
                }
            }
            if sums[0].sessions == 0 {
                continue;
            }
            let [before, after] = sums.map(|sum| row(&sum));
            groups.push(json!({"id": id, "name": name, "old": before, "new": after}));
        }
        nets.push(json!({
            "net": profile.name,
            "rtt_ms": profile.rtt / 1000,
            "groups": groups,
        }));
    }
    let busy = loaded
        .iter()
        .filter(|loaded| loaded.session.header.busy_ms.is_some())
        .count();
    Ok(json!({
        "old": {"commit": OLD_COMMIT, "engine": "none", "app": "old"},
        "new": {"engine_commit": commit, "engine": "predict", "app": "new"},
        "sessions": loaded.len(),
        "sessions_on_a_busy_host": busy,
        "nets": nets,
    }))
}

fn row(totals: &Totals) -> Value {
    let all = totals.json();
    let picked: Map<String, Value> = [
        // keep-sorted start
        "final_cells_guessed",
        "final_cells_server",
        "first_ms_p50",
        "first_ms_p95",
        "grouped",
        "input_keys",
        "judged",
        "keys",
        "leaked",
        "mostly_unscored",
        "repair_frames_max",
        "secret_keys",
        "sessions",
        "unjudged",
        "unjudged_percent",
        "visible_percent",
        "wrong",
        "wrong_caret_per_1000",
        "wrong_per_1000",
        // keep-sorted end
    ]
    .into_iter()
    .map(|name| (name.to_owned(), all[name].clone()))
    .collect();
    Value::Object(picked)
}

#[cfg(test)]
#[path = "numbers_tests.rs"]
mod tests;
