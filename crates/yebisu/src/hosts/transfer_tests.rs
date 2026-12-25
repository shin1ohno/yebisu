//! Carrying the host list to another iPad: what goes along, and that nothing
//! in it is trusted there.
use super::{
    SavedHosts, Store,
    pin_support::{K1, K2, Root, hosts, options, save_pinned},
    transfer::{Added, MAX_BYTES, export},
};
use crate::{Error, Result};

const DEV: &str = "sh1@pro-dev.home.local";
const BOX: &str = "alex@box.home.local";
const VPS: &str = "root@vps.example";

fn added(added: usize, already: usize, left_out: usize) -> Added {
    Added {
        added,
        already,
        left_out,
    }
}

/// Store A: `DEV` named and trusted, `BOX` through it.
fn sender() -> Result<Root> {
    let a = Root::new("transfer-a")?;
    save_pinned(&a, &[(DEV, K1), (BOX, K2)])?;
    a.store().save_host(DEV, Some("pro-dev"), None, None)?;
    a.store()
        .save_host(BOX, None, Some(&options(&[DEV], None)?), None)?;
    Ok(a)
}

fn untrusted(store: &Store, target: &str) -> bool {
    matches!(store.fingerprints(target), Err(Error::UntrustedHost))
}

#[test]
fn review_10988304163_the_host_list_moves_to_another_ipad_untrusted() -> Result<()> {
    let a = sender()?;
    let text = export(&a.store().load_hosts()?);
    // No key of any kind, and no fingerprint.
    for secret in [K1, K2, "SHA256:", "PRIVATE KEY", "ssh-ed25519", "selected"] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    let b = Root::new("transfer-b")?;
    save_pinned(&b, &[(VPS, K1)])?;
    let (saved, answer) = b.store().import(&text)?;
    assert_eq!(answer, added(2, 0, 0));
    assert_eq!(saved, b.store().load_hosts()?);
    assert_eq!(saved.targets, [VPS, DEV, BOX]);
    assert_eq!(saved.selected, VPS, "the import moved the selection");
    assert_eq!(saved.names.get(DEV).map(String::as_str), Some("pro-dev"));
    assert_eq!(saved.options_of(BOX), options(&[DEV], None)?);
    assert!(untrusted(&b.store(), DEV) && untrusted(&b.store(), BOX));
    assert!(!untrusted(&b.store(), VPS));
    b.oracle().map_err(Error::Ssh)?;
    // Once more changes nothing, and what is saved here wins.
    b.store().save_host(DEV, Some("mine"), None, None)?;
    let before = b.store().load_hosts()?;
    let (saved, answer) = b.store().import(&text)?;
    assert_eq!(answer, added(0, 2, 0));
    assert_eq!(saved, before);
    Ok(())
}

#[test]
fn review_10988304163_no_import_borrows_a_key_trusted_for_another_host() -> Result<()> {
    let b = Root::new("transfer-alias")?;
    save_pinned(&b, &[(VPS, K1)])?;
    let evil = "x@evil.example";
    let behind = "x@behind.example";
    let list = hosts(
        &[evil, behind, "me@vps.example:22", "other@fine.example"],
        &[
            (evil, options(&[], Some("vps.example"))?),
            (behind, options(&[evil], None)?),
        ],
    );
    let (saved, answer) = b.store().import(&export(&list))?;
    // The third is the same computer, whose key was compared for this very
    // address; an account more there is what typing it gives too.
    assert_eq!(
        saved.targets,
        [VPS, "me@vps.example:22", "other@fine.example"]
    );
    assert_eq!(answer, added(2, 0, 2));
    assert!(untrusted(&b.store(), "other@fine.example"));
    // The key another host uses under its alias is not this address's.
    let c = Root::new("transfer-own-name")?;
    let aliased = options(&[], Some("evil.example"))?;
    c.store().save_host(VPS, None, Some(&aliased), None)?;
    c.pin("evil.example", K1)?;
    let (saved, _) = c.store().import(&export(&hosts(&[evil], &[])))?;
    assert_eq!(saved.targets, [VPS]);
    // Nor when another account of the same computer is saved, with its key
    // confirmed under another name.
    let own = "a@evil.example";
    let elsewhere = options(&[], Some("real.example"))?;
    c.store().save_host(own, None, Some(&elsewhere), None)?;
    let (saved, _) = c.store().import(&export(&hosts(&[evil], &[])))?;
    assert_eq!(saved.targets, [VPS, own]);
    Ok(())
}

/// Nothing is trusted yet here, but a key confirmed later for one host must
/// not count for another that never asked for it.
#[test]
fn review_10988304163_an_imported_alias_widens_no_trust() -> Result<()> {
    let evil = "x@evil.example";
    let alias = |name: &str| options(&[], Some(name));
    let import = |saved: &SavedHosts, list: &SavedHosts| -> Result<_> {
        let b = Root::new("transfer-widen")?;
        for target in &saved.targets {
            let options = saved.options_of(target);
            b.store().save_host(target, None, Some(&options), None)?;
        }
        let (after, answer) = b.store().import(&export(list))?;
        assert_eq!(after, b.store().load_hosts()?);
        Ok((after.targets, answer))
    };
    let saved = hosts(&[VPS], &[]);
    let aliased = hosts(&[VPS], &[(VPS, alias("real.example")?)]);
    // Its address, the alias it uses, and its address while it uses an alias.
    for (saved, name) in [
        (&saved, "VPS.example."),
        (&aliased, "real.example"),
        (&aliased, "vps.example"),
    ] {
        let list = hosts(&[evil], &[(evil, alias(name)?)]);
        let left = (vec![VPS.to_owned()], added(0, 0, 1));
        assert_eq!(import(saved, &list)?, left, "{name}");
    }
    // The address itself is the alias of a saved host.
    let real = "x@real.example";
    assert_eq!(import(&aliased, &hosts(&[real], &[]))?.1, added(0, 0, 1));
    // The address of another host of the list, and what goes through it.
    let list = hosts(
        &[evil, BOX, DEV],
        &[
            (evil, alias("pro-dev.home.local")?),
            (BOX, options(&[evil], None)?),
        ],
    );
    let (targets, answer) = import(&SavedHosts::default(), &list)?;
    assert_eq!((targets, answer), (vec![DEV.to_owned()], added(1, 0, 2)));
    // One more account of the same computer has its keys, whatever their name.
    let account = "me@vps.example";
    let list = hosts(&[account], &[(account, alias("real.example")?)]);
    assert_eq!(import(&aliased, &list)?.1, added(1, 0, 0));
    // A key pinned under a name that no saved host has any more.
    let b = Root::new("transfer-stranded")?;
    b.pin("evil.example", K1)?;
    let (_, answer) = b.store().import(&export(&hosts(&[evil], &[])))?;
    assert_eq!(answer, added(0, 0, 1));
    Ok(())
}

/// One computer under two addresses, on purpose. On an empty iPad both come
/// untrusted, and the Trust step names the other before the tap.
#[test]
fn review_10988304163_two_own_hosts_with_one_alias_move_together() -> Result<()> {
    let (lan, away) = ("me@10.0.0.2", "me@studio.tail1.example");
    let one = options(&[], Some("studio"))?;
    let list = hosts(&[lan, away], &[(lan, one.clone()), (away, one.clone())]);
    let b = Root::new("transfer-shared")?;
    let (saved, answer) = b.store().import(&export(&list))?;
    assert_eq!(answer, added(2, 0, 0));
    assert_eq!(
        (&saved.targets, &saved.ssh_options),
        (&list.targets, &list.ssh_options)
    );
    assert!(untrusted(&b.store(), lan) && untrusted(&b.store(), away));
    Ok(())
}

#[test]
fn review_10988304163_a_list_that_is_not_one_is_refused_whole() -> Result<()> {
    let b = Root::new("transfer-bad")?;
    save_pinned(&b, &[(VPS, K1)])?;
    let before = b.store().load_hosts()?;
    let list =
        |targets: &str| format!(r#"{{"kind":"yebisu-hosts","version":1,"targets":[{targets}]}}"#);
    let many: Vec<String> = (0..32).map(|n| format!("\"u@h{n}.example\"")).collect();
    let loops = r#""a@a.example","b@b.example"],"ssh_options":{"a@a.example":{"jumps":["b@b.example"]},"b@b.example":{"jumps":["a@a.example"]}},"x":["#;
    for text in [
        String::new(),
        "ssh me@host".into(),
        "[1]".into(),
        before.encode().to_string(),
        list("7"),
        list(r#""no user""#),
        list(r#""u@h.example -oProxyCommand=x""#),
        list(r#""u@h.example","u@h.example""#),
        list(&many.join(",")),
        list(r#""u@h.example","demo@demo.invalid""#),
        list(loops),
        " ".repeat(MAX_BYTES) + &list(""),
    ] {
        let refused = b.store().import(&text);
        assert!(
            matches!(refused, Err(Error::HostList(_))),
            "{refused:?} for {text:.80}"
        );
        assert_eq!(b.store().load_hosts()?, before);
    }
    // The reason quotes the text: one short line without controls.
    let jump = format!("\\u001b[31m\\u202e\\n{}", "j".repeat(4000));
    let quoted = format!(
        r#"{{"kind":"yebisu-hosts","version":1,"targets":["a@a.example"],"ssh_options":{{"a@a.example":{{"jumps":["{jump}"]}}}}}}"#
    );
    let Err(refused) = b.store().import(&quoted) else {
        panic!("a jump that is no host was taken");
    };
    let said = refused.to_string();
    assert!(said.ends_with("is not a saved host."), "{said}");
    assert!(said.len() < 256, "{} bytes", said.len());
    assert!(!said.contains(|c: char| c.is_control() || c == '\u{202e}'));
    // Nor does a name look like another.
    let named = r#"{"kind":"yebisu-hosts","version":1,"targets":["a@a.example"],"names":{"a@a.example":"\u202eved-orp\u200b"}}"#;
    let (saved, _) = Root::new("transfer-name")?.store().import(named)?;
    let name = saved.names.get("a@a.example").map(String::as_str);
    assert_eq!(name, Some("ved-orp"));
    // An empty list is one.
    assert_eq!(b.store().import(&list(""))?, (before, added(0, 0, 0)));
    let empty = Root::new("transfer-empty")?;
    let (saved, _) = empty.store().import(&list(r#""u@h.example""#))?;
    assert_eq!(saved.selected, "u@h.example");
    assert_eq!(SavedHosts::default().targets.len(), 0);
    Ok(())
}

#[test]
fn review_10988304163_the_status_says_what_the_import_did() {
    let text = added(2, 1, 1).text();
    for words in [
        "Added 2 hosts",
        "compare its key",
        "1 already here",
        "Left out 1 host that would share another host's key.",
    ] {
        assert!(text.contains(words), "no {words:?} in {text}");
    }
    assert_eq!(added(0, 0, 0).text(), "No new host.");
}

#[test]
fn review_6669762507_an_empty_ipad_gets_the_hosts_and_none_of_the_trust() -> Result<()> {
    let (one, two) = ("a@one.invalid", "b@two.invalid");
    let a = Root::new("transfer-one")?;
    save_pinned(&a, &[(one, K1), (two, K2)])?;
    a.store().save_host(one, Some("Studio"), None, None)?;
    let jump = options(&[one], None)?;
    a.store().save_host(two, None, Some(&jump), None)?;
    let text = export(&a.store().load_hosts()?);
    for key in [
        K1,
        K2,
        "ssh-ed25519",
        "SHA256",
        "PRIVATE",
        "fingerprint",
        "pin",
    ] {
        assert!(!text.contains(key), "{key} in {text}");
    }
    let b = Root::new("transfer-new")?;
    let (saved, _) = b.store().import(&text)?;
    assert_eq!(saved.targets, [one, two]);
    assert_eq!(saved.names.get(one).map(String::as_str), Some("Studio"));
    assert_eq!(saved.options_of(two), jump);
    for target in [one, two] {
        assert!(matches!(b.store().pins(target)?, herdr_ssh::Pins::None));
    }
    Ok(())
}
