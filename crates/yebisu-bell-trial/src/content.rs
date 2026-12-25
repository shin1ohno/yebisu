//! What a person has to be able to read about a call before allowing it.

use std::path::Path;

use serde_json::Value;

use crate::text::clean;

/// Every line that the complete text of this call must contain, cleaned. How a
/// program arranges them, for instance as a difference with signs in front, is
/// its own business.
pub fn lines(tool: &str, input: &Value) -> Vec<String> {
    let text = |name: &str| input[name].as_str().unwrap_or_default().to_owned();
    let mut texts = Vec::new();
    match tool {
        "Bash" => texts.push(text("command")),
        "ExitPlanMode" => texts.push(text("plan")),
        "Edit" => texts.extend([file(input), text("old_string"), text("new_string")]),
        "Write" => texts.extend([file(input), text("content")]),
        _ => leaves(input, &mut texts),
    }
    texts
        .iter()
        .flat_map(|text| clean(text).lines().map(str::to_owned).collect::<Vec<_>>())
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

/// The path may be shortened to the agent's folder, the name may not.
fn file(input: &Value) -> String {
    let path = Path::new(input["file_path"].as_str().unwrap_or_default());
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn leaves(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::String(text) => found.push(text.clone()),
        Value::Number(number) => found.push(number.to_string()),
        Value::Array(items) => items.iter().for_each(|item| leaves(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| leaves(item, found)),
        Value::Null | Value::Bool(_) => {}
    }
}

/// The lines that `text` lacks.
pub fn missing<'a>(lines: &'a [String], text: &str) -> Vec<&'a str> {
    lines
        .iter()
        .map(String::as_str)
        .filter(|line| !text.contains(line))
        .collect()
}
