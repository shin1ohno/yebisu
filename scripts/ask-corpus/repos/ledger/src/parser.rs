use crate::{money::Yen, Error, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub date: String,
    pub payee: String,
    pub category: String,
    pub amount: Yen,
    pub memo: Option<String>,
}

pub fn parse_csv(text: &str) -> Result<Vec<Entry>> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        let cells = split(line);
        if cells.len() < 4 {
            return Err(Error::Parse {
                line: i + 1,
                reason: format!("expected 4 cells, found {}", cells.len()),
            });
        }
        out.push(Entry {
            date: cells[0].clone(),
            payee: cells[1].clone(),
            category: cells[2].clone(),
            amount: Yen::parse(&cells[3])?,
            memo: cells.get(4).filter(|m| !m.is_empty()).cloned(),
        });
    }
    Ok(out)
}

fn split(line: &str) -> Vec<String> {
    let mut cells = vec![String::new()];
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => cells.push(String::new()),
            c => {
                if let Some(last) = cells.last_mut() {
                    last.push(c);
                }
            }
        }
    }
    cells
}
