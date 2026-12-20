//! The passkey and the client id: strict parsing, no printing, wiped on drop.

use std::fmt::{Debug, Display};
use std::mem::needs_drop;

use yebisu_et::Error;
use yebisu_et::crypto::{Opener, Prover, Sealer};
use yebisu_et::secret::{CLIENT_ID_LEN, ClientId, PASSKEY_LEN, Passkey};
use zeroize::ZeroizeOnDrop;

const PASSKEY: &[u8; PASSKEY_LEN] = b"Xq7Rb2Lm9Tz4Kp1Wc8Vn3Hd6Fs5Jg0Ya";
const CLIENT_ID: &[u8; CLIENT_ID_LEN] = b"Ab3dE5gH7jK9mN1p";

/// Fails to compile when `$ty` implements any of the traits: the trait item
/// below becomes ambiguous (the static_assertions technique, without the crate).
macro_rules! assert_not_impl {
    ($ty:ty: $($bound:path),+) => {
        const _: fn() = || {
            trait AmbiguousIfImpl<A> {
                fn some_item() {}
            }
            impl<T: ?Sized> AmbiguousIfImpl<()> for T {}
            $({
                #[allow(dead_code)]
                struct Invalid;
                impl<T: ?Sized + $bound> AmbiguousIfImpl<Invalid> for T {}
            })+
            let _ = <$ty as AmbiguousIfImpl<_>>::some_item;
        };
    };
}

// T1, T9: neither secret can reach a log line, a panic message or a copy.
assert_not_impl!(Passkey: Debug, Display, Clone);
assert_not_impl!(ClientId: Debug, Display, Clone);
assert_not_impl!(Prover: Debug, Clone);
assert_not_impl!(Sealer: Debug, Clone);
assert_not_impl!(Opener: Debug, Clone);

fn wiped_on_drop<T: ZeroizeOnDrop>() -> bool {
    needs_drop::<T>()
}

/// The passkey promises ZeroizeOnDrop and must have drop glue to keep it
/// (mutation `secret-drop-glue`). The other three lines only show that drop
/// glue exists: crypto_secretbox's cipher has a Drop of its own, so they stay
/// true whatever this crate does and cannot show that a key is wiped.
#[test]
fn secrets_have_drop_glue() {
    assert!(wiped_on_drop::<Passkey>());
    assert!(needs_drop::<Prover>());
    assert!(needs_drop::<Sealer>());
    assert!(needs_drop::<Opener>());
}

#[test]
fn passkey_accepts_32_letters_and_digits() -> Result<(), Error> {
    Passkey::from_ascii(PASSKEY)?;
    Passkey::from_ascii(&[b'0'; PASSKEY_LEN])?;
    Passkey::from_ascii(b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdef")?;
    Ok(())
}

#[test]
fn passkey_refuses_other_lengths() {
    for length in [0, 1, 16, PASSKEY_LEN - 1, PASSKEY_LEN + 1, 64] {
        let text = vec![b'a'; length];
        assert!(
            matches!(Passkey::from_ascii(&text), Err(Error::Passkey)),
            "length {length}"
        );
    }
}

#[test]
fn passkey_refuses_bytes_outside_the_alphabet() {
    for byte in (0..=u8::MAX).filter(|byte| !byte.is_ascii_alphanumeric()) {
        let mut text = *PASSKEY;
        text[PASSKEY_LEN / 2] = byte;
        assert!(
            matches!(Passkey::from_ascii(&text), Err(Error::Passkey)),
            "byte {byte:#04x}"
        );
    }
}

#[test]
fn client_id_accepts_16_letters_and_digits() -> Result<(), Error> {
    let id = ClientId::from_ascii(CLIENT_ID)?;
    assert_eq!(id.as_str().as_bytes(), CLIENT_ID);
    Ok(())
}

#[test]
fn client_id_refuses_other_shapes() {
    for length in [0, CLIENT_ID_LEN - 1, CLIENT_ID_LEN + 1, PASSKEY_LEN] {
        let text = vec![b'a'; length];
        assert!(
            matches!(ClientId::from_ascii(&text), Err(Error::ClientId)),
            "length {length}"
        );
    }
    for byte in (0..=u8::MAX).filter(|byte| !byte.is_ascii_alphanumeric()) {
        let mut text = *CLIENT_ID;
        text[0] = byte;
        assert!(
            matches!(ClientId::from_ascii(&text), Err(Error::ClientId)),
            "byte {byte:#04x}"
        );
    }
}

/// The errors a bad secret produces say nothing about its bytes.
#[test]
fn errors_do_not_echo_the_input() {
    let mut text = *PASSKEY;
    text[0] = b'/';
    let shown = match Passkey::from_ascii(&text) {
        Ok(_) => String::from("accepted"),
        Err(error) => format!("{error} {error:?}"),
    };
    assert!(!shown.contains("Xq7"), "{shown}");
    assert!(!shown.contains("Jg0Ya"), "{shown}");
}
