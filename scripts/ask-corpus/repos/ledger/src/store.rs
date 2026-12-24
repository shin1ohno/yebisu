use std::path::Path;

use rusqlite::{params, Connection};

use crate::{money::Yen, parser::Entry, Result};

pub struct Store {
    db: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
        Ok(Self { db })
    }

    pub fn insert(&mut self, entries: &[Entry]) -> Result<usize> {
        let tx = self.db.transaction()?;
        for e in entries {
            tx.execute(
                "INSERT INTO entries (date, payee, category, amount, memo) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![e.date, e.payee, e.category, e.amount.0, e.memo],
            )?;
        }
        tx.commit()?;
        Ok(entries.len())
    }

    pub fn load(&self, prefix: &str) -> Result<Vec<Entry>> {
        let mut query = self.db.prepare(
            "SELECT date, payee, category, amount, memo FROM entries WHERE date LIKE ?1 || '%' ORDER BY date",
        )?;
        let rows = query.query_map([prefix], |r| {
            Ok(Entry {
                date: r.get(0)?,
                payee: r.get(1)?,
                category: r.get(2)?,
                amount: Yen(r.get(3)?),
                memo: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
