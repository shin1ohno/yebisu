//! E2b: the Edit host sheet's Herdr 2 transport. SSH is the default; a
//! chosen ET destination is written beside the hosts file off the UI
//! thread and ends the host's running ET sessions; a refused name is never
//! written; and a build without an ET client shows no block at all.
use super::*;
use crate::{
    et::{
        registry::{self, Guard},
        seam::{self, Link},
        settings,
        test_support::{FakeLink, FakeRevisions},
    },
    hosts::{SavedHosts, mutants},
    setup::Reply,
};
use gpui::{TestAppContext, VisualTestContext, size};
use std::{path::Path, sync::Arc};

const HOST: &str = "dev@box.home.local";
const TAILNET_NAME: &str = "box.tail1234.ts.net";
/// Generations of this file's fake ET sessions, apart from other files'.
const GENERATION: u64 = 1 << 42;

/// An empty container directory of this process for `name`.
fn container(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("yebisu-et-sheet-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

/// The Edit host sheet of the saved `HOST`, its ET setting in `root`.
fn edit_sheet<'a>(
    cx: &'a mut TestAppContext,
    root: &Path,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.apply_setup_result(Ok(Reply::Hosts(
            SavedHosts {
                selected: HOST.into(),
                targets: vec![HOST.into()],
                ..SavedHosts::default()
            },
            String::new(),
        )));
        this.setup.loaded = true;
        this.shell.hosts_sheet.auto_opened = true;
        this.shell.hosts_sheet.et.root = Some(root.to_owned());
        this.open_hosts(cx);
        this.hosts_open_add(SheetMode::Edit, HOST, cx);
    });
    cx.run_until_parked();
    (view, cx)
}

/// The destination saved for `HOST` in `root`.
fn saved_in(root: &Path) -> Result<Option<Destination>, String> {
    settings::load(root)
        .map(|settings| settings.destination(HOST).cloned())
        .map_err(|e| format!("settings: {e}"))
}

fn tailnet_name() -> Destination {
    Destination::parse(TAILNET_NAME).unwrap_or_else(|e| panic!("{TAILNET_NAME}: {e:?}"))
}

#[test]
fn ssh_writes_no_destination_and_et_writes_the_typed_one() {
    assert_eq!(shown(None), Transport::Ssh);
    assert_eq!(shown(Some(&tailnet_name())), Transport::Et);
    assert_eq!(wanted(Transport::Ssh, "anything at all"), Ok(None));
    assert_eq!(
        wanted(Transport::Et, " Box.Tail1234.ts.net "),
        Ok(Some(tailnet_name()))
    );
    assert_eq!(
        wanted(Transport::Et, "box_1.ts.net"),
        Err(DestinationError::Character)
    );
    assert_eq!(wanted(Transport::Et, ""), Err(DestinationError::Empty));
}

/// The row: a saved host without a setting shows SSH, with no destination
/// field, and opening the sheet writes nothing.
fn opens_on_ssh(cx: &mut TestAppContext) -> Result<(), String> {
    seam::offer_on_this_thread();
    let root = container("default");
    let (view, cx) = edit_sheet(cx, &root);
    let (host, saved, chosen) = view.update(cx, |this, _| {
        let et = &this.shell.hosts_sheet.et;
        (et.host.clone(), et.saved.clone(), et.chosen)
    });
    if host.as_deref() != Some(HOST) {
        return Err("the Edit host sheet has no transport".into());
    }
    if saved != Some(None) {
        return Err(format!("the sheet read {saved:?}"));
    }
    if chosen != Transport::Ssh {
        return Err("a host without a setting shows ET".into());
    }
    if cx.debug_bounds("host-et-ssh").is_none() || cx.debug_bounds("host-et-save").is_none() {
        return Err("the transport is not drawn".into());
    }
    if cx.debug_bounds("host-et-destination").is_some() {
        return Err("SSH shows an ET destination".into());
    }
    if root.join(settings::FILE).exists() {
        return Err("opening the sheet wrote a setting".into());
    }
    Ok(())
}

#[gpui::test]
fn e2b_a_saved_host_opens_on_ssh(cx: &mut TestAppContext) {
    assert_eq!(opens_on_ssh(cx), Ok(()));
}

#[gpui::test]
fn e2b_nc_et_by_default_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::EtByDefault, || opens_on_ssh(cx)),
        Err("a host without a setting shows ET".into())
    );
}

#[gpui::test]
fn e2b_without_an_et_client_the_sheet_has_no_transport(cx: &mut TestAppContext) {
    let root = container("absent");
    let (view, cx) = edit_sheet(cx, &root);
    view.update(cx, |this, cx| {
        assert_eq!(this.shell.hosts_sheet.et.host, None);
        // Nothing reacts either: there is nothing to choose or save.
        this.et_choose(Transport::Et, cx);
        this.et_save(cx);
        assert_eq!(this.shell.hosts_sheet.et.chosen, Transport::Ssh);
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("host-et-ssh").is_none());
    assert!(!root.join(settings::FILE).exists());
}

#[gpui::test]
fn e2b_et_saves_the_destination_and_ends_the_hosts_et_sessions(cx: &mut TestAppContext) {
    seam::offer_on_this_thread();
    let root = container("save");
    let (view, cx) = edit_sheet(cx, &root);
    // A running ET session of the host, which the change must end.
    let link = FakeLink::new(true);
    let held: Arc<dyn Link> = link.clone();
    let revisions = FakeRevisions::new((1, 1));
    registry::insert(
        GENERATION,
        &held,
        Arc::new(Guard::new(HOST, (1, 1), revisions.reader())),
    );
    view.update(cx, |this, cx| this.et_choose(Transport::Et, cx));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("host-et-destination").is_some(),
        "ET shows its destination"
    );
    view.update(cx, |this, cx| {
        let Some(field) = this.shell.hosts_sheet.et.field.clone() else {
            panic!("no destination field");
        };
        field.update(cx, |field, _| field.set_text(TAILNET_NAME.into()));
        this.et_save(cx);
        assert!(
            this.shell.hosts_sheet.et.busy,
            "the write runs off the UI thread"
        );
    });
    cx.run_until_parked();
    assert_eq!(saved_in(&root), Ok(Some(tailnet_name())));
    view.update(cx, |this, _| {
        let et = &this.shell.hosts_sheet.et;
        assert!(!et.busy);
        assert_eq!(et.saved, Some(Some(tailnet_name())));
        assert_eq!(et.failure, None);
    });
    assert_eq!(link.kills(), 1, "the change ended the host's ET session");
    assert!(registry::carried(GENERATION).is_none());

    // A new sheet reads the saved destination; nothing can be chosen
    // before the read answers.
    view.update(cx, |this, cx| {
        this.hosts_close(cx);
        this.hosts_open_add(SheetMode::Edit, HOST, cx);
        this.et_choose(Transport::Ssh, cx);
        assert_eq!(
            this.shell.hosts_sheet.et.saved, None,
            "read in the background"
        );
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        let et = &this.shell.hosts_sheet.et;
        assert_eq!(et.saved, Some(Some(tailnet_name())));
        assert_eq!(et.chosen, Transport::Et);
        let Some(field) = et.field.clone() else {
            panic!("no destination field");
        };
        assert_eq!(field.read(cx).text(), TAILNET_NAME);
    });

    // Back to SSH: the destination goes.
    view.update(cx, |this, cx| {
        this.et_choose(Transport::Ssh, cx);
        this.et_save(cx);
    });
    cx.run_until_parked();
    assert_eq!(saved_in(&root), Ok(None));
    view.update(cx, |this, _| {
        assert_eq!(this.shell.hosts_sheet.et.saved, Some(None));
    });
}

#[gpui::test]
fn e2b_a_refused_name_is_never_written(cx: &mut TestAppContext) {
    seam::offer_on_this_thread();
    let root = container("refused");
    let (view, cx) = edit_sheet(cx, &root);
    view.update(cx, |this, cx| this.et_choose(Transport::Et, cx));
    cx.run_until_parked();
    for typed in ["", "box_1.ts.net", "100.64.0.1/10", "-box.ts.net"] {
        view.update(cx, |this, cx| {
            let Some(field) = this.shell.hosts_sheet.et.field.clone() else {
                panic!("no destination field");
            };
            field.update(cx, |field, _| field.set_text(typed.into()));
            this.et_save(cx);
            assert!(!this.shell.hosts_sheet.et.busy, "{typed:?} started a write");
        });
        cx.run_until_parked();
        assert!(!root.join(settings::FILE).exists(), "{typed:?} was written");
    }
}
