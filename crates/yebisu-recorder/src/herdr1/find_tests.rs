use super::*;
use std::os::unix::net::UnixListener;

#[test]
fn the_default_server_and_the_named_ones_are_found() {
    let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(servers(dir.path()), []);
    let herdr = dir.path().join("herdr");
    for at in ["", "sessions/work", "sessions/no-server", "sessions/file"] {
        fs::create_dir_all(herdr.join(at)).unwrap_or_else(|e| panic!("{e}"));
    }
    let listen = |at: &str| UnixListener::bind(herdr.join(at)).unwrap_or_else(|e| panic!("{e}"));
    let _sockets = [listen("herdr.sock"), listen("sessions/work/herdr.sock")];
    // Neither a file nor the clients' own socket is a server to ask.
    fs::write(herdr.join("sessions/file/herdr.sock"), "").unwrap_or_else(|e| panic!("{e}"));
    let _client = listen("herdr-client.sock");
    let found = servers(dir.path());
    let names: Vec<String> = found.iter().map(Found::name).collect();
    assert_eq!(names, ["herdr1:default", "herdr1:work"]);
    assert_eq!(found[1].socket, herdr.join("sessions/work/herdr.sock"));
}
