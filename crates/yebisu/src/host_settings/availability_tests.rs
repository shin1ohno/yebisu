use super::*;

#[test]
fn every_start_refusal_has_a_fixed_distinct_message() {
    let all = [
        Availability::Disconnected,
        Availability::CredentialUnavailable,
        Availability::UnsupportedIdentityFence,
        Availability::UnsupportedTeardownFence,
        Availability::UnsupportedReader,
        Availability::UnknownPath,
        Availability::Failed,
    ];
    for (index, one) in all.iter().enumerate() {
        assert!(one.message().contains("navailable"));
        for other in &all[index + 1..] {
            assert_ne!(one.message(), other.message());
        }
    }
}

#[test]
fn errors_map_to_their_own_refusal() {
    assert_eq!(
        Availability::of(&Error::CredentialUnavailable),
        Availability::CredentialUnavailable
    );
    assert_eq!(
        Availability::of(&Error::UnsupportedTeardownFence),
        Availability::UnsupportedTeardownFence
    );
    assert_eq!(
        Availability::of(&Error::UnknownPath),
        Availability::UnknownPath
    );
    assert_eq!(Availability::of(&Error::Transport), Availability::Failed);
}
