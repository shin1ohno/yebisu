//! What the list of risks knows by name.
use super::Risk::{self, Deletes, Deploys, Publishes, Rewrites};

/// A program and words that follow it, in this order; `|` parts alternatives.
/// `-f` also stands in a group such as `-xfd`; `=` or `*` at the end of a
/// word is any ending; `--name=value` counts as two words.
#[rustfmt::skip]
pub(super) const COMMANDS: &[(&str, Risk)] = &[
    // keep-sorted start
    ("ansible-playbook", Deploys),
    ("apt purge|remove|autoremove", Deletes),
    ("apt-get purge|remove|autoremove", Deletes),
    ("argocd app delete", Deletes),
    ("argocd app sync|rollback", Deploys),
    ("aws cloudformation deploy|create-stack|update-stack|execute-change-set", Deploys),
    ("aws delete-*|terminate-*", Deletes),
    ("aws deploy create-deployment", Deploys),
    ("aws ecs update-service|run-task", Deploys),
    ("aws lambda update-function-code|update-function-configuration|publish-version", Deploys),
    ("aws s3 mv", Deletes),
    ("aws s3 rm|rb", Deletes),
    ("aws s3 sync --delete", Deletes),
    ("az delete|purge", Deletes),
    ("bq rm", Deletes),
    ("cap deploy", Deploys),
    ("cargo publish|yank", Publishes),
    ("cargo xtask deploy|publish|release", Deploys),
    ("cdk deploy|destroy", Deploys),
    ("cdktf deploy|destroy", Deploys),
    ("copilot deploy", Deploys),
    ("crontab -r", Deletes),
    ("curl -XDELETE", Deletes),
    ("curl -X|--request DELETE|delete", Deletes),
    ("dd of=", Deletes),
    ("diskutil erasedisk|erasevolume|partitiondisk", Deletes),
    ("docker build|buildx --push", Publishes),
    ("docker compose down -v|--volumes", Deletes),
    ("docker container|image|network|volume rm|prune", Deletes),
    ("docker push", Publishes),
    ("docker rm|rmi", Deletes),
    ("docker service create|update|scale|rollback", Deploys),
    ("docker stack deploy|up", Deploys),
    ("docker stack|service|swarm|config|secret rm|leave", Deletes),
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
    ("git commit --amend", Rewrites),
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
    ("helmfile apply|sync", Deploys),
    ("helmfile destroy|delete", Deletes),
    ("heroku apps:destroy|pg:reset", Deletes),
    ("heroku container:release", Deploys),
    ("kubectl apply|create|replace|patch|scale|set|edit", Deploys),
    ("kubectl delete|drain", Deletes),
    ("kubectl rollout restart|undo", Deploys),
    ("launchctl bootout|unload|remove", Deploys),
    ("mkfs", Deletes),
    ("mkfs.ext4", Deletes),
    ("mongo --eval", Deletes),
    ("mysqladmin drop", Deletes),
    ("netlify deploy", Deploys),
    ("nomad job run|stop", Deploys),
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
    ("railway up|redeploy|down", Deploys),
    ("rake db:drop|db:reset|db:schema:load", Deletes),
    ("redis-cli flushall|flushdb|FLUSHALL|FLUSHDB|del|DEL", Deletes),
    ("rimraf", Deletes),
    ("rm", Deletes),
    ("rmdir", Deletes),
    ("rsync --delete*|--del|--remove-source-files", Deletes),
    ("sam deploy", Deploys),
    ("serverless deploy|remove", Deploys),
    ("service stop|restart", Deploys),
    ("shred", Deletes),
    ("skaffold delete", Deletes),
    ("skaffold run|deploy", Deploys),
    ("srm", Deletes),
    ("sst deploy|remove", Deploys),
    ("supabase db reset", Deletes),
    ("systemctl stop|disable|mask|restart", Deploys),
    ("tar --remove-files", Deletes),
    ("terraform apply|import", Deploys),
    ("terraform destroy", Deletes),
    ("terraform state rm", Deletes),
    ("terragrunt apply|import", Deploys),
    ("terragrunt destroy", Deletes),
    ("terragrunt state rm", Deletes),
    ("tofu apply", Deploys),
    ("tofu destroy", Deletes),
    ("truncate", Deletes),
    ("twine upload", Publishes),
    ("unlink", Deletes),
    ("uv publish", Publishes),
    ("vercel --prod|deploy", Deploys),
    ("wipefs", Deletes),
    ("wrangler deploy|publish", Deploys),
    ("zappa deploy|update|undeploy", Deploys),
    ("zip -m|--move", Deletes),
    // keep-sorted end
];

/// Calls that delete files or data, in the code of any language.
pub(super) const CALLS: &[&str] = &[
    // keep-sorted start
    "]::delete(",
    "delete from ",
    "deletemany(",
    "deleteone(",
    "deno.remove(",
    "dir.delete(",
    "dropdatabase(",
    "emptydir(",
    "emptydirsync(",
    "file.delete(",
    "files.delete(",
    "fileutils.remove",
    "fileutils.rm",
    "findoneanddelete(",
    "fs.remove(",
    "fse.remove(",
    "httpx.delete(",
    "os.remove(",
    "remove_tree(",
    "removedirs(",
    "removesync(",
    "requests.delete(",
    "rm(",
    "rmdir(",
    "rmsync(",
    "rmtree(",
    "truncate table ",
    "unlink(",
    "unlinksync(",
    // keep-sorted end
];
/// The same where the code is for a database.
pub(super) const DATA_CALLS: &[&str] = &[".drop(", ".remove("];
/// What a database can drop.
pub(super) const DROPPED: &[&str] = &[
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
pub(super) const TALKERS: &[&str] = &[
    // keep-sorted start
    "ack", "ag", "cat", "echo", "egrep", "fgrep", "grep", "head", "less", "man", "more", "printf",
    "rg", "tail", "tee", "type", "which",
    // keep-sorted end
];
/// Programs that run what they are given.
pub(super) const SHELLS: &[&str] = &["bash", "dash", "fish", "ksh", "sh", "zsh"];
/// The same with a language of its own, in which commands stand in quotes.
pub(super) const LANGUAGES: &[&str] = &[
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
pub(super) const RUNS_HERE: &[&str] = &[".", "eval", "source"];
pub(super) const DATABASES: &[&str] = &[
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
pub(super) const RUNNERS: &[&str] = &[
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
/// Those of them that take several tasks at once: `make test deploy`.
pub(super) const MANY: &[&str] = &[
    // keep-sorted start
    "gradle", "gradlew", "invoke", "just", "make", "mvn", "mvnw", "rake",
    "task",
    // keep-sorted end
];
/// Programs that only put other programs on a machine.
pub(super) const INSTALLERS: &[&str] = &[
    "apt", "apt-get", "brew", "cargo", "gem", "pip", "pip3", "pipx",
];
/// What those do with the name of a package and not of a task.
pub(super) const NOT_TASKS: &[&str] = &[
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
pub(super) const WRAPPERS: &[&str] = &[
    // keep-sorted start
    "!", "command", "do", "doas", "else", "env", "exec", "if", "nice", "nohup", "setsid", "sudo",
    "then", "time", "timeout", "while", "xargs",
    // keep-sorted end
];

/// Cmdlets of PowerShell, which reads them in any case.
#[rustfmt::skip]
pub(super) const CMDLETS: &[(&str, Risk)] = &[
    // keep-sorted start
    ("clear-content", Deletes),
    ("clear-disk", Deletes),
    ("clear-item", Deletes),
    ("clear-recyclebin", Deletes),
    ("deploy-*", Deploys),
    ("format-volume", Deletes),
    ("initialize-disk", Deletes),
    ("publish-*", Publishes),
    ("remove-*", Deletes),
    ("restart-computer", Deploys),
    ("restart-service", Deploys),
    ("stop-computer", Deploys),
    ("stop-service", Deploys),
    ("uninstall-*", Deletes),
    // keep-sorted end
];
/// Its short names for some of them.
pub(super) const ALIASES: &[(&str, Risk)] = &[
    // keep-sorted start
    ("clc", Deletes),
    ("cli", Deletes),
    ("del", Deletes),
    ("erase", Deletes),
    ("rd", Deletes),
    ("ri", Deletes),
    ("rm", Deletes),
    ("rmdir", Deletes),
    ("spsv", Deploys),
    // keep-sorted end
];
/// What fetches there, and what runs a text.
pub(super) const FETCHES: &[&str] = &[
    "downloadstring",
    "invoke-restmethod",
    "invoke-webrequest",
    "irm",
    "iwr",
];
pub(super) const RUNS_TEXT: &[&str] = &["iex", "invoke-expression", "scriptblock"];
