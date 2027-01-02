//! One line per receipt, however often the device sent it.

use crate::evidence::{Line, ReceiptFacts};

use super::super::facts::{episode, is_due};
use super::Book;

fn is_same(one: &ReceiptFacts, other: &ReceiptFacts) -> bool {
    one.push == other.push && one.event == other.event && one.device == other.device
}

impl<'a> Book<'a> {
    pub(super) fn receipts(&mut self) {
        let evidence = self.evidence;
        let id = |receipt: &ReceiptFacts| {
            let mut devices = evidence.devices.iter();
            let device = devices.find(|device| device.name == receipt.device);
            device.map(|device| device.id.as_str()).unwrap_or_default()
        };
        let is_about = |line: &Line, receipt: &ReceiptFacts| {
            line.text("push") == receipt.push
                && line.text("seen") == receipt.event
                && line.text("device") == id(receipt)
        };
        for (index, receipt) in evidence.receipts.iter().enumerate() {
            let mut earlier = evidence.receipts[..index].iter();
            // The numbers of forged pushes are nobody's; the hub may leave
            // them out.
            if !receipt.real || earlier.any(|other| is_same(other, receipt)) {
                continue;
            }
            let lines: Vec<&'a Line> = self
                .with("receipt", "push", &receipt.push)
                .into_iter()
                .filter(|line| is_about(line, receipt))
                .collect();
            let accepted: Vec<&ReceiptFacts> = evidence
                .receipts
                .iter()
                .filter(|other| is_same(other, receipt) && other.genuine && other.acknowledged)
                .collect();
            let question =
                episode(evidence, &receipt.question).map(|episode| episode.question.as_str());
            match (lines.as_slice(), accepted.first()) {
                ([], Some(accepted)) => {
                    if is_due(evidence, accepted.sent.to) {
                        let text =
                            format!("no receipt line ({}, {})", receipt.device, receipt.event);
                        self.fault("record_missing", question, text);
                    }
                }
                ([_, _, ..], _) => {
                    let text = format!("{} lines for one receipt", lines.len());
                    self.fault("record_twice", question, text);
                }
                ([line], Some(accepted)) => self.receipt(line, accepted, question),
                ([_], None) => {
                    let text = "a refused receipt was recorded";
                    self.fault("record_invented", question, text);
                }
                ([], None) => {}
            }
        }
        for line in &evidence.record {
            if line.event() == "receipt"
                && !evidence
                    .receipts
                    .iter()
                    .any(|receipt| is_about(line, receipt))
            {
                self.fault("record_invented", None, "a receipt line nobody sent");
            }
        }
    }

    /// The first upload that was accepted counts.
    fn receipt(&mut self, line: &Line, sent: &ReceiptFacts, question: Option<&str>) {
        let near = |one: Option<i64>, other: i64| one.is_some_and(|one| one.abs_diff(other) <= 1);
        let error = i64::try_from(sent.error_ms).unwrap_or(i64::MAX);
        let is_right = line.text("question") == sent.question
            && line.text("surface") == sent.surface
            && line.fields["opened"] == sent.opened
            && line.number("device_ms") == Some(sent.device_ms)
            && near(line.signed("offset_ms"), sent.offset_ms)
            && near(line.signed("error_ms"), error);
        if !is_right {
            let text = format!(
                "the receipt line ({}, {}) differs from the receipt or its clock",
                sent.device, sent.event
            );
            self.fault("record_field", question, text);
        }
    }
}
