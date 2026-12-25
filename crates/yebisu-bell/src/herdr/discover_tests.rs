#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Place, Places, Speaks, session_of, shown_place, valid_session};
use crate::herdr::core::endpoint;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

fn environment(set: &'static [(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    move |name| {
        let found = set.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| value.into())
    }
}

#[test]
fn places_follow_the_environment() {
    let places = Places::from_env(environment(&[
        ("HOME", "/h"),
        ("XDG_RUNTIME_DIR", "/run/user/7"),
    ]));
    assert_eq!(places.herdr, [Path::new("/h/.config/herdr")]);
    assert_eq!(places.core[0], Path::new("/run/user/7/herdr-core"));
    assert_eq!(places.core_state, [Path::new("/h/.local/state/herdr-core")]);
    assert_eq!(places.sockets, []);

    let places = Places::from_env(environment(&[
        ("HOME", "/h"),
        ("XDG_CONFIG_HOME", "/c"),
        ("XDG_STATE_HOME", "/s"),
        ("HERDR_SOCKET_PATH", "/x/sessions/side/herdr.sock"),
        ("HC_SOCKET", "/y/blue.sock"),
    ]));
    assert_eq!(places.herdr, [Path::new("/c/herdr")]);
    assert_eq!(places.core_state, [Path::new("/s/herdr-core")]);
    let place = |speaks, session: &str, socket: &str| Place {
        speaks,
        session: session.to_owned(),
        socket: PathBuf::from(socket),
    };
    assert_eq!(
        places.sockets,
        [
            place(Speaks::Herdr, "side", "/x/sessions/side/herdr.sock"),
            place(Speaks::Core, "blue", "/y/blue.sock"),
        ]
    );
}

#[test]
fn a_session_is_named_as_its_server_names_it() {
    for (socket, session) in [
        ("/c/herdr/herdr.sock", "default"),
        ("/c/herdr/sessions/a.b-1/herdr.sock", "a.b-1"),
        ("/c/herdr/sessions/a b/herdr.sock", "default"),
        ("herdr.sock", "default"),
    ] {
        assert_eq!(session_of(Path::new(socket)), session, "{socket}");
    }
    assert!(!valid_session("../x") && !valid_session("") && !valid_session("default"));
    for (file, session) in [
        ("default.sock", Some("default")),
        ("a b.sock", Some("a b")),
        ("default.holder.sock", None),
        ("default.holder.01ab23cd.sock", None),
        (".sock", None),
        ("default", None),
    ] {
        assert_eq!(endpoint::session(file), session, "{file}");
    }
}

#[test]
fn a_place_is_the_workspace_or_the_folder() {
    let folder = Some(Path::new("/home/me/project"));
    assert_eq!(shown_place("default", "作業", folder), "作業");
    assert_eq!(shown_place("default", " ", folder), "project");
    assert_eq!(shown_place("side", "", folder), "side: project");
    assert_eq!(shown_place("default", "", None), "");
}
