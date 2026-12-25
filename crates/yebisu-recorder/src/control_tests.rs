use super::*;
use yebisu_recall::model::TerminalUid;

fn there_and_back<T: Serialize + for<'de> Deserialize<'de>>(value: &T) -> T {
    let text = serde_json::to_string(value).unwrap_or_else(|e| panic!("{e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e} in {text}"))
}

#[test]
fn messages_survive_the_socket() {
    let status = Status {
        health: Health {
            recording: true,
            alive_at: Some(Moment(7)),
            terminals: 1,
            limit_bytes: 50_000_000_000,
            ..Health::default()
        },
        since: Moment(5),
        herdr1: [("herdr1:default".to_owned(), None)].into(),
        open: vec![TerminalStatus {
            uid: TerminalUid([9; 16]),
            session: "default".to_owned(),
            address: "t1".to_owned(),
            name: None,
            state: "paused".to_owned(),
            from: Moment(1),
            to: Moment(2),
        }],
        losses: [("link_lost".to_owned(), 3)].into(),
        ..Status::default()
    };
    let Reply::Status(back) = there_and_back(&Reply::Status(Box::new(status.clone()))) else {
        panic!("another message");
    };
    assert_eq!(back.health, status.health);
    assert_eq!(back.since, status.since);
    assert_eq!(back.open.len(), 1);
    assert_eq!(back.losses, status.losses);
    let act = Request::Act {
        action: Action::Forget,
        uid: TerminalUid([3; 16]),
    };
    assert_eq!(there_and_back(&act), act);
    assert_eq!(there_and_back(&Request::Status), Request::Status);
}
