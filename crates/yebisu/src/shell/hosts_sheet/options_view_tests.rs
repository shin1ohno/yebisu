//! U1 (plan 3.9, C1.8): the routed fingerprint card's texts and the
//! `qa.state` fields of the Add host and Edit host sheets.
use super::*;
use crate::{
    hosts::{SavedHosts, ssh_options::SshOptions},
    shell::add_host::{AddHostSession, ScanOutcome, TypedOptions},
};

const J: &str = "sh1@pro-dev.home.local";
const T: &str = "alex@box.home.local";

fn saved() -> SavedHosts {
    SavedHosts {
        targets: vec![J.into()],
        ..SavedHosts::default()
    }
}

/// `T` typed with `text`, scanned, a new key on screen.
fn scanned(text: &str) -> (AddHostSession, Summary) {
    let summary = options_summary::summarize(&saved(), T, text);
    let mut session = AddHostSession::new(SheetMode::Add, T);
    // An empty text is what a new sheet holds already.
    session.flow.sync_options(text, summary.options.clone());
    assert!(session.begin_scan().is_some());
    let options = session.flow.options.valid().cloned().unwrap_or_default();
    session.finish_bound_scan(
        T,
        &options,
        ScanOutcome::New {
            fingerprint: "ED25519 SHA256:x".into(),
        },
    );
    (session, summary)
}

#[test]
fn a_routed_key_is_compared_on_the_host_itself() {
    let (session, _) = scanned("-J sh1@pro-dev.home.local");
    assert_eq!(
        fingerprint_intro(&session.flow),
        "Seen through sh1@pro-dev.home.local. Compare it on alex@box.home.local itself (`ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`)"
    );
    assert_eq!(
        compared_label(&session.flow),
        "I compared this fingerprint on alex@box.home.local itself"
    );
    let (direct, _) = scanned("");
    assert_eq!(
        fingerprint_intro(&direct.flow),
        "Compare this with the host before you trust it:"
    );
}

#[test]
fn the_qa_fields_follow_the_open_sheet() {
    for (key, value) in qa_fields(None) {
        assert_eq!(value, Value::Null, "{key} with no sheet open");
    }
    let (mut session, summary) = scanned("-J sh1@pro-dev.home.local");
    let fields = |session: &AddHostSession, summary: &Summary| {
        qa_fields(Some((&session.flow, summary)))
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        fields(&session, &summary),
        vec![
            ("options".to_owned(), json!("ok")),
            ("jumps".to_owned(), json!(1)),
            ("alias".to_owned(), json!("none")),
            ("step".to_owned(), json!("trust")),
            ("compared".to_owned(), json!(false)),
        ]
    );
    assert!(session.flow.set_compared(true));
    assert_eq!(fields(&session, &summary)[4].1, json!(true));
    let aliased = options_summary::summarize(&saved(), T, "-o HostKeyAlias=work-pro.home.local");
    assert_eq!(fields(&session, &aliased)[2].1, json!("set"));
    let refused = options_summary::summarize(&saved(), T, "-i x");
    assert!(session.flow.sync_options("-i x", refused.options.clone()));
    let refused_fields = fields(&session, &refused);
    assert_eq!(refused_fields[0].1, json!("error:identity-file"));
    assert_eq!(refused_fields[1].1, json!(0));
    assert_eq!(
        refused_fields[3].1,
        json!("address"),
        "the edit cleared the scan"
    );
    assert_eq!(
        refused.options,
        TypedOptions::Refused {
            code: "identity-file",
            text: "This iPad signs with its own device key; key files are not used.".into(),
        }
    );
    assert_eq!(
        session.flow.options.valid(),
        None::<&SshOptions>,
        "nothing valid is held"
    );
}
