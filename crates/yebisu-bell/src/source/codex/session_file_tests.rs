#![allow(clippy::unwrap_used)]

use super::*;
use serde_json::json;
use std::io::Write as _;

/// As Codex 0.180.0 writes it, shortened.
fn line(item: &str, output: &str) -> String {
    json!({
        "timestamp": "2026-12-25T08:54:50.686Z", "ordinal": 12, "type": "response_item",
        "payload": { "type": "function_call_output", "id": "fco_1", "call_id": item, "output": output },
    })
    .to_string()
}

const TAKEN: &str = r#"{"answers":{"db":{"answers":["A","user_note: 日本語\nx"]}}}"#;

#[test]
fn a_result_tells_whose_answer_it_was() {
    let ours: Value = serde_json::from_str(TAKEN).unwrap();
    let other = r#"{"answers":{"db":{"answers":["B"]}}}"#;
    let cases = [
        (line("call", TAKEN), Some(Some(true))),
        (line("call", other), Some(Some(false))),
        (
            line("call", "aborted by user after 1.2s"),
            Some(Some(false)),
        ),
        // Cut in the middle.
        (line("call", &TAKEN[..30]), Some(None)),
        (line("another call", TAKEN), None),
        ("{\"function_call_output\"".to_owned(), None),
        (
            json!({ "payload": { "type": "message" } }).to_string(),
            None,
        ),
    ];
    for (line, said) in cases {
        assert_eq!(result(&line, "call", &ours), said, "{line}");
    }
}

#[tokio::test]
async fn only_what_was_added_after_the_mark_counts() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("thread.jsonl");
    // The same call name with another answer, from before.
    std::fs::write(&path, line("call", r#"{"answers":{}}"#) + "\n").unwrap();
    let mark = Mark::of(path.clone(), folder.path().to_owned())
        .await
        .unwrap();
    let answers: Value = serde_json::from_str(TAKEN).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let waits = tokio::spawn(mark.clone().says("call".to_owned(), answers.clone(), until));
    sleep(Duration::from_millis(50)).await;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    writeln!(file, "{}", line("call", TAKEN)).unwrap();
    assert_eq!(waits.await.unwrap(), Some(true));

    let soon = Instant::now() + Duration::from_millis(30);
    assert_eq!(mark.says("never".to_owned(), answers, soon).await, None);
}

#[tokio::test]
async fn no_other_file_is_read_for_the_server() {
    let (home, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let outside = elsewhere.path().join("secret.jsonl");
    std::fs::write(&outside, "").unwrap();
    let link = home.path().join("link.jsonl");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    for path in [
        outside,
        link,
        home.path().to_owned(),
        home.path().join("none"),
    ] {
        assert!(Mark::of(path, home.path().to_owned()).await.is_none());
    }
}
