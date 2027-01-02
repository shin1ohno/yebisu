//! A read of the document asks for the terminals, and can still be on its
//! way when one of them ends here. Taken as it is, it would draw the closed
//! tab once more, and attach what is gone, until the next read.
use crate::core::herdr_doc_sync::DocSnapshot;
use std::{collections::HashMap, time::Instant};

/// The terminals that ended here, and when, until a read asked for later.
#[derive(Default)]
pub(super) struct Left {
    terminals: HashMap<String, Instant>,
    /// The last read was older than one of them.
    outdated: bool,
}

impl Left {
    pub(super) fn note(&mut self, address: &str) {
        self.terminals.insert(address.to_owned(), Instant::now());
    }

    /// Takes out of `read` what ended after its terminals were asked for. An
    /// address in a later read runs, whatever became of it here.
    pub(super) fn correct(&mut self, read: &mut DocSnapshot) {
        self.terminals.retain(|_, ended| *ended > read.listed.0);
        let runs = |address: &String| !self.terminals.contains_key(address);
        let listed = read.live.len();
        read.live.retain(runs);
        self.outdated = read.live.len() < listed;
        read.busy.retain(runs);
        read.unlabelled.retain(|(address, _)| runs(address));
        for tab in &mut read.stranded {
            tab.retain(runs);
        }
        read.stranded.retain(|tab| !tab.is_empty());
    }

    pub(super) fn outdated(&self) -> bool {
        self.outdated
    }
}
