use super::*;
use crate::host_settings::test_support::{
    HOST, PATH, leaked_owner, ready_owner, retained, selection,
};

fn request(host: &str, path: ConfigPath) -> Result<Identity, Error> {
    Ok(Identity {
        host: HostId::new(host)?,
        connection_generation: 5,
        request_id: 1,
        path,
    })
}

fn accept(owner: &Owner, generation: u64) -> Result<ApprovedReadContext, Error> {
    owner.accept(generation, request, Instant::now())
}

#[test]
fn a_retained_copy_binds_only_to_its_own_host_and_current_revisions() {
    let owner = leaked_owner();
    owner.retain(retained(HOST, 0, 0));
    assert!(!owner.bind("other@127.0.0.1:22", 5));
    owner.retain(retained(HOST, 0, 0));
    owner.bump_trust();
    assert!(!owner.bind(HOST, 5), "a trust change after the dial");
    owner.retain(retained(HOST, 0, 1));
    owner.bump_credential();
    assert!(!owner.bind(HOST, 5), "a key change after the dial");
    owner.retain(retained(HOST, 1, 1));
    assert!(owner.bind(HOST, 5));
}

#[test]
fn accept_requires_this_connection_the_path_and_the_approval() {
    let owner = ready_owner();
    assert!(accept(owner, 5).is_ok());
    assert_eq!(accept(owner, 6).err(), Some(Error::CredentialUnavailable));
    owner.retire(HOST, 5);
    assert_eq!(accept(owner, 5).err(), Some(Error::CredentialUnavailable));
    let owner = ready_owner();
    owner
        .select(selection(HOST, None, true))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(accept(owner, 5).err(), Some(Error::UnknownPath));
    owner
        .select(selection(HOST, Some("relative/path"), true))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(accept(owner, 5).err(), Some(Error::UnsafePath));
    owner
        .select(selection(HOST, Some(PATH), false))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(accept(owner, 5).err(), Some(Error::UnsupportedReader));
}

#[test]
fn a_credential_or_trust_change_retires_the_copy_and_every_context() {
    for bump in [Owner::bump_credential, Owner::bump_trust] {
        let owner = ready_owner();
        let context = accept(owner, 5).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(owner.current(&context));
        bump(owner);
        assert!(!owner.current(&context));
        assert_eq!(accept(owner, 5).err(), Some(Error::CredentialUnavailable));
    }
}

#[test]
fn every_selection_change_invalidates_an_accepted_context() {
    let owner = ready_owner();
    let context = accept(owner, 5).unwrap_or_else(|e| panic!("{e:?}"));
    owner
        .select(selection(HOST, Some(PATH), true))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!owner.current(&context), "same selection, new view epoch");
    let context = accept(owner, 5).unwrap_or_else(|e| panic!("{e:?}"));
    owner.deselect();
    assert!(!owner.current(&context));
}

#[test]
fn a_revision_counter_that_would_wrap_fails_closed() {
    for (credential, trust) in [(u64::MAX, 0), (0, u64::MAX)] {
        let owner = ready_owner();
        owner.set_revisions_for_test(credential, trust);
        owner.bump_credential();
        owner.bump_trust();
        assert_eq!(owner.revisions(), Err(Error::UnsupportedIdentityFence));
        assert_eq!(
            accept(owner, 5).err(),
            Some(Error::UnsupportedIdentityFence)
        );
        owner.retain(retained(HOST, 0, 0));
        assert!(!owner.bind(HOST, 5));
    }
}

#[test]
fn debug_output_carries_no_key_pin_or_host_text() {
    let owner = ready_owner();
    let context = accept(owner, 5).unwrap_or_else(|e| panic!("{e:?}"));
    let text = format!("{:?}", context.authority);
    assert!(text.contains("generation"));
    for secret in ["127.0.0.1", "tester", "2222", "Keys", "ClientKey"] {
        assert!(!text.contains(secret), "{secret}");
    }
}

#[test]
fn view_stamp_changes_on_each_authority_and_view_invalidation() {
    for bump in [Owner::bump_credential, Owner::bump_trust] {
        let owner = ready_owner();
        let before = owner.view_stamp();
        assert_eq!(
            before.as_ref().and_then(|stamp| stamp.bound_generation),
            Some(5)
        );
        bump(owner);
        assert_ne!(owner.view_stamp(), before);
        assert_eq!(
            owner.view_stamp().and_then(|stamp| stamp.bound_generation),
            None
        );
    }
    let owner = ready_owner();
    let before = owner.view_stamp();
    owner.deselect();
    assert_ne!(owner.view_stamp(), before);
    let before = owner.view_stamp();
    assert!(owner.select(selection(HOST, Some(PATH), true)).is_ok());
    assert_ne!(owner.view_stamp(), before);
    owner.retire(HOST, 5);
    assert_eq!(
        owner.view_stamp().and_then(|stamp| stamp.bound_generation),
        None
    );
}

#[test]
fn view_stamp_rejects_exhausted_owner() {
    let owner = ready_owner();
    owner.set_revisions_for_test(u64::MAX, 0);
    owner.bump_credential();
    assert!(owner.view_stamp().is_none());
}
