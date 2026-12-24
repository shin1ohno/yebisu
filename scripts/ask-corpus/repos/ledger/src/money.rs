//! Yen amounts. Stored as whole yen; there are no fractions.

use crate::{Error, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Yen(pub i64);

impl Yen {
    pub fn parse(text: &str) -> Result<Self> {
        let clean: String = text.chars().filter(|c| *c != ',' && *c != '¥').collect();
        clean
            .trim()
            .parse::<i64>()
            .map(Yen)
            .map_err(|_| Error::Range(text.to_owned()))
    }

    pub fn add(self, other: Yen) -> Yen {
        Yen(self.0 + other.0)
    }

    /// Consumption tax included in a tax-inclusive price, rounded down.
    pub fn tax_included(self, percent: i64) -> Yen {
        Yen(self.0 * percent / (100 + percent))
    }
}

impl std::fmt::Display for Yen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let digits = self.0.abs().to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i) % 3 == 0 {
                out.push(',');
            }
            out.push(c);
        }
        write!(f, "{}¥{}", if self.0 < 0 { "-" } else { "" }, out)
    }
}
