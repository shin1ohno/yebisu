use super::*;

fn remote(exit_status: Option<u32>) -> TunnelExit {
    TunnelExit::Remote {
        exit_status,
        stderr_tail: b"yebisu-modhost: something private".to_vec(),
    }
}

#[test]
fn a_missing_program_is_said_as_such_and_not_dialled_again() {
    let fault = fault_of(&remote(Some(command::NOT_FOUND)));
    assert_eq!(fault, Some(Fault::NotInstalled));
    assert_eq!(
        Fault::NotInstalled.to_string(),
        "yebisu-modhost is not installed on this host."
    );
    assert!(!Fault::NotInstalled.retries());
    // It ended as it should, or something else took it.
    assert_eq!(fault_of(&remote(Some(0))), None);
    assert_eq!(fault_of(&remote(None)), None);
}

#[test]
fn a_program_that_fails_is_named_without_its_words() -> Result<(), &'static str> {
    let fault = fault_of(&remote(Some(1))).ok_or("nothing is said")?;
    assert_eq!(
        fault.to_string(),
        "yebisu-modhost ended with an error on this host."
    );
    assert!(fault.retries());
    Ok(())
}

#[test]
fn a_program_of_another_version_waits_for_the_person() {
    for words in [
        // The one that serves single mods, and the one that serves windows.
        "Error: attach speaks protocol 1 only; usage: yebisu-modhost attach --proto 1 ...",
        "this yebisu-modhost does not speak protocol 2; update it",
    ] {
        let fault = fault_of(&TunnelExit::Remote {
            exit_status: Some(1),
            stderr_tail: words.as_bytes().to_vec(),
        });
        assert_eq!(fault, Some(Fault::Version), "{words}");
    }
    assert!(!Fault::Version.retries());
}

#[test]
fn ssh_ends_have_the_words_of_their_class() {
    let cases = [
        (Failure::Auth, Some(Fault::Refused)),
        (Failure::HostKeyChanged, Some(Fault::Untrusted)),
        (Failure::HostKeyUnknown, Some(Fault::Untrusted)),
        (Failure::Timeout, Some(Fault::Unreachable)),
        (Failure::Unreachable, Some(Fault::Unreachable)),
        (Failure::Protocol, Some(Fault::Lost)),
        (Failure::Cancelled, None),
    ];
    for (failure, fault) in cases {
        assert_eq!(fault_of(&TunnelExit::Ssh(failure)), fault, "{failure:?}");
        let failure = JumpFailure::Session(failure);
        assert_eq!(fault_of(&TunnelExit::Jump { leg: 0, failure }), fault);
    }
    let leg = 1;
    let prohibited = JumpFailure::Prohibited;
    let fault = fault_of(&TunnelExit::Jump {
        leg,
        failure: prohibited,
    });
    assert!(fault.is_some_and(|fault| !fault.retries()));
    let failure = JumpFailure::NextUnreachable;
    let fault = fault_of(&TunnelExit::Jump { leg, failure });
    assert!(fault.is_some_and(Fault::retries));
}

#[test]
fn an_untrusted_host_waits_for_the_person() {
    let untrusted = fault_of_check(&crate::Error::UntrustedHost);
    assert_eq!(untrusted, Fault::Untrusted);
    assert!(!untrusted.retries());
    let gone = fault_of_check(&crate::Error::Ssh("me@secret-host".into()));
    assert_eq!(gone, Fault::Unreachable);
    assert!(!gone.to_string().contains("secret"));
    let broken = fault_of_check(&crate::Error::LogHome);
    assert!(!broken.retries());
}
