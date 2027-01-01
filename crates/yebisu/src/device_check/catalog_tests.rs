//! The shipped catalog against what the app can do: a name nobody knows would
//! only show on the iPad, as a gesture that could not be arranged.
use super::{acts, auto, practice};
use crate::{settings::Values, shell::HerdrKind};
use std::collections::BTreeMap;
use yebisu_check::{
    catalog::{Act, Catalog, Claim, Cycle, Gesture, Program, cycle::KEY_REPORTS},
    checks::Check,
};

/// Arguments about fields that stay empty: an event without them fits none, and
/// "never by an old client" would be true of every app. Why, and what would give
/// it, is in docs/device-session.md ("Reads that are missing").
const EMPTY_FIELDS: &[&str] = &[
    // keep-sorted start
    "characters",
    "usage",
    // keep-sorted end
];

/// Parts that nothing says it painted.
const NOT_DRAWN: &[&str] = &[
    // keep-sorted start
    "clause",
    "window_controls",
    // keep-sorted end
];

/// Screen facts of the groups that nobody writes: whole names, or the end of
/// one for every field of its group.
const EMPTY_FACTS: &[&str] = &[
    // keep-sorted start
    "form.*.closed_by",
    "form.*.reason",
    "form.*.rows",
    "form.*.selected",
    "rename.rows",
    "rename.selected",
    "search.reason",
    "search.selected",
    // keep-sorted end
];

/// Whether `named` is the fact `key`, or one of a form's.
fn is_fact(named: &str, key: &str) -> bool {
    match named.split_once(".*.") {
        Some((group, part)) => {
            key.starts_with(&format!("{group}.")) && key.ends_with(&format!(".{part}"))
        }
        None => named == key,
    }
}

/// What an object of a check asks for by its arguments that nobody records.
fn arguments(parts: &serde_json::Map<String, serde_json::Value>) -> Vec<String> {
    use serde_json::Value;
    let named = |name: &str| parts.get(name).and_then(Value::as_str).unwrap_or_default();
    let mut found: Vec<String> = Vec::new();
    for (name, part) in parts {
        let given = match part {
            Value::Null => false,
            Value::Object(part) => !part.is_empty(),
            _ => true,
        };
        let empty = match name.as_str() {
            "above" | "below" | "centred_on" | "clear_of" | "drawn" | "ended_off" | "ended_on"
            | "inside" | "left_of" | "on" | "part" | "spans" | "text" => {
                part.as_str().is_some_and(|part| NOT_DRAWN.contains(&part))
            }
            // iPadOS says so about a notification only.
            "accepted" => named("to") != "notification",
            "pointer" => part == "pencil",
            // The session saves no picture of its own.
            "by" => named("is") == "picture" && part == "app",
            name => EMPTY_FIELDS.contains(&name),
        };
        if given && empty {
            found.push(name.clone());
        }
    }
    let key = match named("is") {
        "screen" => named("key"),
        _ => named("screen"),
    };
    if EMPTY_FACTS.iter().any(|named| is_fact(named, key)) {
        found.push(key.to_owned());
    }
    found
}

/// What of a claim reads something the recorder does not write.
fn unrecorded(claim: &Claim) -> Vec<String> {
    fn names(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::Object(parts) => {
                let asked = arguments(parts);
                found.extend(asked.into_iter().map(|name| format!("{name}, asked for")));
                for (name, part) in parts {
                    match (name.as_str(), part.as_str()) {
                        ("is" | "check" | "fact" | "same_as", Some(named)) => {
                            found.push(named.to_owned());
                        }
                        ("fact" | "same_as", None) => {
                            let named = part.as_object().and_then(|fact| fact.keys().next());
                            found.extend(named.cloned());
                        }
                        _ => {}
                    }
                    names(part, found);
                }
            }
            serde_json::Value::Array(parts) => parts.iter().for_each(|part| names(part, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for check in claim.only_if.iter().chain(&claim.checks) {
        names(&serde_json::json!(check), &mut found);
    }
    found.retain(|name| name.ends_with(", asked for"));
    found.sort();
    found.dedup();
    let named = found.into_iter();
    named
        .map(|name| format!("nobody records {name} yet"))
        .collect()
}

/// The gesture `{"id":"g",...}` with these acts before it.
fn with_acts(acts: &str) -> Vec<String> {
    let text = format!(
        r#"{{"id": "m", "stages": [{{"id": "s", "title": "s", "setup": []}}], "gestures": [
         {{"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5, "settle_ms": 100000,
          "prepare": [{acts}],
          "claims": [{{"items": ["m/1"], "say": "x", "source": "auto",
                      "checks": [{{"check": "seen", "what": {{"is": "any_input"}},
                                  "times": {{"at_least": 1}}}}]}}]}}]}}"#
    );
    mistakes(&Catalog::parse(&text).unwrap_or_else(|error| panic!("{error}")))
}

/// Everything the app would refuse, one line each.
fn mistakes(catalog: &Catalog) -> Vec<String> {
    catalog
        .gestures
        .iter()
        .flat_map(|gesture| {
            of_gesture(gesture)
                .into_iter()
                .map(|why| format!("{}: {why}", gesture.id))
        })
        .collect()
}

fn of_gesture(gesture: &Gesture) -> Vec<String> {
    let first = gesture.prepare.iter().map(|act| (act, true));
    let cued = gesture.cues.iter().map(|cue| (&cue.act, false));
    let cycle = gesture.cycle.iter().flat_map(|cycle| cycle.acts());
    let cued = cued.chain(cycle.map(|act| (act, false)));
    let mut found: Vec<String> = Vec::new();
    let mut run: Vec<&str> = Vec::new();
    if let Some(cycle) = &gesture.cycle {
        found.extend(of_cycle(cycle, gesture));
    }
    for (act, first) in first.chain(cued) {
        found.extend(acts::unable(act).map(|error| error.to_string()));
        match act {
            Act::Set { option, value } => {
                let refused = acts::set(&mut Values::default(), option, value).err();
                found.extend(refused.map(|error| error.to_string()));
            }
            Act::Open { host, .. } => found.extend(acts::kind(host).err().map(|e| e.to_string())),
            Act::Auto { name } => {
                run.push(name);
                found.extend(auto::misnamed(name, first));
            }
            _ => {}
        }
    }
    for claim in &gesture.claims {
        found.extend(unrecorded(claim));
    }
    found.extend(strangers(gesture));
    let acts: Vec<&Act> = gesture.acts().collect();
    for check in gesture.claims.iter().flat_map(Claim::every_check) {
        if let Check::Selects { block, .. } = check
            && !acts.iter().any(|act| prints(act, block))
        {
            found.push(format!("no host prints {block:?} to be selected"));
        }
    }
    for check in gesture.claims.iter().flat_map(Claim::every_check) {
        if let Check::Auto { name } = check
            && !run.contains(&name.as_str())
        {
            found.push(format!("nothing runs the check {name}"));
        }
    }
    found
}

/// The settings of a cycle that no act names, and the host it is about.
fn of_cycle(cycle: &Cycle, gesture: &Gesture) -> Vec<String> {
    let listed = cycle.states.iter().flatten();
    let varied = cycle.vary.iter();
    let varied = varied.flat_map(|vary| vary.values.iter().map(|value| (&vary.option, value)));
    let settings = listed
        .chain(varied)
        .filter(|(name, _)| *name != KEY_REPORTS);
    let mut found: Vec<String> = settings
        .filter_map(|(name, value)| acts::set(&mut Values::default(), name, value).err())
        .map(|error| error.to_string())
        .collect();
    let opens = |act: &Act| matches!(act, Act::Open { host, .. } if *host == cycle.host);
    if !gesture.acts().any(opens) {
        found.push(format!("no act opens {}", cycle.host));
    }
    found
}

/// Commands of yebisu that only one Herdr has. `acts_run` shows that the table
/// is whole.
pub(super) const ONLY_ON: [(&str, HerdrKind); 8] = [
    // keep-sorted start
    ("find", HerdrKind::Herdr1),
    ("focus_pane_1", HerdrKind::Herdr2),
    ("focus_pane_2", HerdrKind::Herdr2),
    ("focus_pane_3", HerdrKind::Herdr2),
    ("focus_pane_4", HerdrKind::Herdr2),
    ("new_workspace", HerdrKind::Herdr1),
    ("resize_mode", HerdrKind::Herdr2),
    ("toggle_split_direction", HerdrKind::Herdr2),
    // keep-sorted end
];

/// Where the two Herdrs differ: what an act or a claim names that its practice
/// host does not have. The act would fail on the iPad, and the claim never see it.
fn strangers(gesture: &Gesture) -> Vec<String> {
    let mut found = Vec::new();
    let mut hosts: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut shown = None;
    let first = gesture.prepare.iter().map(|act| (act, true));
    let cued = gesture.cues.iter().map(|cue| (&cue.act, false));
    for (act, first) in first.chain(cued) {
        match act {
            Act::Open { host, .. } | Act::Arrange { host, .. } => {
                if let Act::Open { .. } = act {
                    shown = acts::kind(host).ok();
                }
                hosts.insert(host, practice::tests::panes(act));
            }
            Act::Run { command, .. } => {
                let only = ONLY_ON.iter().find(|(name, _)| name == command);
                if let (Some((_, kind)), Some(shown)) = (only, shown)
                    && *kind != shown
                {
                    found.push(format!("{command} is none of {shown:?}"));
                }
            }
            Act::Shell { host, pane, .. } | Act::Print { host, pane, .. } => {
                found.extend(missing(&hosts, host, pane.as_deref().filter(|_| first)));
            }
            Act::FocusPane { host, pane } | Act::Agent { host, pane, .. } => {
                // The hand may have opened it before a cue.
                found.extend(missing(&hosts, host, first.then_some(pane.as_str())));
            }
            _ => {}
        }
    }
    found.extend(undone(gesture));
    let opened: Vec<&str> = hosts.keys().copied().collect();
    for claim in &gesture.claims {
        for check in claim.only_if.iter().chain(&claim.checks) {
            strange_parts(&serde_json::json!(check), &opened, &mut found);
        }
    }
    found
}

/// What is arranged on a host before its `open`, which begins it anew.
fn undone(gesture: &Gesture) -> Vec<String> {
    let all: Vec<serde_json::Value> = (gesture.prepare.iter())
        .map(|act| serde_json::json!(act))
        .collect();
    let opens = |act: &serde_json::Value, host: &str| act["do"] == "open" && act["host"] == host;
    let lost = all.iter().enumerate().filter_map(|(at, act)| {
        let (name, host) = (act["do"].as_str()?, act["host"].as_str()?);
        let before = all[..at].iter().any(|one| opens(one, host));
        let after = all[at + 1..].iter().any(|one| opens(one, host));
        let lost = name != "open" && after || name == "arrange" && !before;
        lost.then(|| format!("{name} on {host} comes before its open"))
    });
    lost.collect()
}

/// Why `pane` is none of `host`, if it is none.
fn missing(hosts: &BTreeMap<&str, Vec<String>>, host: &str, pane: Option<&str>) -> Option<String> {
    let (pane, panes) = (pane?, hosts.get(host)?);
    let there = panes.iter().any(|one| one == pane);
    (!there).then(|| format!("{host} has no pane {pane}"))
}

fn strange_parts(value: &serde_json::Value, opened: &[&str], found: &mut Vec<String>) {
    use serde_json::Value;
    match value {
        Value::Object(parts) => {
            let named = |name: &str| parts.get(name).and_then(Value::as_str);
            let at = named("at").and_then(|at| at.split('/').next());
            // Without a name it may be any host of the gesture.
            let host = named("host").or(at);
            let asked = host.map_or_else(|| opened.to_vec(), |host| vec![host]);
            let known: Vec<_> = (asked.iter())
                .filter_map(|host| practice::tests::vocabulary(host))
                .collect();
            let no = |has: &dyn Fn(&practice::tests::Vocabulary) -> bool| {
                !known.is_empty() && !known.iter().any(|all| has(all))
            };
            let hosts = asked.join(" or ");
            if let Some(host) = host.filter(|_| !known.is_empty())
                && !opened.contains(&host)
            {
                found.push(format!("no act opens {host}"));
            }
            if named("is") == Some("request") {
                let method = named("method").unwrap_or_default();
                if no(&|all| all.requests.contains(&method)) {
                    found.push(format!("{hosts} records no request {method}"));
                }
                let args = parts.get("args").and_then(Value::as_object);
                for name in args.into_iter().flat_map(|args| args.keys()) {
                    if no(&|all| all.arguments.contains(&name.as_str())) {
                        found.push(format!("{hosts} records no argument {name}"));
                    }
                }
            }
            if named("is") == Some("host") {
                let did = named("did").unwrap_or_default();
                let (first, rest) = did.split_once(' ').unwrap_or((did, ""));
                let does = |all: &practice::tests::Vocabulary| match first {
                    "answered" | "refused" => all.requests.contains(&rest),
                    _ => all.does.contains(&first),
                };
                if no(&does) {
                    found.push(format!("{hosts} never does {did}"));
                }
            }
            let bytes = parts.get("bytes").is_some_and(|bytes| !bytes.is_null());
            if bytes && no(&|all| all.bytes) {
                found.push(format!("{hosts} gets no bytes"));
            }
            parts
                .values()
                .for_each(|part| strange_parts(part, opened, found));
        }
        Value::Array(parts) => parts
            .iter()
            .for_each(|part| strange_parts(part, opened, found)),
        _ => {}
    }
}

/// Whether `act` has a host print `text` and say where it lies.
fn prints(act: &Act, text: &str) -> bool {
    match act {
        Act::Print { text: printed, .. } => printed == text,
        Act::Shell { line, .. } => {
            let name = line.strip_prefix("block ");
            name.and_then(practice::block).as_deref() == Some(text)
        }
        _ => false,
    }
}

#[test]
fn the_shipped_catalog_names_only_what_the_app_can_do() {
    let program = Program::shipped().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(mistakes(&program.everything), Vec::<String>::new());
}

/// A cycle does its acts like cues, and sets options and key reports by itself.
#[test]
fn what_a_cycle_does_is_looked_at_too() {
    let text = r#"{"id": "m", "stages": [{"id": "s", "title": "s", "setup": []}], "gestures": [
     {"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5,
      "prepare": [{"do": "open", "host": "h1"}],
      "cycle": {"host": "h2", "vary": [{"option": "option_key", "values": ["native", "Alt"]},
            {"option": "key_reports", "values": [false, true]}],
        "before": [{"acts": [{"do": "run", "command": "no_such"}]}],
        "keys": [{"press": "up", "gives": [{"input": "<up>"}]}]},
      "claims": [{"items": ["m/1"], "say": "x", "source": "hand", "checks": [{"check": "key_cycle"}]}]}]}"#;
    let catalog = Catalog::parse(text).unwrap_or_else(|error| panic!("{error}"));
    let found = mistakes(&catalog);
    for why in [
        "option_key cannot be",
        "no command no_such",
        "no act opens h2",
    ] {
        assert!(
            found.iter().any(|one| one.contains(why)),
            "{why}: {found:?}"
        );
    }
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn every_kind_of_mistake_is_found() {
    let text = r#"{"id": "m", "stages": [{"id": "s", "title": "s", "setup": []}], "gestures": [
     {"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5,
      "prepare": [{"do": "open", "host": "h3"}, {"do": "set", "option": "option_key", "value": "Alt"},
                  {"do": "auto", "name": "log_lacks:connecting"}, {"do": "auto", "name": "log"},
                  {"do": "auto", "name": "option:no_such=1"}],
      "cues": [{"when": {"is": "relaunched"}, "act": {"do": "auto", "name": "log_has:startup"}},
               {"when": {"is": "relaunched"}, "act": {"do": "auto", "name": "log_has:no_code"}}],
      "claims": [{"items": ["m/1"], "say": "x", "source": "auto",
                  "checks": [{"check": "auto", "name": "log"}, {"check": "auto", "name": "fonts"}]}]}]}"#;
    let catalog = Catalog::parse(text).unwrap_or_else(|error| panic!("{error}"));
    let found = mistakes(&catalog);
    let says = [
        "no practice host h3",
        "option_key cannot be",
        "log_lacks:connecting runs before",
        "no option no_such",
        "no code no_code",
        "nothing runs the check fonts",
    ];
    assert_eq!(found.len(), says.len(), "{found:?}");
    for (line, says) in found.iter().zip(says) {
        assert!(line.contains(says), "{line}");
    }
}

/// Each act that no host or app can do is named here, and refused when it is
/// asked for (`acts_tests`).
#[test]
fn an_act_nobody_can_do_is_named() {
    for (act, says) in acts::tests::REFUSED {
        let opened = r#"{"do": "open", "host": "h1"}, {"do": "open", "host": "h2"}"#;
        let found = with_acts(&format!("{opened}, {act}"));
        assert_eq!(found.len(), 1, "{act}: {found:?}");
        assert!(found[0].contains(says), "{act}: {found:?}");
    }
    assert_eq!(
        with_acts(r#"{"do": "copy_image", "width": 6, "height": 4}, {"do": "open", "host": "h2"}"#),
        Vec::<String>::new()
    );
}

/// The two Herdrs have different names for what they get, and each has commands
/// and receipts of its own.
#[test]
fn what_only_the_other_herdr_has_is_named() {
    let of = |acts: &str, what: &str| {
        let text = format!(
            r#"{{"id": "m", "stages": [{{"id": "s", "title": "s", "setup": []}}], "gestures": [
             {{"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5,
              "prepare": [{acts}],
              "claims": [{{"items": ["m/1"], "say": "x", "source": "auto",
                  "checks": [{{"check": "seen", "what": {what}, "times": {{"at_least": 1}}}}]}}]}}]}}"#
        );
        let catalog = Catalog::parse(&text).unwrap_or_else(|error| panic!("{error}"));
        mistakes(&catalog)
    };
    let open = |host: &str| format!(r#"{{"do": "open", "host": "{host}"}}"#);
    let (h1, h2, any) = (open("h1"), open("h2"), r#"{"is": "any_input"}"#);
    for (acts, what, says) in [
        (
            &h1,
            r#"{"is": "request", "method": "terminal.run"}"#,
            "no request terminal.run",
        ),
        (
            &h2,
            r#"{"is": "request", "method": "pane.split"}"#,
            "no request pane.split",
        ),
        (
            &h1,
            r#"{"is": "request", "method": "pane.split", "args": {"history": 5}}"#,
            "no argument history",
        ),
        (
            &h2,
            r#"{"is": "request", "method": "attach", "host": "h1"}"#,
            "no act opens h1",
        ),
        (
            &h2,
            r#"{"is": "host", "did": "sent snapshot"}"#,
            "never does sent snapshot",
        ),
        (
            &h2,
            r#"{"is": "host", "did": "answered pane.split"}"#,
            "never does answered pane.split",
        ),
        (
            &h2,
            r#"{"is": "host", "did": "notified finished"}"#,
            "never does notified finished",
        ),
        (&h1, r#"{"is": "received", "bytes": "0d"}"#, "gets no bytes"),
    ] {
        let found = of(acts, what);
        assert_eq!(found.len(), 1, "{what}: {found:?}");
        assert!(found[0].contains(says), "{what}: {found:?}");
    }
    for (acts, says) in [
        (
            format!(r#"{h1}, {{"do": "run", "command": "focus_pane_2"}}"#),
            "focus_pane_2 is none of",
        ),
        (
            format!(r#"{h2}, {{"do": "run", "command": "find"}}"#),
            "find is none of",
        ),
        (
            format!(r#"{h1}, {{"do": "print", "host": "h1", "text": "x", "pane": "p3"}}"#),
            "h1 has no pane p3",
        ),
        (
            format!(r#"{{"do": "delay", "host": "h1", "ms": 5}}, {h1}"#),
            "delay on h1 comes before its open",
        ),
        (
            format!(r#"{h1}, {{"do": "arrange", "host": "h1b"}}"#),
            "arrange on h1b comes before its open",
        ),
        (
            format!(r#"{h2}, {{"do": "agent", "host": "h2", "pane": "p3", "state": "idle"}}"#),
            "h2 has no pane p3",
        ),
    ] {
        let found = of(&acts, any);
        assert_eq!(found.len(), 1, "{acts}: {found:?}");
        assert!(found[0].contains(says), "{acts}: {found:?}");
    }
    let arranged = r#"{"do": "arrange", "host": "h2", "panes": 3}"#;
    let agent = r#"{"do": "agent", "host": "h2", "pane": "p3", "state": "idle"}"#;
    let split = r#"{"is": "request", "method": "terminal.run", "host": "h2"}"#;
    let none = of(&format!("{h1}, {h2}, {arranged}, {agent}"), split);
    assert_eq!(none, Vec::<String>::new());
}

/// A drag over a text that no host printed would be open for good.
#[test]
fn a_text_to_be_selected_has_to_be_printed() {
    let of = |act: &str, block: &str| {
        let text = serde_json::json!({"id": "m",
            "stages": [{"id": "s", "title": "s", "setup": []}],
            "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5,
                "prepare": [serde_json::from_str::<serde_json::Value>(act).ok()],
                "claims": [{"items": ["m/1"], "say": "x", "source": "auto",
                    "checks": [{"check": "selects", "pointer": "finger", "block": block}]}]}]});
        let catalog = Catalog::parse(&text.to_string()).unwrap_or_else(|error| panic!("{error}"));
        let found = mistakes(&catalog).into_iter();
        found.filter(|line| line.contains("no host prints")).count()
    };
    let path = practice::block("path").unwrap_or_default();
    let named = r#"{"do": "shell", "host": "h1", "line": "block path"}"#;
    assert_eq!((of(named, &path), of(named, "another")), (0, 1));
    let own = r#"{"do": "print", "host": "h2", "text": "my own words"}"#;
    assert_eq!((of(own, "my own words"), of(own, &path)), (0, 1));
}

#[test]
fn a_claim_about_what_nobody_records_yet_is_named() {
    let of = |check: serde_json::Value| {
        let claim = serde_json::json!({"items": ["m/1"], "say": "x", "source": "hand",
            "checks": [check]});
        let claim: Claim = serde_json::from_value(claim).unwrap_or_else(|error| panic!("{error}"));
        unrecorded(&claim)
    };
    let given = serde_json::json!({"is": "rotated"});
    for (check, says) in [
        (
            serde_json::json!({"check": "never", "given": given,
                "what": {"is": "drawn", "part": "clause"}}),
            "part, asked for",
        ),
        (
            serde_json::json!({"check": "placed", "given": given, "part": "sidebar",
                "clear_of": "window_controls"}),
            "clear_of, asked for",
        ),
        (
            serde_json::json!({"check": "changed", "fact": {"drawn": "clause"}, "across": given}),
            "drawn, asked for",
        ),
        (
            serde_json::json!({"check": "never", "given": given,
                "what": {"is": "touched", "pointer": "pencil"}}),
            "pointer, asked for",
        ),
        (
            serde_json::json!({"check": "never", "given": given,
                "what": {"is": "picture", "by": "app"}}),
            "by, asked for",
        ),
        (
            serde_json::json!({"check": "never", "given": given,
                "what": {"is": "opened", "to": "browser", "accepted": false}}),
            "accepted, asked for",
        ),
        (
            serde_json::json!({"check": "never", "given": given,
                "what": {"is": "screen", "key": "form.host.reason", "value": "x"}}),
            "form.host.reason, asked for",
        ),
        (
            serde_json::json!({"check": "kept", "fact": {"screen": "search.selected"},
                "across": given}),
            "search.selected, asked for",
        ),
    ] {
        assert_eq!(of(check), [format!("nobody records {says} yet")]);
    }
    // These need nothing of it.
    for check in [
        serde_json::json!({"check": "never", "given": given,
            "what": {"is": "marked", "retired": true}}),
        serde_json::json!({"check": "never", "given": given,
            "what": {"is": "touched", "on": "edit_bar", "pointer": "finger"}}),
        serde_json::json!({"check": "never", "given": given,
            "what": {"is": "opened", "to": "notification", "accepted": false}}),
        serde_json::json!({"check": "kept", "fact": {"screen": "layout.panes"}, "across": given}),
        serde_json::json!({"check": "kept", "fact": {"screen": "form.host.query"}, "across": given}),
        serde_json::json!({"check": "kept", "fact": "frame", "across": given}),
        serde_json::json!({"check": "receives", "stream": "x", "at": "h1/p1"}),
        serde_json::json!({"check": "receives", "stream": "x", "at": "h1/p1", "over": "new"}),
        serde_json::json!({"check": "is", "fact": {"host_size": "h1"}, "same_as": "size", "given": given}),
        serde_json::json!({"check": "seen", "given": given, "times": {"exactly": 1},
            "what": {"is": "request", "method": "pane.split", "args": {"direction": "right"}}}),
        serde_json::json!({"check": "seen", "given": given, "times": {"exactly": 1},
            "what": {"is": "received", "bytes": "1b5b31333b3575"}}),
        serde_json::json!({"check": "kept", "fact": {"screen": "selecting"}, "across": given}),
        serde_json::json!({"check": "candidate_on_clause", "after": given}),
        serde_json::json!({"check": "candidate_on_clause", "range": "empty"}),
        serde_json::json!({"check": "kept", "fact": {"host_size": "h1"}, "across": given}),
        serde_json::json!({"check": "during", "from": given, "checks": [
            {"check": "selects", "pointer": "finger", "block": "x"}]}),
    ] {
        assert_eq!(of(check), Vec::<String>::new());
    }
    // The app's own check of that name reads the file itself.
    let own = serde_json::json!({"check": "auto", "name": "log"});
    assert_eq!(of(own), Vec::<String>::new());
}
