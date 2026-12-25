//! The words of a refusal: what the person can act on, bounded and plain
//! whatever the host wrote.
use super::fixtures::{Session, publication, with};
use super::*;
use crate::diagnostics::tests::recorded;
use yebisu_mod_wire::{Component, Op};

fn words(name: Option<&str>, reason: &str) -> String {
    notice::words(name, &Error::UnsupportedOp(reason.into()))
}

#[test]
fn issue_2112_the_refused_method_is_named_from_the_bytes_of_the_runner() -> Result<()> {
    let shimmer = Op::Method {
        name: "shimmer".into(),
        args: vec![],
    };
    let publish = publication(1, 1, vec![with(Component::Div, None, &[], vec![shimmer])])?;
    let mut session = Session::new()?;
    let mut theirs = tables();
    theirs.methods.insert("shimmer".into());
    let bytes = session.encode_with(publish, &theirs)?;
    let mut state = ModViewState::default();
    state.install(session.adopt_bytes(&bytes));
    assert_eq!(
        state.notice().as_deref(),
        Some("shimmer is not supported yet")
    );
    Ok(())
}

/// Nothing was ever drawn of it, so nothing else says which mod it is.
#[test]
fn a_mod_refused_at_first_is_named_by_its_id() {
    let mut state = ModViewState::of("build-log");
    state.install(Err(Error::NoView));
    assert_eq!(
        state.notice().as_deref(),
        Some("build-log: the publication has no view")
    );
}

#[test]
fn issue_1643_untrusted_words_are_bounded_and_plain() {
    let long = words(Some(&"n".repeat(5_000)), &"r".repeat(200_000));
    assert!(long.chars().count() <= 24 + 2 + 120, "{long}");
    assert!(long.starts_with("nnn") && long.ends_with('…'), "{long}");
    let hostile = words(Some("a\u{1b}[31m\nb"), "x\r\n\u{202e}y\u{200b}\u{2066}\0z");
    assert_eq!(hostile, "a[31mb: xyz is not supported yet");
    assert_eq!(words(Some("\u{202e}"), "x"), "x is not supported yet");
    assert_eq!(words(None, "日本語"), "日本語 is not supported yet");
}

#[test]
fn issue_639_each_refusal_is_logged_once_by_a_static_code() {
    let refusals = [
        Error::Renderer(yebisu_mod_renderer::Error::NotAdopted),
        Error::Wire(yebisu_mod_wire::Error::DigestMismatch),
        Error::NoView,
        Error::UnsupportedComponent(Component::Progress),
        Error::UnsupportedOp("SECRET".into()),
        Error::StyleArgument("w".into()),
        Error::UnknownFixture("missing".into()),
        Error::TooManyRows(10_001),
        Error::Skipped("SECRET".into()),
    ];
    let mut state = ModViewState::default();
    let mut codes = recorded(|| {
        for _ in 0..3 {
            for refusal in &refusals {
                state.install(Err(refusal.clone()));
            }
            state.install(Fixture::Counter.adopt());
        }
    });
    codes.sort_unstable();
    assert_eq!(codes, CODES);
}
