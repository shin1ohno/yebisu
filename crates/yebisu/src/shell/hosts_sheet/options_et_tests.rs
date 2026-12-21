//! E2b: the Edit host sheet's Herdr 2 transport. SSH is the default; a
//! chosen ET destination is written beside the hosts file off the UI
//! thread and ends the host's running ET sessions; a refused name is never
//! written; and a build without an ET client shows no block at all.
//! Destination limit: ET starts at Tailscale only, also for a host saved
//! before the limit existed (NC `EtLimitByDefault`), and No limit alone is
//! saved and ends the host's ET sessions as the ET option does. Optional
//! destination: with the field empty, Tailscale only cannot be saved and
//! No limit can, and reads back (NC `EtEmptyRefused`); clearing the field
//! is saved and ends the host's ET sessions.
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
/// The host of the limit's save row, apart from `HOST`: the registry of ET
/// sessions is the process's, and a change revokes by host.
const LIMIT_HOST: &str = "dev@limit.home.local";
/// The hosts of the optional destination's rows, apart from the others'.
const OPTIONAL_HOST: &str = "dev@optional.home.local";
const OPTIONAL_NC_HOST: &str = "dev@optional-nc.home.local";
const CLEAR_HOST: &str = "dev@clear.home.local";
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
    edit_sheet_of(cx, root, HOST)
}

/// The Edit host sheet of the saved `host`, its ET setting in `root`.
fn edit_sheet_of<'a>(
    cx: &'a mut TestAppContext,
    root: &Path,
    host: &str,
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.apply_setup_result(Ok(Reply::Hosts(
            SavedHosts {
                selected: host.into(),
                targets: vec![host.into()],
                ..SavedHosts::default()
            },
            String::new(),
        )));
        this.setup.loaded = true;
        this.shell.hosts_sheet.auto_opened = true;
        this.shell.hosts_sheet.et.root = Some(root.to_owned());
        this.open_hosts(cx);
        this.hosts_open_add(SheetMode::Edit, host, cx);
    });
    cx.run_until_parked();
    (view, cx)
}

/// The setting saved for `HOST` in `root`.
fn saved_in(root: &Path) -> Result<Option<HostEt>, String> {
    saved_of(root, HOST)
}

/// The setting saved for `host` in `root`.
fn saved_of(root: &Path, host: &str) -> Result<Option<HostEt>, String> {
    settings::load(root)
        .map(|settings| settings.host(host).cloned())
        .map_err(|e| format!("settings: {e}"))
}

fn tailnet_name() -> HostEt {
    limited(Limit::Tailscale)
}

fn limited(limit: Limit) -> HostEt {
    let destination =
        Destination::parse(TAILNET_NAME).unwrap_or_else(|e| panic!("{TAILNET_NAME}: {e:?}"));
    HostEt::at(destination, limit)
}

/// No limit without a destination of its own.
fn own_address() -> HostEt {
    HostEt::new(None, Limit::Any)
        .unwrap_or_else(|e| panic!("no limit without a destination: {e:?}"))
}

#[test]
fn ssh_writes_no_destination_and_et_writes_the_typed_one() {
    assert_eq!(shown(None), Transport::Ssh);
    assert_eq!(shown(Some(&tailnet_name())), Transport::Et);
    assert_eq!(
        wanted(Transport::Ssh, "anything at all", Limit::Any),
        Ok(None)
    );
    assert_eq!(
        wanted(Transport::Et, " Box.Tail1234.ts.net ", Limit::Tailscale),
        Ok(Some(tailnet_name()))
    );
    assert_eq!(
        wanted(Transport::Et, TAILNET_NAME, Limit::Any),
        Ok(Some(limited(Limit::Any)))
    );
    assert_eq!(
        wanted(Transport::Et, "box_1.ts.net", Limit::Tailscale),
        Err(DestinationError::Character)
    );
    assert_eq!(
        wanted(Transport::Et, "", Limit::Tailscale),
        Err(DestinationError::Empty)
    );
    // Only No limit takes an empty field: no destination of its own.
    for empty in ["", "  "] {
        assert_eq!(
            wanted(Transport::Et, empty, Limit::Any),
            Ok(Some(own_address()))
        );
    }
    assert_eq!(
        wanted(Transport::Et, "box_1.lan", Limit::Any),
        Err(DestinationError::Character)
    );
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
    if cx.debug_bounds("host-et-limit-tailscale").is_some() {
        return Err("SSH shows an ET destination limit".into());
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

/// A settings file a build before the limit wrote for `host`: its
/// destination and nothing else.
fn save_before_the_limit(root: &Path, host: &str) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| format!("dir: {e}"))?;
    let entry =
        format!(r#"{{"version":1,"hosts":{{"{host}":{{"destination":"{TAILNET_NAME}"}}}}}}"#);
    std::fs::write(root.join(settings::FILE), entry).map_err(|e| format!("write: {e}"))
}

/// The limit buttons as drawn: Tailscale only, No limit.
fn limit_drawn(cx: &mut VisualTestContext) -> (bool, bool) {
    (
        cx.debug_bounds("host-et-limit-tailscale").is_some(),
        cx.debug_bounds("host-et-limit-any").is_some(),
    )
}

/// The row: a host saved before the limit existed opens on ET at Tailscale
/// only, with both limits drawn; a host without a setting that the owner
/// switches to ET starts at Tailscale only too. `run` names its directories,
/// apart from a concurrent run's.
fn starts_at_tailscale_only(cx: &mut TestAppContext, run: &str) -> Result<(), String> {
    seam::offer_on_this_thread();
    let root = container(&format!("limit-before-{run}"));
    save_before_the_limit(&root, HOST)?;
    let (view, sheet) = edit_sheet(cx, &root);
    let (chosen, limit) = view.update(sheet, |this, _| {
        let et = &this.shell.hosts_sheet.et;
        (et.chosen, et.limit)
    });
    if chosen != Transport::Et {
        return Err("a saved destination does not show ET".into());
    }
    if limit != Limit::Tailscale {
        return Err("a host saved before the limit shows No limit".into());
    }
    if limit_drawn(sheet) != (true, true) {
        return Err("the limit is not drawn".into());
    }
    let fresh = container(&format!("limit-new-{run}"));
    let (view, sheet) = edit_sheet(cx, &fresh);
    view.update(sheet, |this, cx| this.et_choose(Transport::Et, cx));
    sheet.run_until_parked();
    if view.update(sheet, |this, _| this.shell.hosts_sheet.et.limit) != Limit::Tailscale {
        return Err("a host switched to ET shows No limit".into());
    }
    if limit_drawn(sheet) != (true, true) {
        return Err("the limit is not drawn for ET".into());
    }
    Ok(())
}

#[gpui::test]
fn limit_et_starts_at_tailscale_only(cx: &mut TestAppContext) {
    assert_eq!(starts_at_tailscale_only(cx, "row"), Ok(()));
}

#[gpui::test]
fn limit_nc_no_limit_by_default_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::EtLimitByDefault, || {
            starts_at_tailscale_only(cx, "nc")
        }),
        Err("a host saved before the limit shows No limit".into())
    );
}

#[gpui::test]
fn limit_no_limit_alone_is_saved_and_ends_the_hosts_et_sessions(cx: &mut TestAppContext) {
    seam::offer_on_this_thread();
    let root = container("limit-save");
    assert_eq!(save_before_the_limit(&root, LIMIT_HOST), Ok(()));
    let (view, cx) = edit_sheet_of(cx, &root, LIMIT_HOST);
    // A running ET session of the host, which the change must end.
    let link = FakeLink::new(true);
    let held: Arc<dyn Link> = link.clone();
    let revisions = FakeRevisions::new((1, 1));
    registry::insert(
        GENERATION + 1,
        &held,
        Arc::new(Guard::new(LIMIT_HOST, (1, 1), revisions.reader())),
    );
    view.update(cx, |this, cx| {
        assert!(
            !this.et_can_save(&Ok(Some(tailnet_name()))),
            "no change yet"
        );
        this.et_limit(Limit::Any, cx);
        assert_eq!(this.shell.hosts_sheet.et.limit, Limit::Any);
        this.et_save(cx);
        assert!(
            this.shell.hosts_sheet.et.busy,
            "the limit alone started no write"
        );
    });
    cx.run_until_parked();
    assert_eq!(saved_of(&root, LIMIT_HOST), Ok(Some(limited(Limit::Any))));
    assert_eq!(link.kills(), 1, "the change ended the host's ET session");
    assert!(registry::carried(GENERATION + 1).is_none());

    // A new sheet reads No limit back; Tailscale only is saved the same way.
    view.update(cx, |this, cx| {
        this.hosts_close(cx);
        this.hosts_open_add(SheetMode::Edit, LIMIT_HOST, cx);
    });
    cx.run_until_parked();
    view.update(cx, |this, cx| {
        assert_eq!(this.shell.hosts_sheet.et.limit, Limit::Any);
        this.et_limit(Limit::Tailscale, cx);
        this.et_save(cx);
    });
    cx.run_until_parked();
    assert_eq!(saved_of(&root, LIMIT_HOST), Ok(Some(tailnet_name())));
}

/// The row: with the destination field empty, Tailscale only cannot be
/// saved, and No limit can: Save transport writes no destination, and a new
/// sheet reads it back as ET at No limit with the field empty.
fn empty_saves_under_no_limit(cx: &mut TestAppContext, host: &str) -> Result<(), String> {
    seam::offer_on_this_thread();
    let root = container(host);
    let (view, sheet) = edit_sheet_of(cx, &root, host);
    view.update(sheet, |this, cx| this.et_choose(Transport::Et, cx));
    sheet.run_until_parked();
    let started = view.update(sheet, |this, cx| {
        this.et_save(cx);
        this.shell.hosts_sheet.et.busy
    });
    sheet.run_until_parked();
    if started || root.join(settings::FILE).exists() {
        return Err("Tailscale only saved an empty destination".into());
    }
    let started = view.update(sheet, |this, cx| {
        this.et_limit(Limit::Any, cx);
        this.et_save(cx);
        this.shell.hosts_sheet.et.busy
    });
    if !started {
        return Err("No limit did not save an empty destination".into());
    }
    sheet.run_until_parked();
    if saved_of(&root, host)? != Some(own_address()) {
        return Err("the empty destination was not saved as such".into());
    }
    view.update(sheet, |this, cx| {
        this.hosts_close(cx);
        this.hosts_open_add(SheetMode::Edit, host, cx);
    });
    sheet.run_until_parked();
    let read = view.update(sheet, |this, cx| {
        let et = &this.shell.hosts_sheet.et;
        let text = et
            .field
            .as_ref()
            .map(|field| field.read(cx).text().to_owned());
        (et.chosen, et.limit, et.saved.clone(), text)
    });
    let expected = (
        Transport::Et,
        Limit::Any,
        Some(Some(own_address())),
        Some(String::new()),
    );
    if read != expected {
        return Err(format!("a new sheet read {read:?}"));
    }
    Ok(())
}

#[gpui::test]
fn optional_no_limit_saves_an_empty_destination_and_reads_it_back(cx: &mut TestAppContext) {
    assert_eq!(empty_saves_under_no_limit(cx, OPTIONAL_HOST), Ok(()));
}

#[gpui::test]
fn optional_nc_an_empty_destination_refused_fails_the_row(cx: &mut TestAppContext) {
    assert_eq!(
        mutants::with(Mutant::EtEmptyRefused, || {
            empty_saves_under_no_limit(cx, OPTIONAL_NC_HOST)
        }),
        Err("No limit did not save an empty destination".into())
    );
}

#[gpui::test]
fn optional_clearing_the_destination_is_saved_and_ends_the_hosts_et_sessions(
    cx: &mut TestAppContext,
) {
    seam::offer_on_this_thread();
    let root = container("optional-clear");
    assert_eq!(
        settings::change(&root, CLEAR_HOST, Some(limited(Limit::Any))).map_err(|e| e.to_string()),
        Ok(())
    );
    let (view, cx) = edit_sheet_of(cx, &root, CLEAR_HOST);
    // A running ET session of the host, which the change must end.
    let link = FakeLink::new(true);
    let held: Arc<dyn Link> = link.clone();
    let revisions = FakeRevisions::new((1, 1));
    registry::insert(
        GENERATION + 2,
        &held,
        Arc::new(Guard::new(CLEAR_HOST, (1, 1), revisions.reader())),
    );
    view.update(cx, |this, cx| {
        let Some(field) = this.shell.hosts_sheet.et.field.clone() else {
            panic!("no destination field");
        };
        assert_eq!(field.read(cx).text(), TAILNET_NAME);
        field.update(cx, |field, _| field.set_text(String::new()));
        this.et_save(cx);
        assert!(
            this.shell.hosts_sheet.et.busy,
            "clearing the destination started no write"
        );
    });
    cx.run_until_parked();
    assert_eq!(saved_of(&root, CLEAR_HOST), Ok(Some(own_address())));
    assert_eq!(link.kills(), 1, "the change ended the host's ET session");
    assert!(registry::carried(GENERATION + 2).is_none());
}
