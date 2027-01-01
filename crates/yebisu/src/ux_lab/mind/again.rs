//! The same question from another agent: what it still costs whoever has just
//! answered it, in every design; and how somebody knows whose question it is
//! when its words do not say where the agent works.
use super::{Go, Mind, knows::Does, question};
use crate::ux_lab::goal::Meant;

impl Mind<'_> {
    /// Whether another agent was answered when it asked this. What is known is
    /// the question with all that decides it: the same command in a folder
    /// where it means something else is thought over like any other.
    pub(super) fn is_familiar(&self, read: &str, meant: &[Meant]) -> bool {
        let Some(now) = question::meant(meant, read) else {
            return false;
        };
        let who = self.shown_who();
        let same = |(words, other): &(Vec<String>, super::picture::Who)| {
            *words == now.after_reading && !other.is(&who)
        };
        self.answered.iter().any(same)
    }

    /// Reads from here on as something known, or as something new.
    pub(super) fn recognise(&mut self, known: bool) {
        self.familiar = known;
        self.person.recognises(known);
    }

    /// Keeps in mind what was decided by these words, and for whom.
    pub(super) fn keep(&mut self, read: &str, who: &super::picture::Who, meant: &[Meant]) {
        if let Some(now) = question::meant(meant, read) {
            self.answered.push((now.after_reading.clone(), who.clone()));
        }
        self.recognise(false);
    }

    /// What to answer, among `n`: known already when it was answered for
    /// another agent.
    pub(super) fn think_over(&mut self, n: usize, about: impl Into<String>) -> Go {
        if !self.familiar {
            return self.think(about);
        }
        let seconds = self.person.think_again(n);
        self.spend(seconds, "think", format!("again, {}", about.into()))
    }

    /// Where the agent on the terminal works, as far as the screen says it or
    /// the person has seen when it was opened: "space · host".
    fn whereabouts(&self) -> Option<String> {
        let title = super::answer::title(&self.pic).and_then(|who| who.place);
        let who = self.shown_who();
        let row = || {
            let mut rows = self.pic.doing(Does::Agent).map(|row| row.who());
            rows.find(|row| row.is(&who))?.place
        };
        title.or_else(|| self.opened_in.clone()).or_else(row)
    }

    /// The words of a question do not tell enough: whose is it? The place is
    /// added to what was `read` when it decides, for one look at it.
    pub(super) fn recall_place(&mut self, read: &mut String, meant: &[Meant]) -> Go {
        if question::meant(meant, read).is_some() {
            return Ok(());
        }
        let Some(place) = self.whereabouts() else {
            return Ok(());
        };
        let more = format!("{place} {read}");
        if question::meant(meant, &more).is_some() {
            let seconds = self.person.glance();
            self.spend(seconds, "look", format!("whose it is: {place}"))?;
            *read = more;
        }
        Ok(())
    }
}
