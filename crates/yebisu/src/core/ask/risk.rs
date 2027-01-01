//! Commands that destroy, publish or run what nobody read. A card marks them
//! in words, so that a quick look is enough to look twice.
//!
//! The list errs on the side of marking: a mark too many costs a second look,
//! a mark too few costs the data. No mark never means that a command is safe.
use super::shell::{self, Simple, commands};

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
/// `-f` also stands in a group such as `-xfd`; `=` or `*` at the end of a
/// word is any ending; `--name=value` counts as two words.
#[rustfmt::skip]
const COMMANDS: &[(&str, Risk)] = &[
    // keep-sorted start
    ("ansible-playbook", Deploys),
    ("aws delete-*|terminate-*", Deletes),
    ("aws s3 rm|rb", Deletes),
    ("aws s3 sync --delete", Deletes),
    ("az delete|purge", Deletes),
    ("bq rm", Deletes),
    ("cap deploy", Deploys),
    ("cargo publish|yank", Publishes),
    ("cargo xtask deploy|publish|release", Deploys),
    ("cdk deploy|destroy", Deploys),
    ("curl -XDELETE", Deletes),
    ("curl -X|--request DELETE|delete", Deletes),
    ("dd of=", Deletes),
    ("diskutil erasedisk|erasevolume|partitiondisk", Deletes),
    ("docker build|buildx --push", Publishes),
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
    ("gh api -XDELETE", Deletes),
    ("gh api -X|--method delete|DELETE", Deletes),
    ("gh gist create", Publishes),
    ("gh pr merge", Publishes),
    ("gh release create|upload|edit", Publishes),
    ("gh release|repo|issue|run|secret|variable|cache delete", Deletes),
    ("gh repo create --public", Publishes),
    ("gh repo edit --visibility", Publishes),
    ("gh workflow run", Deploys),
    ("git branch -D|--delete|-d", Deletes),
    ("git checkout --|.", Deletes),
    ("git checkout -f|--force", Deletes),
    ("git clean", Deletes),
    ("git filter-branch|filter-repo", Rewrites),
    ("git push --delete|-d|--mirror|--prune", Deletes),
    ("git push --force|-f|--force-with-lease", Rewrites),
    ("git push --tags|--follow-tags", Publishes),
    ("git rebase", Rewrites),
    ("git reflog expire|delete", Deletes),
    ("git reset --hard", Deletes),
    ("git restore", Deletes),
    ("git stash drop|clear", Deletes),
    ("git switch --discard-changes|-f|--force", Deletes),
    ("git tag -d|--delete", Deletes),
    ("git update-ref -d", Deletes),
    ("git worktree remove", Deletes),
    ("gsutil rm|rb", Deletes),
    ("helm install|upgrade|rollback", Deploys),
    ("helm uninstall|delete", Deletes),
    ("heroku apps:destroy|pg:reset", Deletes),
    ("heroku container:release", Deploys),
    ("kubectl apply|create|replace|patch|scale|set|edit", Deploys),
    ("kubectl delete|drain", Deletes),
    ("kubectl rollout restart|undo", Deploys),
    ("mkfs", Deletes),
    ("mkfs.ext4", Deletes),
    ("mongo --eval", Deletes),
    ("mysqladmin drop", Deletes),
    ("netlify deploy", Deploys),
    ("npm publish|unpublish|deprecate|dist-tag", Publishes),
    ("oc apply|rollout", Deploys),
    ("oc delete", Deletes),
    ("podman build --push", Publishes),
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
    ("unlink", Deletes),
    ("uv publish", Publishes),
    ("vercel --prod|deploy", Deploys),
    ("wipefs", Deletes),
    ("wrangler deploy|publish", Deploys),
    // keep-sorted end
];

/// Calls that delete files or data, in the code of any language.
const CALLS: &[&str] = &[
    // keep-sorted start
    "delete from ",
    "dropdatabase(",
    "os.remove(",
    "removedirs(",
    "rmdir(",
    "rmsync(",
    "rmtree(",
    "truncate table ",
    "unlink(",
    "unlinksync(",
    // keep-sorted end
];
/// What a database can drop.
const DROPPED: &[&str] = &[
    // keep-sorted start
    "collection",
    "column",
    "constraint",
    "database",
    "domain",
    "extension",
    "function",
    "index",
    "keyspace",
    "materialized",
    "owned",
    "policy",
    "procedure",
    "publication",
    "role",
    "schema",
    "sequence",
    "server",
    "subscription",
    "table",
    "tablespace",
    "trigger",
    "type",
    "user",
    "view",
    // keep-sorted end
];

/// Programs that only print or look for the words behind them.
const TALKERS: &[&str] = &[
    // keep-sorted start
    "ack", "ag", "cat", "echo", "egrep", "fgrep", "grep", "head", "less", "man", "more", "printf",
    "rg", "tail", "tee", "type", "which",
    // keep-sorted end
];
/// Programs that run what they are given.
const SHELLS: &[&str] = &["bash", "dash", "fish", "ksh", "sh", "zsh"];
/// The same with a language of its own, in which commands stand in quotes.
const LANGUAGES: &[&str] = &[
    "bun",
    "deno",
    "node",
    "osascript",
    "perl",
    "php",
    "pwsh",
    "python",
    "python3",
    "ruby",
];
/// Words of a shell that run a file or a text in the shell itself.
const RUNS_HERE: &[&str] = &[".", "eval", "source"];
const DATABASES: &[&str] = &[
    // keep-sorted start
    "clickhouse-client",
    "cockroach",
    "duckdb",
    "mariadb",
    "mongosh",
    "mysql",
    "psql",
    "snowsql",
    "sqlcmd",
    "sqlite3",
    // keep-sorted end
];
/// Programs that run a task by the name a project gave it.
const RUNNERS: &[&str] = &[
    // keep-sorted start
    "bun",
    "bundle",
    "bunx",
    "changeset",
    "composer",
    "deno",
    "flit",
    "goreleaser",
    "gradle",
    "gradlew",
    "hatch",
    "invoke",
    "just",
    "lerna",
    "make",
    "mise",
    "mvn",
    "mvnw",
    "npm",
    "npx",
    "nx",
    "pdm",
    "pnpm",
    "pnpx",
    "poe",
    "poetry",
    "rake",
    "sbt",
    "task",
    "tox",
    "turbo",
    "uv",
    "uvx",
    "yarn",
    // keep-sorted end
];
/// What those do with the name of a package and not of a task.
const NOT_TASKS: &[&str] = &[
    // keep-sorted start
    "add",
    "ci",
    "explain",
    "i",
    "info",
    "install",
    "link",
    "list",
    "ls",
    "outdated",
    "pip",
    "remove",
    "show",
    "test",
    "uninstall",
    "up",
    "update",
    "upgrade",
    "view",
    "why",
    // keep-sorted end
];
/// Words in front of a program.
const WRAPPERS: &[&str] = &[
    // keep-sorted start
    "!", "command", "do", "doas", "else", "env", "exec", "if", "nice", "nohup", "setsid", "sudo",
    "then", "time", "timeout", "while", "xargs",
    // keep-sorted end
];

/// The name of a program without its folder.
fn program(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn stands(wanted: &str, word: &str) -> bool {
    if let Some(start) = wanted.strip_suffix(['=', '*']) {
        let rest = word.strip_prefix(start);
        return rest.is_some_and(|rest| wanted.ends_with('*') || rest.starts_with('='));
    }
    let group = |text: &str| {
        let letters = text.strip_prefix('-').filter(|rest| !rest.starts_with('-'));
        letters.map(str::to_owned)
    };
    word == wanted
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
    let git = words.iter().position(|word| program(word) == "git")?;
    let push = words[git..].iter().position(|word| *word == "push")?;
    let names = words[git + push + 1..]
        .iter()
        .filter(|word| !word.starts_with('-'));
    let of = |name: &&str| {
        let (from, to) = name.rsplit_once(':').unwrap_or(("HEAD", name));
        match to.strip_prefix("refs/heads/").unwrap_or(to) {
            _ if name.starts_with('+') => Some(Rewrites),
            _ if from.is_empty() => Some(Deletes),
            "main" | "master" | "production" | "release" => Some(Publishes),
            _ => None,
        }
    };
    names.filter_map(of).max()
}

/// What the name of a script or a task tells: `deploy-prod.sh`, `db:reset`.
fn told_by_name(name: &str) -> Option<Risk> {
    let name = program(name).to_lowercase();
    let parts: Vec<&str> = name.split([':', '-', '_', '.']).collect();
    let has = |words: &[&str]| parts.iter().any(|part| words.contains(part));
    let starts = |start: &str| parts.iter().any(|part| part.starts_with(start));
    if has(&[
        "check", "diff", "dry", "lint", "logs", "plan", "status", "test", "tests",
    ]) {
        return None;
    }
    let data = has(&["data", "database", "db"]);
    if has(&["destroy", "nuke", "teardown", "wipe"])
        || data && has(&["clear", "drop", "fresh", "purge", "reset", "truncate"])
    {
        Some(Deletes)
    } else if starts("deploy") {
        Some(Deploys)
    } else if starts("publish") || has(&["release"]) && !has(&["build", "notes"]) {
        Some(Publishes)
    } else {
        None
    }
}

/// Whether a text for a database, or code, deletes data.
fn deletes_data(text: &str, database: bool) -> bool {
    let line = text.to_lowercase();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let sign = |c: char| !(c.is_alphanumeric() || c == '_');
    let words: Vec<&str> = line.split(sign).filter(|word| !word.is_empty()).collect();
    let drops = |pair: &[&str]| {
        pair[0] == "drop" && DROPPED.contains(&pair[1]) || database && pair[0] == "truncate"
    };
    let alters = words.windows(2).position(|pair| pair == ["alter", "table"]);
    CALLS.iter().any(|call| line.contains(call))
        || words.windows(2).any(drops)
        || alters.is_some_and(|at| words[at..].contains(&"drop"))
}

/// The worst that the command of these rows may do. A row ends where the
/// command does, or where the terminal had no room for the next word: all
/// that can be meant is looked at.
pub(super) fn of_rows(rows: &[String]) -> Option<Risk> {
    let read = |broken: &str| of(&shell::join(rows, broken, "\n"), 0);
    [read("\n"), read(" "), read("")]
        .into_iter()
        .max()
        .flatten()
}

/// What the commands before a command hand on to it.
#[derive(Default)]
struct Flow {
    /// A download comes through the pipe.
    fetched: bool,
    /// Printed words come through the pipe.
    said: String,
    /// The files that downloads were written to.
    files: Vec<String>,
}

/// How often a command in quotes may hold another one that is looked at.
const DEPTH: usize = 3;

/// The worst that `command` may do, by the lists above. It stands in the
/// quotes of `depth` others.
fn of(command: &str, depth: usize) -> Option<Risk> {
    let mut flow = Flow::default();
    let commands = commands(command);
    let risks = commands
        .iter()
        .map(|command| of_one(command, &mut flow, depth));
    risks.max().flatten()
}

fn of_one(command: &Simple, flow: &mut Flow, depth: usize) -> Option<Risk> {
    let given: Vec<&str> = command
        .words
        .iter()
        .map(|word| word.text.as_str())
        .collect();
    let set = |word: &str| {
        word.split_once('=')
            .is_some_and(|(name, _)| !name.contains('-'))
    };
    let skipped = |word: &&&str| {
        WRAPPERS.contains(*word)
            || word.starts_with('-')
            || set(word)
            || word.parse::<u32>().is_ok()
    };
    let at = given.iter().take_while(skipped).count();
    let head = given.get(at).map_or("", |word| program(word));
    let piped = command.end == '|';
    let (fetched, said) = (flow.fetched, std::mem::take(&mut flow.said));
    let has = |any: &[&str]| given.iter().any(|word| any.contains(&program(word)));
    let fetches = matches!(head, "curl" | "wget");
    flow.fetched = piped && (fetched || fetches);
    let mut found = Vec::new();
    if empties(&given[at..]) {
        found.push(Deletes);
    }
    if TALKERS.contains(&head) {
        if piped {
            flow.said = format!("{said}\n{}\n{}", given[at + 1..].join(" "), command.fed);
        }
        found.extend(of_text(&command.fed));
        return found.into_iter().max();
    }
    // `--name=value` is the name and the value.
    let mut words = Vec::new();
    for word in &given {
        match word.split_once('=').filter(|_| word.starts_with("--")) {
            Some((name, value)) => words.extend([name, value]),
            None => words.push(word),
        }
    }
    let listed = COMMANDS
        .iter()
        .filter(|(pattern, _)| matches(pattern, &words));
    found.extend(listed.map(|(_, risk)| *risk));
    found.extend(pushes(&given));

    let shell = has(SHELLS);
    let runs = shell || has(LANGUAGES);
    let database = has(DATABASES);
    // The words behind a program that runs scripts or tasks, and what stands
    // where a program does.
    let mut names: Vec<&str> = given.get(at).copied().into_iter().collect();
    let first = given
        .iter()
        .skip(at + 1)
        .find(|word| !word.starts_with('-'));
    let tasks = has(RUNNERS) && !first.is_some_and(|word| NOT_TASKS.contains(word));
    if tasks || runs || head == "ssh" || RUNS_HERE.contains(&head) {
        let plain = command
            .words
            .iter()
            .skip(at + 1)
            .filter(|word| !word.phrase);
        names.extend(
            plain
                .map(|word| word.text.as_str())
                .filter(|word| !word.starts_with('-')),
        );
    }
    found.extend(names.iter().filter_map(|name| told_by_name(name)));

    // `curl … | sh`, `bash <(curl …)`, `eval "$(curl …)"`, and a file that
    // was fetched before.
    let here = runs || RUNS_HERE.contains(&head);
    let inside = |word: &&str| {
        ["(curl ", "(wget ", "`curl ", "`wget "]
            .iter()
            .any(|start| word.contains(start))
    };
    let known = |word: &&str| flow.files.iter().any(|file| program(word) == file);
    if here && (fetched || given.iter().any(inside)) || names.iter().any(known) {
        found.push(RunsDownload);
    }
    if fetches {
        flow.files.extend(written(&given));
    }

    // A command or code in quotes: `sh -c 'npm ci && npm publish'`.
    let of = |text: &str| (depth < DEPTH).then(|| of(text, depth + 1)).flatten();
    if here || matches!(head, "doas" | "ssh" | "su") || has(&["ssh", "su"]) {
        for word in command.words.iter().filter(|word| word.phrase) {
            found.extend(of(&word.text));
            if has(LANGUAGES) {
                let code = commands(&word.text);
                let words = code.iter().flat_map(|command| &command.words);
                let quoted = words.filter(|word| word.phrase);
                found.extend(quoted.filter_map(|word| of(&word.text)));
            }
        }
    }
    let received = format!("{said}\n{}", command.fed);
    found.extend(match here || head == "ssh" {
        true => of(&received),
        false => of_text(&command.fed),
    });
    // What a commit or a pull request is called deletes nothing.
    let message = head == "gh" || head == "git" && has(&["commit", "tag"]);
    let text = format!("{}\n{received}", given.join(" "));
    if !message && deletes_data(&text, database) {
        found.push(Deletes);
    }
    found.into_iter().max()
}

/// Text that is written somewhere: only what stands at the beginning of a
/// row there can be a command.
fn of_text(text: &str) -> Option<Risk> {
    let leads = |row: &str| {
        let commands = commands(row);
        let words: Vec<&str> = commands
            .first()?
            .words
            .iter()
            .map(|word| word.text.as_str())
            .collect();
        let at = words
            .iter()
            .take_while(|word| WRAPPERS.contains(word))
            .count();
        let name = program(words.get(at)?);
        let mine = |(pattern, _): &&(&str, Risk)| {
            pattern.split(' ').next() == Some(name) && matches(pattern, &words)
        };
        let found = COMMANDS.iter().filter(mine).map(|(_, risk)| *risk).max();
        found.max(pushes(&words))
    };
    text.lines().filter_map(leads).max()
}

/// `> file` with nothing to write there, `cat /dev/null > file`.
fn empties(words: &[&str]) -> bool {
    let into = |word: &str| {
        let word = word.trim_start_matches(':');
        word.starts_with('>') && !word.starts_with(">>") && !word.starts_with(">(")
    };
    let thrown = words.last().is_some_and(|word| word.ends_with("/dev/null"));
    match words {
        ["cp", "/dev/null", ..] => true,
        [first, ..] if into(first) => !thrown,
        [":" | "true", rest @ ..] | ["cat", "/dev/null", rest @ ..] => {
            !thrown && rest.iter().any(|word| into(word))
        }
        _ => false,
    }
}

/// The names of the files that a download is written to.
fn written(words: &[&str]) -> Vec<String> {
    let mut files = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let next = words.get(index + 1).copied().unwrap_or_default();
        let letters = word.strip_prefix('-').filter(|word| !word.starts_with('-'));
        if letters.is_some_and(|all| all.ends_with(['o', 'O']) || all.contains('O'))
            || matches!(*word, "--output" | "--output-document" | ">")
        {
            files.push(program(next).to_owned());
        }
        if let Some(file) = word
            .strip_prefix("--output=")
            .or_else(|| word.strip_prefix('>'))
        {
            files.push(program(file).to_owned());
        }
        // `curl -O` and `wget` name it as the address does.
        if word.contains("://") {
            files.push(program(word).to_owned());
        }
    }
    files.retain(|file| !file.is_empty() && file != "-");
    files
}

#[cfg(test)]
#[path = "risk_tests.rs"]
mod tests;
