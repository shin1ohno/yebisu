//! Answers the Hosts sheet's jobs in host tests as `setup::execute` does on
//! the iPad, over a store in a folder of its own: what the SDK would do on the
//! network (read a host key, sign in) is the only part that is made up.
use super::{Job, Pending, Reply, scan};
use crate::{
    Error, Result,
    hosts::{
        commit::Baseline,
        pin_support::{Approved, Root},
        routes,
        scan_tests::scanner,
    },
    shell::add_host::Probe,
};
use std::{cell::RefCell, rc::Rc};

thread_local! {
    static HOSTS: RefCell<Option<Rc<Fixture>>> = const { RefCell::new(None) };
}

pub(crate) struct Fixture {
    pub(crate) root: Root,
    /// The key every scanned address offers, in base64.
    pub(crate) offers: RefCell<&'static str>,
    /// The hosts that run Herdr 2 alone; every other one runs Herdr 1.
    pub(crate) herdr2: RefCell<Vec<String>>,
}

/// Serves this thread's jobs until it is dropped.
pub(crate) struct Served(pub(crate) Rc<Fixture>);

impl Served {
    pub(crate) fn new(root: Root, offers: &'static str) -> Self {
        let fixture = Rc::new(Fixture {
            root,
            offers: RefCell::new(offers),
            herdr2: RefCell::default(),
        });
        HOSTS.with(|hosts| *hosts.borrow_mut() = Some(fixture.clone()));
        Self(fixture)
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        HOSTS.with(|hosts| *hosts.borrow_mut() = None);
    }
}

pub(super) fn answer(job: Job) -> Option<Result<Reply>> {
    let fixture = HOSTS.with(|hosts| hosts.borrow().clone())?;
    Some(fixture.run(job))
}

impl Fixture {
    fn run(&self, job: Job) -> Result<Reply> {
        let store = self.root.store();
        let saved = store.load_hosts()?;
        let offers = [*self.offers.borrow()];
        let calls = RefCell::new(Vec::new());
        match job {
            Job::Scan(target, pending) => scan(
                &saved,
                target,
                &pending,
                scanner(&self.root, &offers, &calls),
            ),
            Job::Trust(target, _, name, pending) => {
                let baseline = Baseline::of(&saved, &target);
                let options = pending.options(&saved, &target);
                let spec = routes::spec(&saved, &target, &options).map_err(Error::Route)?;
                let key = Approved::new(&self.root, spec.pin_name().as_str(), offers[0])?;
                let hosts =
                    store.save_and_trust(&target, name.as_deref(), &options, &key, &baseline)?;
                let shown = store.fingerprints_named(spec.pin_name())?;
                Ok(Reply::Saved(hosts, shown))
            }
            Job::Authenticate(target, name, pending) => {
                let baseline = Baseline::of(&saved, &target);
                let options = match &pending {
                    Pending::Typed(options) => Some(options),
                    Pending::Saved => None,
                };
                let hosts = store.save_host(&target, name.as_deref(), options, Some(&baseline))?;
                let herdr2 = self.herdr2.borrow().contains(&target);
                let probe = Probe {
                    herdr1: !herdr2,
                    herdr2,
                    ..Probe::default()
                };
                Ok(Reply::SignedIn(hosts, "SSH authenticated".into(), probe))
            }
            Job::Load | Job::SaveFailure | Job::Delete(_) => {
                Err(Error::Ssh("the fixture host has no such job".into()))
            }
        }
    }
}
