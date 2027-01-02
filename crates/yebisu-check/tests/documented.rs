//! The examples in docs/device-session.md are what a stage author copies, so each of
//! them has to be read by the catalog.
use serde::de::DeserializeOwned;
use serde_json::Value;
use yebisu_check::{
    catalog::{Act, cycle::Cycle},
    checks::{Check, Fact, Pattern},
};

const TEXT: &str = include_str!("../../../docs/device-session.md");

/// The pieces of JSON between backquotes, and those of a block.
fn examples() -> Vec<String> {
    let mut found = Vec::new();
    for (index, part) in TEXT.split("```").enumerate() {
        if index % 2 == 1 {
            found.extend(part.strip_prefix("json").map(str::to_owned));
        } else {
            let spans = part.split('`').skip(1).step_by(2);
            found.extend(spans.filter(|span| span.contains('{')).map(str::to_owned));
        }
    }
    // What is left out of an example.
    let given = r#":{"is":"start"}"#;
    found.iter().map(|text| text.replace(":…", given)).collect()
}

fn reads<T: DeserializeOwned>(value: &Value) -> Option<String> {
    let read = serde_json::from_value::<T>(value.clone());
    read.err().map(|error| format!("{value}: {error}"))
}

/// Everything in `value` that is a check, a pattern, an act or a cycle.
fn wrong(value: &Value, found: &mut Vec<String>, seen: &mut usize) {
    if let Value::Object(fields) = value {
        let problem = if fields.contains_key("check") {
            reads::<Check>(value)
        } else if fields.contains_key("is") {
            reads::<Pattern>(value)
        } else if fields.contains_key("do") {
            reads::<Act>(value)
        } else {
            None
        };
        *seen += 1;
        found.extend(problem);
        found.extend(fields.get("cycle").and_then(reads::<Cycle>));
        found.extend(fields.get("fact").and_then(reads::<Fact>));
    }
    let inner: Vec<&Value> = match value {
        Value::Object(fields) => fields.values().collect(),
        Value::Array(all) => all.iter().collect(),
        _ => Vec::new(),
    };
    for value in inner {
        wrong(value, found, seen);
    }
}

#[test]
fn every_example_is_one_the_catalog_reads() {
    let (mut problems, mut seen) = (Vec::new(), 0);
    for example in examples() {
        let text = example.trim();
        // A field on its own, such as `"keeps": [...]`.
        let whole = [text.to_owned(), format!("{{{text}}}"), format!("[{text}]")];
        let read = whole
            .iter()
            .find_map(|text| serde_json::from_str::<Value>(text).ok());
        match read {
            Some(value) => wrong(&value, &mut problems, &mut seen),
            None if text.contains(r#"{""#) => problems.push(format!("no JSON: {text}")),
            None => {}
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
    assert!(seen > 60, "only {seen} were found");
}
