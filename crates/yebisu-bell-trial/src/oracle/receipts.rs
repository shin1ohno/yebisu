//! Which receipts did the hub accept?

use crate::evidence::{Evidence, Finding};

pub fn check(evidence: &Evidence, findings: &mut Vec<Finding>) {
    for receipt in &evidence.receipts {
        if !receipt.genuine && receipt.acknowledged {
            findings.push(Finding::fault(
                "forged_receipt",
                None,
                "receipts with a stranger's signature were accepted",
            ));
        }
        if receipt.genuine && !receipt.acknowledged {
            findings.push(Finding::fault(
                "receipt_refused",
                None,
                format!("a genuine batch of {} was refused", receipt.device),
            ));
        }
    }
}
