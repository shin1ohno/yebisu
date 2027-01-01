//! The shipped catalog against what the app can do: a name nobody knows would
//! only show on the iPad, as a gesture that could not be arranged.
use super::{acts, auto};
use crate::settings::Values;
use yebisu_check::{
    catalog::{Act, Catalog, Claim, Gesture},
    checks::Check,
};

/// What nobody writes yet, by the names of facts and checks: "it never
/// happened" would be true of each. These wait for the practice hosts: a count
/// of their connections, the size they were told, and where they printed a text
/// to be selected.
const NOT_RECORDED: &[&str] = &[
    // keep-sorted start
    "connection",
    "host_size",
    "selects",
    // keep-sorted end
];

/// Arguments about fields that stay empty: an event without them fits none, and
/// "never by an old client" would be true of every app. Of the recorder's why,
/// and what would give it, is in docs/device-session.md ("Reads that are
/// missing"); `args`, `bytes`, `link` and `over` are the practice hosts'.
const EMPTY_FIELDS: &[&str] = &[
    // keep-sorted start
    "args",
    "bytes",
    "characters",
    "link",
    "over",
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
            "above" | "clear_of" | "drawn" | "ended_on" | "inside" | "on" | "part" => {
                part.as_str().is_some_and(|part| NOT_DRAWN.contains(&part))
            }
            // iPadOS says so about a notification only.
            "accepted" => named("to") != "notification",
            "pointer" => part == "pencil",
            // The session saves no picture of its own, and the practice hosts do
            // not say yet by how much they were told to scroll.
            "by" => {
                (named("is") == "picture" && part == "app")
                    || (named("is") == "scrolled" && part == "host")
            }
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
    found.retain(|name| name.ends_with(", asked for") || NOT_RECORDED.contains(&name.as_str()));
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
         {{"id": "g", "stage": "s", "title": "g", "steps": ["x"], "seconds": 5, "prepare": [{acts}],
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
    let mut found: Vec<String> = Vec::new();
    let mut run: Vec<&str> = Vec::new();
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
    for check in gesture.claims.iter().flat_map(Claim::every_check) {
        if let Check::Auto { name } = check
            && !run.contains(&name.as_str())
        {
            found.push(format!("nothing runs the check {name}"));
        }
    }
    found
}

#[test]
fn the_shipped_catalog_names_only_what_the_app_can_do() {
    let catalog = Catalog::shipped().unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(mistakes(&catalog), Vec::<String>::new());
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

/// The vocabulary is ahead of the app: each act it has no hands for yet is
/// named here, and refused when it is asked for (`acts_tests`).
#[test]
fn an_act_the_app_cannot_do_yet_is_named() {
    for (act, says) in acts::tests::NOT_YET {
        let found = with_acts(act);
        assert_eq!(found.len(), 1, "{act}: {found:?}");
        assert!(found[0].contains(says), "{act}: {found:?}");
    }
    assert_eq!(
        with_acts(r#"{"do": "copy_image", "width": 6, "height": 4}, {"do": "open", "host": "h2"}"#),
        Vec::<String>::new()
    );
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
            serde_json::json!({"check": "kept", "fact": {"host_size": "h1"}, "across": given}),
            "host_size",
        ),
        (
            serde_json::json!({"check": "during", "from": given, "checks": [
                {"check": "selects", "pointer": "finger", "block": "x"}]}),
            "selects",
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
        (
            serde_json::json!({"check": "receives", "stream": "x", "at": "h1/p1", "over": "new"}),
            "over, asked for",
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
        serde_json::json!({"check": "candidate_on_clause", "range": "empty"}),
    ] {
        assert_eq!(of(check), Vec::<String>::new());
    }
    // The app's own check of that name reads the file itself.
    let own = serde_json::json!({"check": "auto", "name": "log"});
    assert_eq!(of(own), Vec::<String>::new());
}
