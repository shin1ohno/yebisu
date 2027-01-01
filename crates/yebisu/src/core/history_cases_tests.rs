//! The five cases of the history run that are not measured on the iPad
//! (docs/scrollback.md, "Ship gate"): one, two and four panes at 120 columns,
//! one and two at 200. Each begins with a host, a connection and views of its
//! own, so no row of another case can stand for one of its rows.
use super::*;

const CASES: [(usize, u16); 5] = [(1, 120), (2, 120), (4, 120), (1, 200), (2, 200)];
const KEPT: u64 = 50_000;
const REPLAYED: u64 = 10_000;

/// Every row of pane `id` from `first` on, and nothing else.
fn holds(view: &mut View, id: &str, first: u64, printed: u64) -> Result<(), String> {
    let held = view.held();
    let wanted = markers(id, first..printed);
    if held == wanted {
        return Ok(());
    }
    let wrong = held.iter().zip(&wanted).position(|(held, row)| held != row);
    Err(format!(
        "pane {id} holds {} rows for {}, the first wrong one is {wrong:?}",
        held.len(),
        wanted.len()
    ))
}

/// The history has `KEPT` rows, and the screens at twenty places between its
/// top and the live end show the rows that belong there. Reading every row of
/// ten panes takes minutes.
fn keeps_all(view: &mut View, id: &str, first: u64) -> Result<(), String> {
    let history = view.history();
    if history as u64 != KEPT {
        return Err(format!("pane {id} keeps {history} rows"));
    }
    view.scroll(ClientMouseKind::ScrollUp, u16::MAX);
    loop {
        let (offset, held) = (view.offset(), view.visible());
        let top = first + (history - offset) as u64;
        if held != markers(id, top..top + u64::from(ROWS)) {
            return Err(format!("pane {id} shows {:?} at row {top}", held.first()));
        }
        if offset == 0 {
            return Ok(());
        }
        let step = u16::try_from(offset.min(history / 20)).unwrap_or(u16::MAX);
        view.scroll(ClientMouseKind::ScrollDown, step);
    }
}

/// All panes of a tab are attached at once and filled past their limit; then
/// the tab is left and comes back on a new connection.
fn case(panes: usize, cols: u16) -> crate::Result<Result<(), String>> {
    let host = host();
    let ids: Vec<String> = (1..=panes).map(|pane| format!("t{pane}")).collect();
    host.set_live(&ids.iter().map(String::as_str).collect::<Vec<_>>());
    let backend = connect(&host)?;
    let mut views = Vec::new();
    for id in &ids {
        views.push(View::attach(&backend, id, cols)?);
        let begun = (
            host.history().attaches(id).len(),
            views.last().map(View::history),
        );
        if begun != (1, Some(0)) {
            return Ok(Err(format!(
                "scroll/run.13: pane {id} begins with {begun:?}"
            )));
        }
    }
    // Another length for each pane, so that a row of one is none of another.
    let printed = |pane: usize| KEPT + u64::from(ROWS) + 100 * (pane as u64 + 1);
    let batches = 13;
    for batch in 0..batches {
        for (pane, id) in ids.iter().enumerate() {
            let (from, to) = (
                printed(pane) * batch / batches,
                printed(pane) * (batch + 1) / batches,
            );
            host.history().print(id, to - from);
            views[pane].settle(id, to - 1);
        }
    }
    for (pane, id) in ids.iter().enumerate() {
        let first = printed(pane) - KEPT - u64::from(ROWS);
        if let Err(wrong) = keeps_all(&mut views[pane], id, first) {
            return Ok(Err(format!("scroll/run.9, filled: {wrong}")));
        }
    }
    drop(views);
    let backend = connect(&host)?;
    for (pane, id) in ids.iter().enumerate() {
        let mut view = View::attach(&backend, id, cols)?;
        view.settle(id, printed(pane) - 1);
        let first = printed(pane) - REPLAYED - u64::from(ROWS);
        if let Err(wrong) = holds(&mut view, id, first, printed(pane)) {
            return Ok(Err(format!("scroll/run.9, after the return: {wrong}")));
        }
        if host.history().attaches(id).len() != 2 {
            return Ok(Err(format!(
                "scroll/run.13: pane {id} was not attached twice"
            )));
        }
    }
    Ok(Ok(()))
}

#[test]
fn the_five_lighter_cases_keep_every_pane_its_rows() {
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let runs = CASES.map(|(panes, cols)| {
            let run = scope.spawn(move || case(panes, cols).map_err(|e| e.to_string()));
            (panes, cols, run)
        });
        runs.into_iter()
            .filter_map(|(panes, cols, run)| {
                let wrong = match run.join() {
                    Ok(Ok(Ok(()))) => return None,
                    Ok(Ok(Err(wrong)) | Err(wrong)) => wrong,
                    Err(_) => "panicked".into(),
                };
                Some(format!("{panes} panes, {cols} columns: {wrong}"))
            })
            .collect()
    });
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}
