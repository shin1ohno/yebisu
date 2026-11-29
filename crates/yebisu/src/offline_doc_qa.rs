//! Isolated Simulator fixture for offline document-space navigation.

pub(crate) fn allowed(
    simulator: bool,
    support: bool,
    core: bool,
    qa: bool,
    fixture: bool,
    terminal: bool,
    board: bool,
) -> bool {
    simulator && support && core && qa && fixture && terminal && board
}

pub(crate) fn host_index(host: &str) -> Option<usize> {
    match host {
        "qa-alpha" => Some(0),
        "qa-beta" => Some(1),
        _ => None,
    }
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn enabled() -> bool {
    allowed(
        true,
        true,
        std::env::var_os("YEBISU_CORE_QA").is_some(),
        crate::qa_ax::enabled(),
        std::env::var_os("YEBISU_CORE_OFFLINE_DOC_QA").is_some(),
        std::env::var_os("YEBISU_TERMINAL_QA").is_some(),
        std::env::var_os("YEBISU_BOARD_QA").is_some(),
    )
}

#[cfg(test)]
#[path = "offline_doc_qa_tests.rs"]
mod tests;

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
thread_local! { static OBSERVATION: std::cell::RefCell<serde_json::Value> = const { std::cell::RefCell::new(serde_json::Value::Null) }; }

pub(crate) fn projected_rows(
    hosts: &[crate::shell::sidebar::model::HostEntry],
    rows: &[crate::shell::sidebar_list::ListRow],
) -> serde_json::Value {
    use crate::shell::sidebar_list::ListRow;
    let hosts = hosts.iter().map(|host| serde_json::json!({"host":host.host,"kind":format!("{:?}",host.kind),"link":format!("{:?}",host.link),"generation":host.generation,"selected":host.selected})).collect::<Vec<_>>();
    let spaces = rows.iter().filter_map(|row| match row {
        ListRow::Space(row) => Some(serde_json::json!({"host":row.host,"kind":format!("{:?}",row.kind),"id":row.entry.id,"name":row.entry.name,"tabs":row.entry.tabs,"detail":row.entry.detail,"current":row.entry.current})),
        _ => None,
    }).collect::<Vec<_>>();
    serde_json::json!({"hosts":hosts,"spaces":spaces})
}

pub(crate) fn receipt_value(receipts: &[Vec<(String, Vec<u8>)>]) -> serde_json::Value {
    serde_json::json!(receipts)
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn observe(
    hosts: &[crate::shell::sidebar::model::HostEntry],
    rows: &[crate::shell::sidebar_list::ListRow],
) {
    let observation = projected_rows(hosts, rows);
    OBSERVATION.with_borrow_mut(|slot| *slot = observation);
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn state(view: &crate::app::Smoke) -> serde_json::Value {
    let observed = OBSERVATION.with_borrow(Clone::clone);
    let selected = view.terminal.core.as_ref().and_then(|core| {
        core.sessions(view.terminal.live.input_epoch)
            .into_iter()
            .find_map(|row| row.doc.and_then(|doc| doc.selected))
    });
    let pane = crate::board::snapshot(&view.terminal.live)
        .and_then(|snapshot| snapshot.focused_pane_id.clone());
    serde_json::json!({"rows":observed,"selected_host":view.terminal.reconnect.target,"selected_kind":format!("{:?}",view.terminal.herdr_kind()),"selected_document":selected,"surface_terminal":pane,"receipts":crate::core_mock::offline_qa_receipts()})
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn launch(view: &mut crate::app::Smoke, cx: &mut gpui::Context<crate::app::Smoke>) {
    use crate::shell::HerdrKind;
    view.setup.busy = false;
    view.setup.hosts = vec!["qa-alpha".into(), "qa-beta".into()];
    let beta_core =
        std::env::var("YEBISU_CORE_OFFLINE_DOC_BETA").is_ok_and(|value| value == "herdr2");
    let host = if beta_core { "qa-beta" } else { "qa-alpha" };
    view.select_host_kind(host, HerdrKind::Herdr2);
    view.connect_core(cx);
    if beta_core {
        cx.spawn(async |weak, cx| {
            for _ in 0..120 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let done = weak.update(cx, |this, cx| {
                    this.poll_terminal(cx);
                    if !this.terminal.live.connected || this.terminal.listed.rows.is_empty() {
                        return false;
                    }
                    this.select_host_kind("qa-alpha", HerdrKind::Herdr2);
                    this.connect_core(cx);
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        })
        .detach();
    }
}
