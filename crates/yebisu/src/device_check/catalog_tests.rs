//! The shipped catalog against what the app can do: a name nobody knows would
//! only show on the iPad, as a gesture that could not be arranged.
use super::{acts, auto};
use crate::settings::Values;
use yebisu_check::{
    catalog::{Act, Catalog, Gesture},
    checks::Check,
};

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
        match act {
            Act::Set { option, value } => {
                let refused = acts::set(&mut Values::default(), option, value).err();
                found.extend(refused.map(|error| error.to_string()));
            }
            Act::Open { host } => found.extend(acts::kind(host).err().map(|e| e.to_string())),
            Act::Auto { name } => {
                run.push(name);
                found.extend(auto::misnamed(name, first));
            }
            _ => {}
        }
    }
    for check in gesture.claims.iter().flat_map(|claim| &claim.checks) {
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
