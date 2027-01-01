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
        if let Err(wrong) = holds(&mut views[pane], id, first, printed(pane)) {
            return Ok(Err(format!("filled: {wrong}")));
        }
    }
    drop(views);
    let backend = connect(&host)?;
    for (pane, id) in ids.iter().enumerate() {
        let mut view = View::attach(&backend, id, cols)?;
        view.settle(id, printed(pane) - 1);
        let first = printed(pane) - REPLAYED - u64::from(ROWS);
        if let Err(wrong) = holds(&mut view, id, first, printed(pane)) {
            return Ok(Err(format!("after the return: {wrong}")));
        }
        if host.history().attaches(id).len() != 2 {
            return Ok(Err(format!("pane {id} was not attached twice")));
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
    assert!(
        wrong.is_empty(),
        "scroll/run.9 scroll/run.13\n{}",
        wrong.join("\n")
    );
}
