use super::*;

#[test]
fn review_8293375600_only_an_address_and_a_port_make_a_telnet_tab() {
    let argv = |text: &str| Telnet::parse(text).map(|telnet| telnet.program().argv);
    let words = |words: &[&str]| Some(words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>());
    assert_eq!(
        argv(" Telnet 10.0.0.5  2323 "),
        words(&["telnet", "10.0.0.5", "2323"])
    );
    assert_eq!(
        argv("telnet switch-1.lan"),
        words(&["telnet", "switch-1.lan", "23"])
    );
    assert_eq!(
        argv("telnet fd00::5 23"),
        words(&["telnet", "fd00::5", "23"])
    );
    for refused in [
        "",
        "telnet",
        "telnet -l",
        "telnet -lroot 23",
        "telnet --help",
        "telnet -l root",
        "telnet -n/tmp/trace 23",
        "telnet 10.0.0.5 0",
        "telnet 10.0.0.5 65536",
        "telnet 10.0.0.5 +23",
        "telnet 10.0.0.5 -l",
        "telnet 10.0.0.5 23 more",
        "telnet a;b",
        "telnet $(id)",
        "telnet h\u{f6}st",
        "ssh 10.0.0.5",
    ] {
        assert_eq!(argv(refused), None, "{refused:?}");
    }
}
