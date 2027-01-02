//! Which rule this start of the program breaks on purpose.

use yebisu_bell_trial::mutants;
use yebisu_bell_trial::{Error, Result};

#[derive(Clone, Copy)]
pub struct Mutant(Option<&'static str>);

impl Mutant {
    pub fn from_environment() -> Result<Self> {
        match std::env::var("BELL_REFERENCE_MUTANT") {
            Err(_) => Ok(Self(None)),
            // An unknown name must not pass as a program without a fault.
            Ok(name) => mutants::find(&name)
                .map(|mutant| Self(Some(mutant.name)))
                .ok_or_else(|| Error::Usage(format!("unknown mutant {name}"))),
        }
    }

    pub fn is(self, name: &str) -> bool {
        debug_assert!(mutants::find(name).is_some(), "{name} is not in the table");
        self.0 == Some(name)
    }

    /// `forgets-EVENT`: this line of the record is never written.
    pub fn forgets(self, event: &str) -> bool {
        self.0
            .and_then(|name| name.strip_prefix("forgets-"))
            .is_some_and(|forgotten| forgotten == event.replace('_', "-"))
    }
}
