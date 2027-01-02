//! Open and Connect in the Hosts sheet over a terminal, every button tapped:
//! the chosen host comes on the screen and is the only one that is dialed.
//! The host that was shown stays connected behind it (owner, 2026-12-06).
use super::*;
use crate::{
    handoff_switch_tests::rig::Rig,
    hosts::pin_support::{K1, Root, save_pinned},
    setup::{Reply, fixture_jobs::Served},
    shell::HerdrKind,
};

const SHOWN: &str = "dev@shown.example";
const OTHER: &str = "dev@other.example";

/// What the chosen host is to the app before the tap.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Chosen {
    /// Saved with its key, never opened.
    Saved,
    /// Connected, behind the one on the screen.
    Connected,
    /// Not saved: its key waits for Trust.
    Untrusted,
    /// The host on the screen itself.
    Shown,
}

fn kind(core: bool) -> HerdrKind {
    if core {
        HerdrKind::Herdr2
    } else {
        HerdrKind::Herdr1
    }
}

fn open_from_the_sheet(rig: &mut Rig, chosen: Chosen) {
    rig.click("shell-footer-hosts");
    if chosen == Chosen::Untrusted {
        rig.click("hosts-add");
        rig.view.update(rig.cx, |this, cx| {
            this.setup_input.set_text(OTHER.into());
            cx.notify();
        });
        for button in ["host-scan", "host-trust", "hosts-add-connect"] {
            rig.click(button);
        }
        return;
    }
    let host = if chosen == Chosen::Shown {
        SHOWN
    } else {
        OTHER
    };
    let row = rig.view.read_with(rig.cx, |this, _| {
        this.setup.hosts.iter().position(|saved| saved == host)
    });
    let row = row.unwrap_or_else(|| panic!("{}: {host} is not listed", rig.row));
    rig.click(format!("host-open-{row}").leak());
}

#[gpui::test]
fn the_host_chosen_over_a_terminal_is_the_one_that_opens(cx: &mut TestAppContext) {
    for shown in [false, true] {
        for core in [false, true] {
            for chosen in [
                Chosen::Saved,
                Chosen::Connected,
                Chosen::Untrusted,
                Chosen::Shown,
            ] {
                let root = Root::new("open-other").unwrap_or_else(|e| panic!("root: {e}"));
                let mut saved = vec![(SHOWN, K1)];
                if chosen != Chosen::Untrusted {
                    saved.push((OTHER, K1));
                }
                save_pinned(&root, &saved).unwrap_or_else(|e| panic!("pins: {e}"));
                let hosts = root.store().load_hosts();
                let hosts = hosts.unwrap_or_else(|e| panic!("hosts: {e}"));
                let served = Served::new(root, K1);
                let target = if chosen == Chosen::Shown {
                    SHOWN
                } else {
                    OTHER
                };
                if core {
                    served.0.herdr2.borrow_mut().push(target.into());
                }

                let mut links = Vec::new();
                if chosen == Chosen::Connected {
                    links.push((OTHER, core));
                }
                links.push((SHOWN, shown));
                let mut rig = Rig::arranged(cx, &links, false);
                rig.row = format!("{chosen:?}, shown Herdr 2 {shown}, chosen Herdr 2 {core}");
                rig.view.update(rig.cx, |this, cx| {
                    this.apply_setup_result(Ok(Reply::Hosts(hosts, String::new())));
                    this.setup.loaded = true;
                    this.shell.hosts_sheet.auto_opened = true;
                    this.shell.hosts_sheet.lines.source = Some(|_| Ok("restrict".into()));
                    cx.notify();
                });
                let before = rig
                    .view
                    .read_with(rig.cx, |this, _| this.terminal.link.generation);
                let old = links.len() - 1;
                let new = rig.opens((target, core), |rig| open_from_the_sheet(rig, chosen));

                let row = rig.row.clone();
                rig.view.read_with(rig.cx, |this, _| {
                    assert!(!this.shell.hosts_sheet.visible(), "{row}: the sheet stays");
                    // The same Herdr of the same host is dialed anew.
                    if (chosen, shown) != (Chosen::Shown, core) {
                        let left = this.terminal_for(SHOWN, kind(shown));
                        let left = left.unwrap_or_else(|| panic!("{row}: the host is gone"));
                        assert!(left.live.connected, "{row}: the host is disconnected");
                        assert_eq!(left.link.generation, before, "{row}: it was dialed again");
                    }
                });
                // Typing waits for UIKit after a sheet, and there is none here.
                rig.copy_text("pasted");
                rig.menu("shell-overflow-item-Paste");
                let terminal = if core { "t1" } else { "w1:p1" };
                let pasted = format!("{terminal} paste pasted");
                rig.arrives(new, &pasted);
                assert_eq!(rig.connections[new].received(), [pasted], "{row}");
                assert_eq!(rig.connections[old].received(), [""; 0], "{row}");
                rig.end();
            }
        }
    }
}
