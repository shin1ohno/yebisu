//! The shipped catalog against what the app can do: a name nobody knows would
//! only show on the iPad, as a gesture that could not be arranged.
use super::{acts, auto};
use crate::settings::Values;
use yebisu_check::{
    catalog::{Act, Catalog, Claim, Gesture},
    checks::Check,
};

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
