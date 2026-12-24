use super::*;
use sheprd_core_client::Method;

fn refused(kind: Option<&str>, message: &str) -> Error {
    Error::Refused {
        method: Method::TerminalKill,
        kind: kind.map(str::to_owned),
        message: message.into(),
    }
}

#[test]
fn only_a_lost_link_is_more_than_one_request() {
    assert!(one_request(&refused(None, "no").into()));
    assert!(one_request(&Error::Timeout(Method::TerminalRun).into()));
    assert!(!one_request(&Error::Lost.into()));
    assert!(!one_request(&crate::Error::CoreState));
}

#[test]
fn a_silent_core_is_not_a_pane_failure_but_a_silent_machine_is() {
    let silent = Error::Timeout(Method::TerminalAttach);
    assert!(one_pane("box/t7", &silent));
    assert!(!one_pane("t7", &silent));
    assert!(one_pane("t7", &refused(None, "no")));
    assert!(!one_pane("box/t7", &Error::Lost));
}

#[test]
fn an_unended_terminal_closes_here_only_when_nothing_of_this_core_is_lost() {
    let unreachable = refused(None, "cannot reach box:\u{1b}[31m no answer\nwithin 20 s");
    let Unended::ClosedHere(text) = unended("box/t7", &unreachable) else {
        panic!("the pane of an unreachable machine stayed");
    };
    assert!(text.contains("may still run on box"), "{text}");
    assert!(!text.chars().any(char::is_control), "{text:?}");
    assert!(text.chars().count() <= 160);
    // The client stops waiting before the core does (10 s against 20 s).
    let silent = Error::Timeout(Method::TerminalKill);
    assert!(matches!(unended("box/t7", &silent), Unended::ClosedHere(_)));
    assert_eq!(unended("t7", &silent), Unended::Kept);
    assert_eq!(unended("t7", &unreachable), Unended::Kept);
    assert_eq!(unended("box/t7", &Error::Lost), Unended::Kept);
    assert_eq!(
        unended("t7", &refused(Some("not_found"), "")),
        Unended::Gone
    );
}
