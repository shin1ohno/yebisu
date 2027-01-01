//! Words of facts are taken out and put back in the same places.

use super::*;
use yebisu_recall::model::{Record, Status};

#[test]
fn arguments_stay_on_one_line() {
    let mut event = Event::Record(Box::new(Record {
        session: "main".to_owned(),
        core: "id".to_owned(),
        argv: vec![
            "tool".to_owned(),
            "--password".to_owned(),
            "a\nb".to_owned(),
        ],
        cwd: "/srv/日本".to_owned(),
        labels: [("team".to_owned(), "blue".to_owned())].into(),
        ..Record::default()
    }));
    let before = event.clone();
    let words = take_out(&mut event);
    assert_eq!(
        words,
        "main\ntool --password \"a b\"\n/srv/日本\nteam=blue\n"
    );
    assert_eq!(event, before);
    put_back(&mut event, words.as_bytes());
    assert_eq!(event, before, "nothing was covered, nothing changes");
    put_back(
        &mut event,
        "main\ntool --password \"***\"\n/srv/日本\nt***=blue\n".as_bytes(),
    );
    let Event::Record(record) = event else {
        panic!("still a record")
    };
    assert_eq!(
        (record.argv[2].as_str(), record.core.as_str()),
        ("***", "id")
    );
    assert_eq!(
        record.labels.keys().map(String::as_str).collect::<Vec<_>>(),
        ["t***"]
    );
}

#[test]
fn a_status_keeps_its_parts() {
    let status = Status {
        app: "x".to_owned(),
        state: "blocked".to_owned(),
        kind: Some("auth".to_owned()),
        ..Status::default()
    };
    let mut event = Event::Status(Some(Box::new(status)));
    assert_eq!(take_out(&mut event), "x\nblocked\n\n\nauth\n");
    assert_eq!(take_out(&mut Event::Turn(4)), "");
}

#[test]
fn an_argument_ends_where_it_ends() {
    let mut event = Event::Foreground(Some(Box::new(Foreground {
        name: "sh".to_owned(),
        argv: vec![
            "sh".to_owned(),
            "-c".to_owned(),
            "x \"a b\"\r\ny".to_owned(),
        ],
        cwd: "/".to_owned(),
    })));
    let before = event.clone();
    let words = take_out(&mut event);
    assert_eq!(words, "sh\nsh -c \"x 'a b'  y\"\n/\n");
    put_back(&mut event, words.as_bytes());
    assert_eq!(event, before);
}
