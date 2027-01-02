//! The `agents` line: read beside the spaces, and never taken for one.
use super::*;

const LINE: &[u8] = br#"["default",["c0ffee",[]]]
{"agents":{"helper":true,"watch":false,"codex":true,"waiting":[{"id":"s1","name":"n","cwd":"/w","attach":"","session":"default","terminal":"t3","since":7}],"silent":[["default","t4","codex"]],"more":2}}
"#;

#[test]
fn the_line_is_read_beside_the_spaces() {
    let agents = parse(LINE).unwrap_or_else(|| panic!("no agents"));
    assert!(agents.helper && !agents.watch && agents.codex);
    assert_eq!(
        (agents.waiting[0].terminal.as_str(), agents.more),
        ("t3", 2)
    );
    assert_eq!(agents.silent[0].2, "codex");
    assert_eq!(
        super::super::running_spaces(LINE)
            .into_iter()
            .collect::<Vec<_>>(),
        ["default"]
    );
}

#[test]
fn a_host_that_says_nothing_or_nonsense_has_none() {
    for output in [
        &b""[..],
        b"\0default\0",
        b"[\"default\",null]\n",
        b"{\"agents\":7}\n",
        b"{}",
    ] {
        assert_eq!(parse(output), None, "{output:?}");
    }
    let odd = parse(b"{\"agents\":{\"waiting\":\"x\",\"silent\":[7],\"more\":-1}}");
    let odd = odd.unwrap_or_else(|| panic!("an object"));
    assert!(odd.waiting.is_empty() && !odd.helper && odd.more == 0);
}
