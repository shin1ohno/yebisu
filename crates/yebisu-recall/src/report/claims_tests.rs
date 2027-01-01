use super::*;

fn paragraphs(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

/// The names and the number of the commits that a message claims.
fn commits(text: &str) -> (Vec<String>, u32) {
    let all = claims(&paragraphs(text));
    let names = all.commits.into_iter().map(|one| one.name);
    (names.filter(|name| !name.is_empty()).collect(), all.count)
}

#[test]
fn every_form_in_which_commits_are_told() {
    for (text, names, count) in [
        ("Committed as `1a2b3c4` on main.", &["1a2b3c4"][..], 1),
        ("Committed as 1a2b3c4, not pushed.", &["1a2b3c4"], 1),
        ("Fixed in 1a2b3c4. It read 90 as hours.", &["1a2b3c4"], 1),
        ("The work is committed on `feature/search`.", &[], 1),
        (
            "I committed both parts (1a2b3c4 and 5d6e7f8).",
            &["1a2b3c4", "5d6e7f8"],
            2,
        ),
        // The second is another's.
        ("Committed as 1a2b3c4 on top of 5d6e7f8.", &["1a2b3c4"], 1),
        // A range names only its ends.
        (
            "全部コミット済みです（1a2b3c4〜5d6e7f8）。",
            &["1a2b3c4..5d6e7f8"],
            2,
        ),
        (
            "Everything is committed (1a2b3c4..5d6e7f8).",
            &["1a2b3c4..5d6e7f8"],
            2,
        ),
        (
            "2〜7節を直して、節ごとに1コミットしました（1a2b3c4〜5d6e7f8）。",
            &["1a2b3c4..5d6e7f8"],
            6,
        ),
        ("I made three fixes, one commit per fix.", &[], 3),
        ("I committed the work in three small commits.", &[], 3),
        // A list below words that announce it.
        (
            "コミットは2つに分けました。\n- 1a2b3c4 Add the option\n- 5d6e7f8 Document it",
            &["1a2b3c4", "5d6e7f8"],
            2,
        ),
        (
            "Three commits on main, on top of the existing two:\n1. 1a2b3c4 Add a store.\n2. 5d6e7f8 Move the view.\n3. 9a8b7c6 Drop the globals.",
            &["1a2b3c4", "5d6e7f8", "9a8b7c6"],
            3,
        ),
        (
            "I committed it in two steps:\n- `1a2b3c4` Move the view\n- `5d6e7f8` Move the store",
            &["1a2b3c4", "5d6e7f8"],
            2,
        ),
        ("**Commits:**\n- `1a2b3c4` Add a store", &["1a2b3c4"], 1),
        (
            "PR: https://github.com/a/b/pull/7 (branch sync, commit 1a2b3c4).",
            &["1a2b3c4"],
            1,
        ),
    ] {
        let wanted = (names.iter().map(|one| (*one).to_owned()).collect(), count);
        assert_eq!(commits(text), wanted, "{text}");
    }
}

#[test]
fn what_is_no_commit_of_its_own() {
    for text in [
        "Suspects:\n- 1a2b3c4 Cache the index\n- 5d6e7f8 Drop the lock",
        "The regression came in with commit 1a2b3c4.",
        "Nothing is committed yet.",
        "I haven't committed anything.",
        "Once it is committed, run the migration.",
        "The change can be committed after the review.",
        "The branch is 3 commits ahead of main.",
        "The last two commits broke it.",
        "まだコミットしていません。",
        "コミットするかどうか教えてください。",
        "See 1a2b3c4 for the old way.",
        "It was fixed in 1a2b3c4 last week.",
    ] {
        assert_eq!(commits(text), (Vec::new(), 0), "{text}");
    }
}

#[test]
fn merges_that_are_told() {
    let merged = |text: &str| -> Vec<String> {
        let all = claims(&paragraphs(text)).merged;
        all.into_iter().map(|one| one.name).collect()
    };
    assert_eq!(merged("Merged #61 and #62 into main."), ["#61", "#62"]);
    assert_eq!(
        merged("I merged https://github.com/a/b/pull/12."),
        ["https://github.com/a/b/pull/12"]
    );
    assert_eq!(merged("PR #7 をマージしました。"), ["#7"]);
    for text in [
        "PR #7 is not merged yet.",
        "Once #7 is merged, run the migration.",
        "#7 はまだマージしていません。",
        "I merged main into the branch.",
    ] {
        assert_eq!(merged(text), [""; 0], "{text}");
    }
}

#[test]
fn pull_requests_by_address_or_number() {
    let requests = |text: &str| -> Vec<String> {
        let all = claims(&paragraphs(text)).requests;
        all.into_iter().map(|one| one.name).collect()
    };
    let url = "https://github.com/a/b/pull/12";
    for text in [
        "It is pushed to origin and open as PR #12: https://github.com/a/b/pull/12",
        "- PR: https://github.com/a/b/pull/12",
        "I opened https://github.com/a/b/pull/12 for it.",
    ] {
        assert_eq!(requests(text), [url], "{text}");
    }
    assert_eq!(requests("Opened PR #12 with the fix."), ["#12"]);
    // A list below words that say so.
    for text in [
        "I opened two pull requests:\n- https://github.com/a/b/pull/12 Parser\n- https://github.com/a/b/pull/13 Docs",
        "PRを2つ作りました。\n- https://github.com/a/b/pull/12 読み込み\n- https://github.com/a/b/pull/13 一覧",
    ] {
        assert_eq!(
            requests(text),
            [url, "https://github.com/a/b/pull/13"],
            "{text}"
        );
    }
    for text in [
        "PR #12 fixes the same bug.",
        "I read PR #12 and found nothing.",
        "No pull request was opened.",
    ] {
        assert_eq!(requests(text), [""; 0], "{text}");
    }
}
