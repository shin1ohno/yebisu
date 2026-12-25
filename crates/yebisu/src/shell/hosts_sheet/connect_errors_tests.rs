//! U1 (plan 3.3, C1.6): a Herdr 1 connect's error texts through jumps.
use super::*;
use crate::{
    hosts::{SavedHosts, ssh_options::SshOptions},
    setup::Reply,
};
use herdr_ssh::{Failure, JumpFailure};

const J: &str = "sh1@pro-dev.home.local";
const K: &str = "sh1@pro-dev2.home.local";
const T: &str = "alex@box.home.local";

/// J, K through J, T through K; J has the display name `pro-dev`.
fn setup() -> Setup {
    let through = |jump: &str| SshOptions {
        jumps: vec![jump.to_owned()],
        host_key_alias: None,
    };
    let hosts = SavedHosts {
        targets: vec![J.into(), K.into(), T.into()],
        selected: T.into(),
        names: [(J.to_owned(), "pro-dev".to_owned())].into(),
        ssh_options: [(K.to_owned(), through(J)), (T.to_owned(), through(K))].into(),
    };
    let mut setup = Setup::default();
    setup.apply(Ok(Reply::Hosts(hosts, String::new())));
    setup
}

fn route_text(error: Error) -> String {
    match error {
        Error::RouteFailed { text } => text,
        other => panic!("not a route failure: {other}"),
    }
}

#[test]
fn the_chain_is_read_as_saved_targets() {
    let setup = setup();
    assert_eq!(saved_chain(&setup, T), vec![J.to_owned(), K.to_owned()]);
    assert_eq!(saved_chain(&setup, K), vec![J.to_owned()]);
    assert!(saved_chain(&setup, J).is_empty(), "a direct host");
    assert!(saved_chain(&setup, "x@nowhere.invalid").is_empty());
}

#[test]
fn a_failure_at_a_jump_names_the_jump_not_a_display_name() {
    let hops = saved_chain(&setup(), T);
    let text = route_text(stop_error(
        ScanStop::Jump {
            leg: 0,
            failure: JumpFailure::Prohibited,
        },
        &hops,
        T,
    ));
    assert_eq!(
        text,
        "sh1@pro-dev.home.local does not allow forwarding for this iPad. Install the line for sh1@pro-dev.home.local shown under SSH options."
    );
    let timeout = route_text(stop_error(
        ScanStop::Jump {
            leg: 1,
            failure: JumpFailure::Session(Failure::Timeout),
        },
        &hops,
        T,
    ));
    assert_eq!(
        timeout,
        "sh1@pro-dev2.home.local did not answer in time from sh1@pro-dev.home.local."
    );
    let refused = route_text(stop_error(
        ScanStop::Jump {
            leg: 1,
            failure: JumpFailure::ChannelRefused,
        },
        &hops,
        T,
    ));
    assert_eq!(
        refused,
        "sh1@pro-dev2.home.local refused the connection to alex@box.home.local."
    );
}

/// The same two failures through the Herdr 2 dial, which has them typed.
#[test]
fn issue_1350_a_herdr2_dial_names_the_hop_that_timed_out() {
    let hops = saved_chain(&setup(), T);
    let jump = herdr_ssh::Error::Jump {
        leg: 1,
        failure: JumpFailure::Session(Failure::Timeout),
    };
    assert_eq!(
        route_text(tunnel_error(jump, &hops, T)),
        "sh1@pro-dev2.home.local did not answer in time from sh1@pro-dev.home.local."
    );
    let target = tunnel_error(Failure::Timeout.into(), &hops, T).to_string();
    assert!(
        target.ends_with("did not answer in time (through sh1@pro-dev2.home.local)"),
        "{target}"
    );
}

#[test]
fn a_shared_key_and_an_unknown_route_have_their_own_texts() {
    let hops = saved_chain(&setup(), T);
    assert_eq!(
        route_text(stop_error(ScanStop::RouteKeyShared { leg: 1 }, &hops, T)),
        "sh1@pro-dev2.home.local has the same host key as alex@box.home.local. This route is refused."
    );
    assert_eq!(
        route_text(stop_error(ScanStop::RouteUnknown, &hops, T)),
        "This host's route is not loaded. Close and reopen Hosts."
    );
}

#[test]
fn any_other_failure_keeps_its_text_and_names_the_last_jump() {
    let hops = saved_chain(&setup(), T);
    let routed = stop_error(
        ScanStop::Other(Error::Ssh("the host is unreachable".into())),
        &hops,
        T,
    );
    assert!(
        matches!(&routed, Error::Ssh(text) if text == "the host is unreachable (through sh1@pro-dev2.home.local)"),
        "{routed:?}"
    );
    let direct = stop_error(
        ScanStop::Other(Error::Ssh("the host is unreachable".into())),
        &[],
        J,
    );
    assert!(
        matches!(&direct, Error::Ssh(text) if text.starts_with("the host is unreachable. Check ")),
        "a direct host's text says what to check: {direct:?}"
    );
    let other = stop_error(ScanStop::Other(Error::UntrustedHost), &hops, T);
    assert!(matches!(other, Error::UntrustedHost), "{other:?}");
}

#[test]
fn an_sdk_failure_of_the_destination_names_the_last_jump() {
    let hops = saved_chain(&setup(), T);
    let error = connect_error(sheprd_client::Error::Disconnected, &hops, T);
    assert!(
        matches!(&error, Error::Ssh(text) if text == "client is disconnected (through sh1@pro-dev2.home.local)"),
        "{error:?}"
    );
}

/// Review 1512010987: the text a direct host's refusal shows can be followed
/// on an iPad.
#[test]
fn review_1512010987_a_direct_host_that_refuses_the_key_says_what_to_do() {
    use sheprd_client::ssh::{Error as Ssh, SshFailure};
    const TARGET: &str = "sh1@work-pro.home.local";
    let refused = || sheprd_client::Error::Ssh(Ssh::Refused(SshFailure::Auth));
    let text = connect_error(refused(), &[], TARGET).to_string();
    assert!(
        text.contains("sh1@work-pro.home.local refused this iPad's key"),
        "{text}"
    );
    assert!(text.contains("authorized_keys"), "{text}");
    assert!(
        !text.contains("agent") && !text.contains("ControlMaster"),
        "{text}"
    );
    // Through jumps too: the destination refused, and the way to it is named.
    let hops = saved_chain(&setup(), T);
    let text = connect_error(refused(), &hops, T).to_string();
    assert!(
        text.contains("alex@box.home.local refused this iPad's key"),
        "{text}"
    );
    assert!(text.contains("(through sh1@pro-dev2.home.local)"), "{text}");
}

/// herdr-app#1213: a Mac whose Remote Login is off does not answer, on the
/// home network and in a tailnet alike. The text says where to turn it on.
#[test]
fn issue_1213_a_mac_that_does_not_answer_names_remote_login() {
    let shown = |text: &str, target: &str, hops: &[String]| {
        stop_error(ScanStop::Other(Error::Ssh(text.into())), hops, target).to_string()
    };
    const WHERE: &str =
        "If it is a Mac, turn on Remote Login in its System Settings > General > Sharing.";
    for target in [
        "alex@mac.tailnet.ts.net",
        "alex@100.64.0.7",
        "alex@[fd7a:115c:a1e0::7]",
        "alex@mac",
        "alex@mac.local",
        "alex@192.168.1.7:2222",
    ] {
        for failure in ["the host is unreachable", "the host did not answer in time"] {
            let text = shown(failure, target, &[]);
            assert!(
                text.contains(failure) && text.contains(WHERE),
                "{target}: {text}"
            );
        }
        for failure in ["authentication refused", "the host key is not trusted"] {
            let text = shown(failure, target, &[]);
            assert!(!text.contains("Remote Login"), "{text}");
        }
    }
    let public = shown("the host is unreachable", "root@203.0.113.5", &[]);
    assert!(
        !public.contains("Remote Login"),
        "a server on the internet: {public}"
    );
    // Through a jump the last jump was the one that could not reach it.
    let routed = shown("the host is unreachable", T, &[J.to_owned()]);
    assert!(!routed.contains("Remote Login"), "{routed}");
}
