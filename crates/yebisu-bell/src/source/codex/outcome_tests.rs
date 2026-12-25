#![allow(clippy::unwrap_used)]

use super::*;
use serde_json::json;

const APPLIED: Option<HandOver> = Some(HandOver::Applied);
const LOST: Option<HandOver> = Some(HandOver::Lost);

fn wanted(params: Value, result: Value) -> Wanted {
    Wanted::of(Call::of(&params), &result).unwrap()
}

#[test]
fn only_what_agrees_with_an_answer_shows_that_it_was_taken() {
    let accept = json!({ "decision": "accept" });
    let decline = json!({ "decision": "decline" });
    let allowed = wanted(json!({ "kind": "command" }), accept.clone());
    let refused = wanted(json!({ "kind": null }), decline.clone());
    assert_eq!(allowed.judge(End::Ran), APPLIED);
    assert_eq!(allowed.judge(End::Declined), LOST);
    assert_eq!(allowed.after_quiet(), APPLIED);
    assert_eq!(refused.judge(End::Declined), APPLIED);
    assert_eq!(refused.judge(End::Ran), LOST);
    // Somebody allowed it at the terminal and it runs, or Codex is slow.
    assert_eq!(refused.after_quiet(), None);

    // A first run in the sandbox has failed; how that is told is not known.
    let again = json!({ "kind": "command", "approvalId": "sandbox-retry:x" });
    let refused = wanted(again.clone(), decline.clone());
    assert_eq!(refused.judge(End::Declined), APPLIED);
    assert_eq!(refused.judge(End::Ran), None);
    assert_eq!(wanted(again, accept.clone()).judge(End::Ran), APPLIED);

    for within in [
        json!({ "networkApprovalContext": { "host": "example.com" } }),
        json!({ "kind": "stdin" }),
        json!({ "kind": 7, "approvalId": "x" }),
    ] {
        for decision in [&accept, &decline] {
            let hidden = wanted(within.clone(), decision.clone());
            // `kind` that is no word counts as none, but then it is `Again`.
            if within["kind"] == 7 {
                continue;
            }
            assert_eq!(hidden.judge(End::Ran), None);
            assert_eq!(hidden.judge(End::Declined), None);
            assert_eq!(hidden.after_quiet(), Some(HandOver::Unknown));
        }
    }
}

#[test]
fn an_answer_in_words_is_shown_by_the_file_alone() {
    let said = json!({ "answers": { "db": { "answers": ["A"] } } });
    let wanted = wanted(json!({}), said.clone());
    assert_eq!(wanted, Wanted::Said(said));
    for end in [End::Ran, End::Declined] {
        assert_eq!(wanted.judge(end), None);
    }
    assert_eq!(wanted.after_quiet(), None);
}

/// These would allow more than was asked, or stop the agent.
#[test]
fn a_result_that_this_program_never_gives_is_not_sent() {
    for result in [
        json!({ "decision": "acceptForSession" }),
        json!({ "decision": "cancel" }),
        json!({ "decision": { "acceptWithExecpolicyAmendment": {} } }),
        json!({ "answers": [] }),
        json!({}),
        json!(null),
    ] {
        assert_eq!(Wanted::of(Call::Whole, &result), None, "{result}");
    }
}
