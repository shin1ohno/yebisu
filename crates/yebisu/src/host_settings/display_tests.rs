use super::*;
use crate::host_settings::{ConfigPath, HostId, Identity, KnownSettings, Snapshot};

const PATH: &str = "/home/t/.config/herdr/config.toml";

fn identity(host: &str, generation: u64) -> Identity {
    Identity {
        host: HostId::new(host).unwrap_or_else(|e| panic!("{e:?}")),
        connection_generation: generation,
        request_id: 1,
        path: ConfigPath::new(PATH).unwrap_or_else(|e| panic!("{e:?}")),
    }
}

fn finished(host: &str, generation: u64, file: FileState) -> Status {
    Status {
        unavailable: None,
        state: State::Finished(Snapshot {
            identity: identity(host, generation),
            file,
        }),
    }
}

fn idle() -> Status {
    Status {
        unavailable: None,
        state: State::Disconnected,
    }
}

fn known(pane_history: Option<bool>) -> FileState {
    FileState::Parsed(KnownSettings { pane_history })
}

#[test]
fn a_disconnected_host_shows_only_the_disconnect() {
    let shown = display(
        false,
        "a@h",
        3,
        &finished("a@h", 3, FileState::Missing),
        None,
    );
    assert_eq!(shown.status, Availability::Disconnected.message());
    assert_eq!(shown.detail, None);
    assert_eq!(shown.path, "File path unavailable");
}

#[test]
fn a_reply_for_another_host_or_generation_is_not_shown() {
    for (host, generation) in [("b@h", 3), ("a@h", 4)] {
        let status = finished(host, generation, known(Some(true)));
        let shown = display(true, "a@h", 3, &status, None);
        assert_eq!(shown.status, READING);
        assert_eq!(shown.detail, None);
    }
}

#[test]
fn each_file_state_has_its_own_fixed_text() {
    let path = Some(PATH);
    let missing = display(
        true,
        "a@h",
        3,
        &finished("a@h", 3, FileState::Missing),
        path,
    );
    assert_eq!(missing.status, "No settings file at this path");
    assert_eq!(missing.path, format!("File: {PATH}"));
    let on = display(true, "a@h", 3, &finished("a@h", 3, known(Some(true))), path);
    assert_eq!(
        on.detail.as_deref(),
        Some("experimental.pane_history = true")
    );
    let off = display(
        true,
        "a@h",
        3,
        &finished("a@h", 3, known(Some(false))),
        path,
    );
    assert_eq!(
        off.detail.as_deref(),
        Some("experimental.pane_history = false")
    );
    let unset = display(true, "a@h", 3, &finished("a@h", 3, known(None)), path);
    assert_eq!(
        unset.detail.as_deref(),
        Some("experimental.pane_history is not set in this file")
    );
    let failed = display(
        true,
        "a@h",
        3,
        &finished("a@h", 3, FileState::Failed(Error::TooLarge)),
        path,
    );
    assert_eq!(failed.status, "The file is larger than 64 KiB");
}

#[test]
fn a_refusal_to_start_shows_its_reason_and_no_read_shows_reading() {
    let refused = Status {
        unavailable: Some(Error::CredentialUnavailable),
        state: State::Disconnected,
    };
    assert_eq!(
        display(true, "a@h", 3, &refused, None).status,
        Availability::CredentialUnavailable.message()
    );
    assert_eq!(display(true, "a@h", 3, &idle(), None).status, READING);
}
