use super::*;
use crate::{
    core::Command,
    shell::shared_doc_rig::{Shared, block, tab},
};
use gpui::TestAppContext;
use serde_json::{Value, json};
use std::sync::{Mutex, PoisonError};

/// The hosts whose tests turn variables on, and those the Keychain was
/// asked about.
static ALLOWED: Mutex<Vec<String>> = Mutex::new(Vec::new());
static TOUCHED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn put(list: &Mutex<Vec<String>>, host: &str) {
    let mut list = list.lock().unwrap_or_else(PoisonError::into_inner);
    list.push(host.to_owned());
}

fn is_in(list: &Mutex<Vec<String>>, host: &str) -> bool {
    let list = list.lock().unwrap_or_else(PoisonError::into_inner);
    list.iter().any(|known| known == host)
}

fn allow(host: &str) {
    put(&ALLOWED, host);
}

pub(super) fn allowed(host: &str) -> bool {
    is_in(&ALLOWED, host)
}

pub(super) fn touch(host: &str) {
    put(&TOUCHED, host);
}

#[test]
fn an_edit_sets_and_removes_by_name() {
    let none = Variables::default();
    let some = none
        .edited("GIT_CONFIG_COUNT=1 API_TOKEN='s3 cr=et'")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(some.names(), ["API_TOKEN", "GIT_CONFIG_COUNT"]);
    assert_eq!(some.pairs()["API_TOKEN"], "s3 cr=et");
    assert!(
        !format!("{some:?}").contains("cr=et"),
        "a log shows names only"
    );
    let one = some.edited("GIT_CONFIG_COUNT=").map(|v| v.names());
    assert_eq!(one, Ok(vec!["API_TOKEN".to_owned()]));
    for wrong in ["TOKEN", "1A=x", "A-B=x", "=x", "A='x"] {
        assert!(some.edited(wrong).is_err(), "{wrong}");
    }
    assert!(
        none.edited(&format!("A={}", "x".repeat(MOST_BYTES)))
            .is_err()
    );
}

/// herdr-app #1309: every terminal yebisu starts on the host gets its
/// variables, apart from the command line, the labels and the saved layout.
#[gpui::test]
fn issue_1309_new_terminals_get_the_hosts_variables(cx: &mut TestAppContext) {
    let host = "variables-host";
    allow(host);
    let set = Variables::default().edited("GIT_CONFIG_COUNT=1 API_TOKEN=s3cret");
    save(host, &set.unwrap_or_else(|e| panic!("{e}"))).unwrap_or_else(|e| panic!("{e}"));
    let doc = json!({"spaces": [{"id": "sp1", "tabs": [tab("tb1", "row", vec![block("t1")])]}]});
    let (shared, cx) = Shared::open(cx, host, doc.clone(), &["t1"]);
    let start = |shared: &Shared, cx: &mut gpui::VisualTestContext| {
        let before = shared.host.doc().runs().len();
        let commands = [
            Command::NewTab,
            Command::SplitInDirection(false),
            Command::NewDocSpace(1),
        ];
        for (index, command) in commands.into_iter().enumerate() {
            shared.view.update(cx, |this, _| {
                let core = this.terminal.core.as_ref();
                let sent = core.map(|core| core.send(command));
                assert!(matches!(sent, Some(Ok(()))));
            });
            shared.until(cx, "terminal.run", |_| {
                shared.host.doc().runs().len() == before + index + 1
            });
        }
        shared.host.doc().runs().split_off(before)
    };
    for run in start(&shared, cx) {
        let wanted = json!({"GIT_CONFIG_COUNT": "1", "API_TOKEN": "s3cret"});
        assert_eq!(run["env"], wanted, "{run}");
        assert!(run.get("argv").is_none(), "{run}");
        assert!(!run["labels"].to_string().contains("s3cret"));
    }
    shared.until(cx, "the new space", |this| this.core_tabs().len() == 1);
    assert!(!shared.saved().contains("s3cret"), "{}", shared.saved());
    assert!(!shared.doc().to_string().contains("s3cret"));
    // An entry that cannot be read is said, and stops no terminal.
    damage(host);
    let runs = start(&shared, cx);
    assert!(runs.iter().all(|run| run.get("env").is_none()));
    shared.until(cx, "the notice", |this| {
        this.terminal
            .live
            .status
            .contains("without this host's variables")
    });
    // Another host's terminals have none.
    save(host, &Variables::default()).unwrap_or_else(|e| panic!("{e}"));
    let runs: Vec<Value> = start(&shared, cx);
    assert!(runs.iter().all(|run| run.get("env").is_none()));
}

/// The Edit host sheet keeps what is typed and shows the names alone.
#[gpui::test]
fn issue_1309_the_edit_sheet_keeps_a_hosts_variables(cx: &mut TestAppContext) {
    use crate::{app::Smoke, shell::add_host::SheetMode};
    let host = "dev@variables.home.local";
    allow(host);
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1376.), gpui::px(1032.)));
    view.update(cx, |this, cx| {
        this.setup.loaded = true;
        this.setup.hosts = vec![host.into()];
        this.shell.hosts_sheet.auto_opened = true;
        this.open_hosts(cx);
        this.hosts_open_add(SheetMode::Edit, host, cx);
    });
    cx.run_until_parked();
    let open = cx.debug_bounds("host-variables-open");
    let open = open.unwrap_or_else(|| panic!("no Variables in the sheet"));
    cx.simulate_click(open.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let mut enter = |line: &str| {
        view.update(cx, |this, cx| {
            this.env_type(line, cx);
            this.env_save(cx);
        });
        cx.run_until_parked();
        let shown = cx.debug_bounds("host-variables-kept").is_some();
        view.read_with(cx, |this, _| {
            let env = &this.shell.hosts_sheet.env;
            let names = env.saved.as_ref().map(Variables::names);
            (names.unwrap_or_default(), env.failure.is_some(), shown)
        })
    };
    let token = vec!["API_TOKEN".to_owned()];
    assert_eq!(enter("API_TOKEN=s3cret"), (token.clone(), false, true));
    let kept = || load(host).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(kept().pairs()["API_TOKEN"], "s3cret");
    assert_eq!(enter("API TOKEN"), (token, true, true), "refused whole");
    assert_eq!(kept().names(), ["API_TOKEN"]);
    assert_eq!(enter("API_TOKEN="), (Vec::new(), false, false));
    assert!(kept().names().is_empty());
}

/// The variables go with the host, and only with it: a delete that failed
/// keeps both, and one that would overtake a write of them waits.
#[gpui::test]
fn issue_1309_a_deleted_host_takes_its_variables_along(cx: &mut TestAppContext) {
    use crate::{app::Smoke, hosts::SavedHosts, setup::Reply, shell::add_host::SheetMode};
    let host = "dev@variables-gone.home.local";
    allow(host);
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1376.), gpui::px(1032.)));
    view.update(cx, |this, cx| {
        this.setup.loaded = true;
        this.setup.hosts = vec![host.into()];
        this.shell.hosts_sheet.auto_opened = true;
        this.open_hosts(cx);
        this.hosts_open_add(SheetMode::Edit, host, cx);
        this.shell.hosts_sheet.env.open = true;
    });
    cx.run_until_parked();
    let names = || load(host).unwrap_or_else(|e| panic!("{e}")).names();
    view.update(cx, |this, cx| {
        this.env_type("API_TOKEN=s3cret", cx);
        this.hosts_ask_delete(host, cx);
        this.env_save(cx);
        this.hosts_confirm_delete(cx);
        let asked = this.shell.hosts_sheet.delete.is_some();
        assert!(asked && !this.setup.busy, "the write goes first");
    });
    cx.run_until_parked();
    assert_eq!(names(), ["API_TOKEN"]);
    // Host tests have no store: this delete fails and the host stays.
    view.update(cx, |this, cx| this.hosts_confirm_delete(cx));
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(this.setup.status.contains("unavailable"));
        assert_eq!(this.setup.hosts, [host]);
    });
    assert_eq!(names(), ["API_TOKEN"]);
    let other = Ok(Reply::Deleted(SavedHosts::default(), "other".into()));
    forget_deleted(&other);
    assert_eq!(names(), ["API_TOKEN"]);
    let gone = Ok(Reply::Deleted(SavedHosts::default(), host.into()));
    forget_deleted(&gone);
    assert!(names().is_empty());
}

/// Until the owner accepts the Keychain service there is no way to save a
/// variable, and nothing looks for one: not a new terminal, not a delete.
#[gpui::test]
fn issue_1309_variables_are_off_and_the_keychain_is_left_alone(cx: &mut TestAppContext) {
    use crate::{hosts::SavedHosts, setup::Reply, shell::add_host::SheetMode};
    let host = "dev@variables-off.home.local";
    assert!(!offered(host));
    let doc = json!({"spaces": [{"id": "sp1", "tabs": [tab("tb1", "row", vec![block("t1")])]}]});
    let (shared, cx) = Shared::open(cx, host, doc, &["t1"]);
    for (index, command) in [
        Command::NewTab,
        Command::SplitInDirection(false),
        Command::NewDocSpace(1),
    ]
    .into_iter()
    .enumerate()
    {
        // As `start` above: past the check of the pane drawn now.
        shared.view.update(cx, |this, _| {
            let sent = this.terminal.core.as_ref().map(|core| core.send(command));
            assert!(matches!(sent, Some(Ok(()))));
        });
        shared.until(cx, "terminal.run", |_| {
            shared.host.doc().runs().len() == index + 1
        });
    }
    assert!(
        shared
            .host
            .doc()
            .runs()
            .iter()
            .all(|run| run.get("env").is_none())
    );
    cx.simulate_resize(gpui::size(gpui::px(1376.), gpui::px(1032.)));
    shared.view.update(cx, |this, cx| {
        this.setup.loaded = true;
        this.setup.hosts = vec![host.into()];
        this.open_hosts(cx);
        this.hosts_open_add(SheetMode::Edit, host, cx);
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("host-edit-delete").is_some(),
        "the sheet is open"
    );
    assert!(cx.debug_bounds("host-variables-open").is_none());
    let some = Variables::default().edited("API_TOKEN=s3cret");
    assert!(save(host, &some.unwrap_or_else(|e| panic!("{e}"))).is_err());
    forget_deleted(&Ok(Reply::Deleted(SavedHosts::default(), host.into())));
    assert!(!is_in(&TOUCHED, host), "the Keychain was asked");
}
