//! The same question from another agent: what it still costs whoever has just
//! answered it, in every design; and how somebody knows whose question it is
//! when its words do not say where the agent works.
use super::{Go, Mind, answer::Decision, knows::Does, picture::Who, question};
use crate::ux_lab::goal::Meant;

impl Mind<'_> {
    /// Whether another agent than `who` was answered when it asked this. What is known is
    /// the question with all that decides it: the same command in a folder
    /// where it means something else is thought over like any other.
    pub(super) fn is_familiar(&self, read: &str, who: &Who, meant: &[Meant]) -> bool {
        let Some(now) = question::meant(meant, read) else {
            return false;
        };
        let same =
            |(words, other): &(Vec<String>, Who)| *words == now.after_reading && !other.is(who);
        self.answered.iter().any(same)
    }

    /// Reads from here on as something known, or as something new.
    pub(super) fn recognise(&mut self, known: bool) {
        self.familiar = known;
        self.person.recognises(known);
    }

    /// Keeps in mind what was decided by these words, and for whom.
    pub(super) fn keep(&mut self, read: &str, who: &Who, meant: &[Meant]) {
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
    /// added to what was `read` when it decides, for one look at it. Whoever
    /// does not know it, or takes the agent for another, answers mostly by the
    /// command alone, as with a card that leaves the folder out.
    pub(super) fn decide_by_place(
        &mut self,
        read: &mut String,
        options: &[&str],
        meant: &[Meant],
    ) -> Go<Decision> {
        let half = question::half_read(meant, read);
        if !half.iter().any(|m| m.by_place) {
            return Ok(Decision::Unclear);
        }
        let seconds = self.person.glance();
        let place = self.whereabouts().unwrap_or_default();
        self.spend(seconds, "look", format!("whose it is: {place}"))?;
        let more = format!("{place} {read}");
        if question::meant(meant, &more).is_none() {
            return Ok(self.decide_by_less(read, options, meant));
        }
        *read = more;
        self.recognise(self.is_familiar(read, &self.shown_who(), meant));
        Ok(self.decide(read, options.iter().copied(), meant))
    }
}
