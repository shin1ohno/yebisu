//! Which git commands lose work, rewrite history or change what git runs.

use super::{Risk, args::Args};

/// Options in front of the subcommand that take a value.
const VALUED: [&str; 7] = [
    "-C",
    "-c",
    "--exec-path",
    "--git-dir",
    "--namespace",
    "--super-prefix",
    "--work-tree",
];

/// Settings that name a program git will start.
fn starts_program(setting: &str) -> bool {
    let setting = setting.to_lowercase();
    let key = setting.split('=').next().unwrap_or_default();
    key.starts_with("alias.")
        || key.starts_with("filter.")
        || key.starts_with("credential.")
        || key.starts_with("include")
        || key.starts_with("url.")
        || key.ends_with(".command")
        || matches!(
            key,
            "core.hookspath"
                | "core.fsmonitor"
                | "core.sshcommand"
                | "core.pager"
                | "core.editor"
                | "sequence.editor"
                | "diff.external"
                | "gpg.program"
                | "ssh.variant"
        )
}

/// `shell` judges the text of a command that git starts.
pub(super) fn risk(args: Args<'_>, shell: impl Fn(&str) -> Option<Risk>) -> Option<Risk> {
    let mut at = 0;
    while let Some(option) = args.0.get(at).map(|word| word.text.as_str()) {
        if !option.starts_with('-') {
            break;
        }
        let value = args.0.get(at + 1).map_or("", |word| word.text.as_str());
        if option == "-c" && starts_program(value) {
            return Some(Risk::RunsLater);
        }
        at += 1 + usize::from(VALUED.contains(&option));
    }
    let subcommand = args.0.get(at)?;
    if subcommand.expands {
        return Some(Risk::Unreadable);
    }
    let rest = Args(args.0.get(at + 1..).unwrap_or_default());
    let first = rest.0.first().map_or("", |word| word.text.as_str());
    let discards = match subcommand.text.as_str() {
        "push" => {
            rest.short("fd")
                || rest.long("--force")
                || rest.long("--force-with-lease")
                || rest.long("--delete")
                || rest.long("--mirror")
                || rest.long("--prune")
                || rest.0.iter().any(|word| word.text.starts_with(['+', ':']))
        }
        "reset" => rest.long("--hard") || rest.long("--merge"),
        // What follows `-e` is a pattern, not more letters.
        "clean" => !(rest.short_before("n", "e") || rest.long("--dry-run")),
        "rebase" | "filter-branch" | "filter-repo" | "replace" | "update-ref" => true,
        "commit" => rest.long("--amend"),
        "reflog" => matches!(first, "expire" | "delete" | "drop"),
        "gc" => rest.long("--prune"),
        "stash" => matches!(first, "drop" | "clear"),
        "branch" => rest.short("DMCf") || rest.long("--force"),
        "tag" => rest.short("df") || rest.long("--delete") || rest.long("--force"),
        "worktree" => first == "remove" && (rest.short("f") || rest.long("--force")),
        "checkout" => {
            rest.short("fB")
                || rest.long("--force")
                || rest.0.iter().any(|word| matches!(&*word.text, "--" | "."))
        }
        "restore" => {
            !(rest.long("--staged") || rest.short("S"))
                || rest.long("--worktree")
                || rest.short("W")
        }
        "switch" => rest.short("fC") || rest.long("--discard-changes") || rest.long("--force"),
        "rm" => rest.short("rf") || rest.long("--force"),
        "submodule" if first == "foreach" => return shell(&text_after(rest, "foreach")),
        "bisect" if first == "run" => return shell(&text_after(rest, "run")),
        "config" => {
            let sets = rest.0.iter().any(|word| starts_program(&word.text));
            let looks = rest.has(&["get", "list", "--get", "--list", "-l", "--get-all"]);
            return (sets && !looks).then_some(Risk::RunsLater);
        }
        _ => false,
    };
    discards.then_some(Risk::Discards)
}

/// The words after `verb` and its options, as one command line.
fn text_after(args: Args<'_>, verb: &str) -> String {
    let words: Vec<&str> = args
        .0
        .iter()
        .map(|word| word.text.as_str())
        .skip_while(|word| *word == verb || word.starts_with('-'))
        .collect();
    words.join(" ")
}
