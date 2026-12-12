//! YT-1, YT-2: the options grammar (C1.1), every refusal row with its code
//! and reason, the B2 rows (hops are saved targets, never display names) and
//! the `render` round trip.
use super::ssh_options::{OptionError, SshOptions, parse, render};
use herdr_ssh::PinName;

const HOST: &str = "sh1@100.126.36.47";
const PRO_DEV: &str = "sh1@pro-dev.home.local";
const BOX: &str = "alex@box.home.local";
const EVIL: &str = "evil@203.0.113.9";

fn saved() -> Vec<String> {
    [PRO_DEV, BOX, EVIL, "sh1@pro-dev2.home.local", "a@mac:2222"]
        .map(str::to_owned)
        .to_vec()
}

fn alias(name: &str) -> PinName {
    PinName::alias(name).unwrap_or_else(|e| panic!("{e}"))
}

fn refused(text: &str) -> OptionError {
    match parse(text, &saved(), HOST) {
        Ok(options) => panic!("{text:?} was accepted as {options:?}"),
        Err(error) => error,
    }
}

fn accepted(text: &str) -> SshOptions {
    parse(text, &saved(), HOST).unwrap_or_else(|e| panic!("{text:?}: {}", e.text()))
}

#[test]
fn every_refusal_row_gives_its_code_and_reason() {
    let rows: &[(&str, &str, &str)] = &[
        (
            "-i ~/.ssh/id",
            "identity-file",
            "This iPad signs with its own device key; key files are not used.",
        ),
        (
            "-o IdentityFile=x",
            "identity-file",
            "This iPad signs with its own device key; key files are not used.",
        ),
        (
            "-o ProxyCommand=nc",
            "command",
            "Running a command to connect is not supported; use -J with saved hosts.",
        ),
        ("-A", "agent", "This iPad has no agent to forward."),
        (
            "-o ForwardAgent=yes",
            "agent",
            "This iPad has no agent to forward.",
        ),
        (
            "-L 8080:localhost:80",
            "forwarding",
            "Use Forward port\u{2026} for a port; other forwarding is not supported.",
        ),
        (
            "-R 9",
            "forwarding",
            "Use Forward port\u{2026} for a port; other forwarding is not supported.",
        ),
        (
            "-D 1080",
            "forwarding",
            "Use Forward port\u{2026} for a port; other forwarding is not supported.",
        ),
        (
            "-W host:22",
            "forwarding",
            "Use Forward port\u{2026} for a port; other forwarding is not supported.",
        ),
        (
            "-l root",
            "user",
            "Write the user in the Host field: user@host.",
        ),
        (
            "-o User=root",
            "user",
            "Write the user in the Host field: user@host.",
        ),
        (
            "-p 2222",
            "port",
            "Write the port in the Host field: user@host:port.",
        ),
        (
            "-o Port=2222",
            "port",
            "Write the port in the Host field: user@host:port.",
        ),
        (
            "-o BatchMode=no",
            "fixed-policy",
            "This iPad never prompts and always waits 10 s.",
        ),
        (
            "-o ConnectTimeout=5",
            "fixed-policy",
            "This iPad never prompts and always waits 10 s.",
        ),
        (
            "-o HostKeyAlias work-pro.home.local",
            "option-form",
            "Write -o Keyword=value.",
        ),
        (
            "-o Compression=yes",
            "unknown-option",
            "Not supported here: -o Compression=yes.",
        ),
        (
            "-oCompression=yes",
            "unknown-option",
            "Not supported here: -oCompression=yes.",
        ),
        (
            "ssh://sh1@pro-dev.home.local",
            "unknown-option",
            "Not supported here: ssh://sh1@pro-dev.home.local.",
        ),
        ("-v", "unknown-option", "Not supported here: -v."),
        (
            "-J none",
            "none",
            "Leave SSH options empty for a direct connection.",
        ),
        (
            "-o ProxyJump=none",
            "none",
            "Leave SSH options empty for a direct connection.",
        ),
        (
            "-J pro-dev",
            "hop-not-target",
            "A jump is written as user@host[:port]: pro-dev.",
        ),
        (
            "-J nobody@nowhere.local",
            "unknown-hop",
            "nobody@nowhere.local is not a saved host. Add it in Hosts first.",
        ),
        (
            "-J sh1@pro-dev.home.local,alex@box.home.local,evil@203.0.113.9,a@mac:2222",
            "too-many-jumps",
            "Too many jumps (the limit is 3).",
        ),
        (
            "-J sh1@pro-dev.home.local,sh1@pro-dev.home.local",
            "repeat",
            "This route repeats sh1@pro-dev.home.local.",
        ),
        (
            "-o HostKeyAlias=a,b",
            "invalid-alias",
            "HostKeyAlias must be a host name such as work-pro.home.local.",
        ),
        (
            "-o HostKeyAlias=[box]:2222",
            "invalid-alias",
            "HostKeyAlias must be a host name such as work-pro.home.local.",
        ),
        (
            "-J alex@box.home.local -o ProxyJump=sh1@pro-dev.home.local",
            "twice",
            "-J is given twice.",
        ),
        (
            "-o HostKeyAlias=a.example -o hostkeyalias=b.example",
            "twice",
            "HostKeyAlias is given twice.",
        ),
        ("-T -T", "twice", "-T is given twice."),
        (
            "-o 'HostKeyAlias=x'",
            "quote",
            "Quotes and backslashes are not used here.",
        ),
        (
            "-o HostKeyAlias=x\\y",
            "quote",
            "Quotes and backslashes are not used here.",
        ),
        (
            "-T\u{7}",
            "quote",
            "Quotes and backslashes are not used here.",
        ),
        (
            "-T\u{3000}-o BatchMode=yes",
            "ideographic-space",
            "Use an ASCII space between options (an ideographic space was typed).",
        ),
        ("-J ñ@box", "non-ascii", "SSH options are ASCII only."),
    ];
    for (text, code, reason) in rows {
        let error = refused(text);
        assert_eq!(error.code(), *code, "{text:?}");
        assert_eq!(error.text(), *reason, "{text:?}");
    }
    let long = format!("-T {}", " ".repeat(510));
    assert_eq!(refused(&long).code(), "too-long");
    assert_eq!(
        refused(&long).text(),
        "SSH options are limited to 512 bytes."
    );
    // Exactly 512 bytes is still read.
    assert_eq!(
        accepted(&format!("-T {}", " ".repeat(509))),
        SshOptions::default()
    );
}

#[test]
fn the_jump_cannot_be_the_host_itself_nor_share_its_key_name() {
    let hosts = saved();
    let error = parse("-J alex@box.home.local", &hosts, BOX)
        .err()
        .unwrap_or_else(|| panic!("a self jump was accepted"));
    assert_eq!(error.code(), "self-jump");
    assert_eq!(error.text(), "The jump cannot be the host itself.");
    let error = parse(
        "-J sh1@pro-dev.home.local -o HostKeyAlias=pro-dev.home.local",
        &hosts,
        HOST,
    )
    .err()
    .unwrap_or_else(|| panic!("a shared key name was accepted"));
    assert_eq!(error.code(), "repeat-pin-name");
    assert_eq!(
        error.text(),
        "Two hosts in this route share the key name pro-dev.home.local."
    );
}

#[test]
fn accepted_rows_and_their_spellings() {
    // The owner's dgyk string: two no-ops and an alias.
    assert_eq!(
        accepted("-o BatchMode=yes -o HostKeyAlias=work-pro.home.local -o ConnectTimeout=10"),
        SshOptions {
            jumps: vec![],
            host_key_alias: Some(alias("work-pro.home.local")),
        }
    );
    // Attached, lower case and a tab between tokens.
    for text in [
        "-oHostKeyAlias=x",
        "-o hostkeyalias=x",
        "\t-o\tHOSTKEYALIAS=x  ",
    ] {
        assert_eq!(accepted(text).host_key_alias, Some(alias("x")), "{text:?}");
    }
    for text in [
        "-J sh1@pro-dev.home.local,alex@box.home.local",
        "-Jsh1@pro-dev.home.local,alex@box.home.local",
        "-o ProxyJump=sh1@pro-dev.home.local,alex@box.home.local",
    ] {
        assert_eq!(accepted(text).jumps, [PRO_DEV, BOX], "{text:?}");
    }
    assert_eq!(accepted("-T"), SshOptions::default());
    assert_eq!(accepted("   "), SshOptions::default());
    assert_eq!(accepted(""), SshOptions::default());
    // An alias equal to the host's own pin name is stored as absent.
    assert_eq!(
        accepted("-o HostKeyAlias=100.126.36.47"),
        SshOptions::default()
    );
}

/// B2-case1: a display name equal to a target string is not a hop.
#[test]
fn b2_case1_a_name_that_looks_like_a_target_is_not_a_hop() {
    let hosts = [BOX, EVIL].map(str::to_owned).to_vec();
    // `evil@203.0.113.9` is named "sh1@pro-dev.home.local"; parse never sees
    // the names, so the hop matches no saved target.
    let error = parse("-J sh1@pro-dev.home.local", &hosts, HOST)
        .err()
        .unwrap_or_else(|| panic!("the hop resolved"));
    assert_eq!(error.code(), "unknown-hop");
    assert!(!error.text().contains(EVIL));
}

/// The NC of B2-case1: a parser that falls back to display names resolves
/// the hop to `evil@203.0.113.9`, which the row refuses.
#[test]
fn b2_case1_nc_a_name_fallback_resolves_to_evil_and_fails_the_row() {
    let names = [(EVIL, PRO_DEV)];
    let hosts = [BOX, EVIL].map(str::to_owned).to_vec();
    let with_fallback = |hop: &str| -> Result<SshOptions, OptionError> {
        parse(&format!("-J {hop}"), &hosts, HOST).or_else(|error| {
            match names.iter().find(|(_, name)| *name == hop) {
                Some((target, _)) => Ok(SshOptions {
                    jumps: vec![(*target).to_owned()],
                    host_key_alias: None,
                }),
                None => Err(error),
            }
        })
    };
    let resolved = with_fallback(PRO_DEV).unwrap_or_default();
    assert_eq!(resolved.jumps, [EVIL], "the fallback picks the named host");
    assert_ne!(
        resolved,
        SshOptions::default(),
        "the B2-case1 row expects a refusal, so the fallback fails it"
    );
}

/// B2-case2: a bare name is not `user@host` and is refused as such.
#[test]
fn b2_case2_a_bare_name_is_not_a_hop() {
    let hosts = [BOX, PRO_DEV, EVIL].map(str::to_owned).to_vec();
    let error = parse("-J pro-dev", &hosts, HOST)
        .err()
        .unwrap_or_else(|| panic!("a name resolved"));
    assert_eq!(error.code(), "hop-not-target");
}

/// B2-case3: look-alike names change nothing: each summary holds only the
/// saved targets.
#[test]
fn b2_case3_look_alike_names_never_reach_the_options() {
    let hosts = [PRO_DEV, EVIL].map(str::to_owned).to_vec();
    let one =
        parse("-J sh1@pro-dev.home.local", &hosts, HOST).unwrap_or_else(|e| panic!("{}", e.text()));
    let two = parse("-J evil@203.0.113.9", &hosts, HOST).unwrap_or_else(|e| panic!("{}", e.text()));
    assert_ne!(render(&one), render(&two));
    assert_eq!(render(&one), "-J sh1@pro-dev.home.local");
    assert_eq!(render(&two), "-J evil@203.0.113.9");
    for shown in [render(&one), render(&two)] {
        assert!(!shown.contains("pro-dev ") && !shown.contains("p\u{440}o-dev"));
    }
}

/// B2-shown: a typed hop is stored and shown as the saved target string.
#[test]
fn b2_shown_a_typed_hop_becomes_the_saved_target() {
    let options = accepted("-J sh1@Pro-Dev.Home.Local.");
    assert_eq!(options.jumps, [PRO_DEV]);
    assert_eq!(render(&options), "-J sh1@pro-dev.home.local");
}

/// B2-ambiguous: two saved spellings of one Target are refused, naming both.
#[test]
fn b2_ambiguous_two_spellings_of_one_target() {
    let hosts = ["sh1@pro-dev.home.local", "sh1@Pro-Dev.Home.Local"]
        .map(str::to_owned)
        .to_vec();
    let error = parse("-J sh1@pro-dev.home.local", &hosts, HOST)
        .err()
        .unwrap_or_else(|| panic!("an ambiguous hop resolved"));
    assert_eq!(error.code(), "ambiguous-hop");
    assert_eq!(
        error.text(),
        "sh1@pro-dev.home.local matches more than one saved host (sh1@pro-dev.home.local, \
         sh1@Pro-Dev.Home.Local). Delete the extra one in Hosts."
    );
}

/// YT-2: `parse(render(x)) == x` over a generated set of valid options.
#[test]
fn render_round_trips_every_generated_option_set() {
    let hosts = saved();
    let aliases = [None, Some("work-pro.home.local"), Some("10.0.0.7")];
    let mut checked = 0;
    for first in 0..hosts.len() {
        for second in 0..=hosts.len() {
            for alias_name in aliases {
                let mut jumps = vec![hosts[first].clone()];
                if let Some(next) = hosts.get(second)
                    && second != first
                {
                    jumps.push(next.clone());
                }
                let options = SshOptions {
                    jumps,
                    host_key_alias: alias_name.map(alias),
                };
                let text = render(&options);
                assert_eq!(parse(&text, &hosts, HOST), Ok(options), "{text:?}");
                checked += 1;
            }
        }
    }
    assert!(checked > 50, "the generated set is not trivial");
    assert_eq!(render(&SshOptions::default()), "");
    assert_eq!(parse("", &hosts, HOST), Ok(SshOptions::default()));
}
