use std::collections::BTreeMap;

use crate::{money::Yen, parser::Entry};

#[derive(Debug, Default)]
pub struct Month {
    pub total: Yen,
    pub by_category: BTreeMap<String, Yen>,
    pub with_memo: usize,
}

pub fn month(entries: &[Entry], prefix: &str) -> Month {
    let mut out = Month::default();
    for e in entries.iter().filter(|e| e.date.starts_with(prefix)) {
        out.total = out.total.add(e.amount);
        let slot = out.by_category.entry(e.category.clone()).or_default();
        *slot = slot.add(e.amount);
        if e.memo.is_some() {
            out.with_memo += 1;
        }
    }
    out
}

pub fn render(month: &Month) -> String {
    let mut out = format!("合計 {}\n", month.total);
    for (name, amount) in &month.by_category {
        out.push_str(&format!("  {name}\t{amount}\n"));
    }
    out.push_str(&format!("メモ付き {} 件\n", month.with_memo));
    out
}
