//! Commands that destroy, publish or run what nobody read. A card marks them
//! in words, so that a quick look is enough to look twice.
//!
//! The list errs on the side of marking: a mark too many costs a second look,
//! a mark too few costs the data. No mark never means that a command is safe.

/// What a command may do that cannot be taken back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Risk {
    /// Something others see or run.
    Publishes,
    /// A running system.
    Deploys,
    /// Fetched and run unseen.
    RunsDownload,
    /// The history or the work of a repository.
    Rewrites,
    /// Files or data.
    Deletes,
}
use Risk::{Deletes, Deploys, Publishes, Rewrites, RunsDownload};

impl Risk {
    pub(crate) fn words(self) -> &'static str {
        match self {
            Publishes => "PUBLISHES",
            Deploys => "DEPLOYS",
            RunsDownload => "RUNS A DOWNLOAD",
            Rewrites => "REWRITES HISTORY",
            Deletes => "DELETES",
        }
    }
}

/// A program and words that follow it, in this order; `|` parts alternatives.
/// `-f` also stands in a group such as `-xfd`; `=` at the end of a word is
/// any value; a word without a dash must be the whole word.
#[rustfmt::skip]
const COMMANDS: &[(&str, Risk)] = &[
    // keep-sorted start
    ("ansible-playbook", Deploys),
    ("aws delete-object|delete-objects|delete-bucket|delete-table|delete-stack|delete-db-instance|terminate-instances", Deletes),
    ("aws s3 rm|rb", Deletes),
    ("aws s3 sync --delete", Deletes),
    ("az delete|purge", Deletes),
    ("bq rm", Deletes),
    ("bun publish", Publishes),
    ("cap deploy", Deploys),
    ("cargo publish|yank", Publishes),
    ("cdk deploy|destroy", Deploys),
    ("dd of=", Deletes),
    ("diskutil erasedisk|erasevolume|partitiondisk", Deletes),
    ("docker compose down -v|--volumes", Deletes),
    ("docker container|image|network|volume rm|prune", Deletes),
    ("docker push", Publishes),
    ("docker rm|rmi", Deletes),
    ("docker system prune", Deletes),
    ("docker-compose down -v|--volumes", Deletes),
    ("dropdb", Deletes),
    ("eas submit|update", Publishes),
    ("fastlane", Publishes),
    ("find -delete", Deletes),
    ("firebase deploy", Deploys),
    ("fly deploy|destroy", Deploys),
    ("flyctl deploy|destroy", Deploys),
    ("gcloud delete", Deletes),
    ("gcloud deploy", Deploys),
    ("gem push|yank", Publishes),
    ("gh api -X|--method delete|DELETE", Deletes),
    ("gh pr merge", Publishes),
    ("gh release create|upload|edit", Publishes),
    ("gh release|repo|issue|run|secret|variable|cache delete", Deletes),
    ("gh workflow run", Deploys),
    ("git branch -D|--delete|-d", Deletes),
    ("git checkout --|.", Deletes),
    ("git checkout -f|--force", Deletes),
    ("git clean", Deletes),
    ("git filter-branch|filter-repo", Rewrites),
    ("git push --delete|-d|--mirror|--prune", Deletes),
    ("git push --force|-f|--force-with-lease", Rewrites),
    ("git push --tags|--follow-tags", Publishes),
    ("git push main|master|production|release", Publishes),
    ("git rebase", Rewrites),
    ("git reflog expire|delete", Deletes),
    ("git reset --hard", Deletes),
    ("git restore", Deletes),
    ("git stash drop|clear", Deletes),
    ("git tag -d|--delete", Deletes),
    ("git update-ref -d", Deletes),
    ("git worktree remove", Deletes),
    ("gsutil rm|rb", Deletes),
    ("helm install|upgrade|rollback", Deploys),
    ("helm uninstall|delete", Deletes),
    ("heroku apps:destroy|pg:reset", Deletes),
    ("heroku container:release", Deploys),
    ("just deploy|publish|release", Deploys),
    ("kubectl apply|create|replace|patch|scale|set|rollout|edit", Deploys),
    ("kubectl delete|drain", Deletes),
    ("make deploy|publish|release", Deploys),
    ("mkfs", Deletes),
    ("mkfs.ext4", Deletes),
    ("mongo --eval", Deletes),
    ("mysqladmin drop", Deletes),
    ("netlify deploy", Deploys),
    ("npm publish|unpublish|deprecate|dist-tag", Publishes),
    ("npm run deploy|publish|release", Deploys),
    ("oc apply|rollout", Deploys),
    ("oc delete", Deletes),
    ("pnpm publish|deploy", Publishes),
    ("podman push", Publishes),
    ("podman rm|rmi|prune", Deletes),
    ("prisma migrate reset", Deletes),
    ("pulumi destroy", Deletes),
    ("pulumi up", Deploys),
    ("rails db:drop|db:reset|db:schema:load", Deletes),
    ("rake db:drop|db:reset|db:schema:load", Deletes),
    ("redis-cli flushall|flushdb|FLUSHALL|FLUSHDB|del|DEL", Deletes),
    ("rm", Deletes),
    ("rmdir", Deletes),
    ("rsync --delete|--delete-after|--delete-before|--del|--remove-source-files", Deletes),
    ("sam deploy", Deploys),
    ("serverless deploy|remove", Deploys),
    ("shred", Deletes),
    ("srm", Deletes),
    ("supabase db reset", Deletes),
    ("systemctl stop|disable|mask|restart", Deploys),
    ("terraform apply|import", Deploys),
    ("terraform destroy", Deletes),
    ("terraform state rm", Deletes),
    ("tofu apply", Deploys),
    ("tofu destroy", Deletes),
    ("truncate", Deletes),
    ("twine upload", Publishes),
    ("uv publish", Publishes),
    ("vercel --prod|deploy", Deploys),
    ("wipefs", Deletes),
    ("wrangler deploy|publish", Deploys),
    ("yarn deploy|release", Deploys),
    ("yarn publish", Publishes),
    // keep-sorted end
];

/// Words of a database, in any program that takes them.
const PHRASES: &[&str] = &[
    // keep-sorted start
    "delete from",
    "drop column",
    "drop database",
    "drop index",
    "drop schema",
    "drop table",
    "dropdatabase(",
    "rmsync(",
    "rmtree(",
    "truncate table",
    // keep-sorted end
];

/// Programs that only print or look for the words behind them.
const TALKERS: &[&str] = &[
    // keep-sorted start
    "cat", "echo", "grep", "head", "less", "man", "printf", "rg", "tail",
    "which",
    // keep-sorted end
];
const SHELLS: &[&str] = &[
    "bash", "dash", "fish", "node", "python", "python3", "sh", "zsh",
];

/// A word of a command, and whether quotes held more than one word together.
struct Word {
    text: String,
    phrase: bool,
}

/// The simple commands of a command line, each as its words. What stands in
/// quotes is one word, so that a message about `rm` is no `rm`.
fn commands(line: &str) -> Vec<(Vec<Word>, char)> {
    let mut all = Vec::new();
    let (mut words, mut word) = (Vec::new(), String::new());
    let (mut quote, mut quoted) = (None, false);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => (quote, quoted) = (Some(c), true),
            // A line that goes on below.
            (None, '\\') => {
                if let Some(next) = chars.next().filter(|next| *next != '\n') {
                    word.push(next);
                }
            }
            (None, c) => {
                let ends = matches!(c, '\n' | ';' | '|' | '&' | '(' | ')' | '`' | '{' | '}');
                if !(ends || c.is_whitespace()) {
                    word.push(c);
                    continue;
                }
                if !word.is_empty() {
                    let phrase = quoted && word.contains(char::is_whitespace);
                    let text = std::mem::take(&mut word);
                    words.push(Word { text, phrase });
                }
                quoted = false;
                if ends && !words.is_empty() {
                    all.push((std::mem::take(&mut words), c));
                }
            }
        }
    }
    if !word.is_empty() {
        let phrase = quoted && word.contains(char::is_whitespace);
        words.push(Word { text: word, phrase });
    }
    if !words.is_empty() {
        all.push((words, '\n'));
    }
    all
}

/// The name of a program without its folder.
fn program(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn stands(wanted: &str, word: &str) -> bool {
    if let Some(name) = wanted.strip_suffix('=') {
        return word
            .split_once('=')
            .is_some_and(|(before, _)| before == name);
    }
    let group = |text: &str| {
        let letters = text.strip_prefix('-').filter(|rest| !rest.starts_with('-'));
        letters.map(str::to_owned)
    };
    word == wanted
        || word
            .split_once('=')
            .is_some_and(|(name, _)| name.starts_with("--") && name == wanted)
        || match (group(wanted), group(word)) {
            (Some(letter), Some(all)) => letter.len() == 1 && all.contains(&letter),
            _ => false,
        }
}

/// Whether `words` hold those of `pattern` in its order, from a word that
/// can be a program on: behind `sudo` or `xargs` it is not the first one.
fn matches(pattern: &str, words: &[&str]) -> bool {
    let mut wanted = pattern.split(' ');
    let Some(name) = wanted.next() else {
        return false;
    };
    let Some(at) = words.iter().position(|word| program(word) == name) else {
        return false;
    };
    let mut rest = words[at + 1..].iter();
    wanted.all(|any| rest.any(|word| any.split('|').any(|one| stands(one, word))))
}

/// What a push does by the way it names its branches: `+main`, `:old` and
/// `HEAD:main` need no option.
fn pushes(words: &[&str]) -> Option<Risk> {
    let at = words
        .windows(2)
        .position(|pair| program(pair[0]) == "git" && pair[1] == "push")?;
    let names = words[at + 2..].iter().filter(|word| !word.starts_with('-'));
    let of = |name: &&str| match name.rsplit_once(':') {
        _ if name.starts_with('+') => Some(Rewrites),
        Some(("", _)) => Some(Deletes),
        Some((_, "main" | "master" | "production" | "release")) => Some(Publishes),
        _ => None,
    };
    names.filter_map(|name| of(&name)).max()
}

/// The worst that the command of these rows may do. A row ends where the
/// command does, or where the terminal had no room for the next word.
pub(super) fn of_rows(rows: &[String]) -> Option<Risk> {
    of(&rows.join("\n")).max(of(&rows.join(" ")))
}

/// The worst that `command` may do, by the lists above.
fn of(command: &str) -> Option<Risk> {
    let line = command.to_lowercase();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut worst = PHRASES
        .iter()
        .any(|words| line.contains(words))
        .then_some(Deletes);
    let (mut fetched, mut opened) = (false, false);
    for (words, end) in commands(command) {
        let Some(first) = words.first().map(|word| program(&word.text)) else {
            continue;
        };
        if TALKERS.contains(&first) {
            fetched = false;
            continue;
        }
        let plain: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
        let found = COMMANDS
            .iter()
            .filter(|(pattern, _)| matches(pattern, &plain));
        worst = worst
            .max(found.map(|(_, risk)| *risk).max())
            .max(pushes(&plain));
        let name = first.split('.').next().unwrap_or(first);
        if matches!(name, "deploy" | "publish" | "release") {
            worst = worst.max(Some(Deploys));
        }
        let runs = plain.iter().any(|word| SHELLS.contains(&program(word)));
        let fetches = matches!(first, "curl" | "wget");
        // `curl … | sh`, `bash <(curl …)` and `sh -c "$(curl …)"`.
        let holds = |word: &&str| {
            ["$(curl", "$(wget", "`curl", "`wget"]
                .iter()
                .any(|start| word.contains(start))
        };
        if fetched && runs || fetches && opened || runs && plain.iter().any(holds) {
            worst = worst.max(Some(RunsDownload));
        }
        opened = runs && end == '(';
        // A command in quotes: `sh -c 'npm ci && npm publish'`.
        let inner = runs
            || plain
                .iter()
                .any(|word| matches!(program(word), "eval" | "ssh" | "su"));
        for word in words.iter().filter(|word| word.phrase && inner) {
            worst = worst.max(of(&word.text));
        }
        fetched =
            matches!(first, "curl" | "wget") && matches!(end, '|' | ')') || fetched && end == '|';
    }
    worst
}

#[cfg(test)]
#[path = "risk_tests.rs"]
mod tests;
