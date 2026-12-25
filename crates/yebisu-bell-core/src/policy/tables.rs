//! The programs and words the command rules know, as data.

use super::Risk;

/// Options in front of the subcommand of `kubectl`, `gh`, `systemctl` and the
/// like whose value is not that subcommand.
pub(super) const VALUED: &[&str] = &[
    "--as",
    "--cluster",
    "--context",
    "--host",
    "--hostname",
    "--kubeconfig",
    "--machine",
    "--namespace",
    "--repo",
    "--server",
    "--token",
    "--user-agent",
    "-H",
    "-M",
    "-R",
    "-n",
    "-s",
];

/// Subcommands of `kubectl`, `systemctl` and `launchctl` that change nothing.
pub(super) const LOOKS: &[&str] = &[
    "api-resources",
    "blame",
    "cat",
    "cluster-info",
    "config",
    "describe",
    "diff",
    "events",
    "explain",
    "get",
    "get-default",
    "help",
    "is-active",
    "is-enabled",
    "is-failed",
    "is-system-running",
    "list",
    "list-dependencies",
    "list-timers",
    "list-unit-files",
    "list-units",
    "logs",
    "port-forward",
    "print",
    "print-disabled",
    "show",
    "status",
    "top",
    "version",
    "wait",
];

pub(super) const SHELLS: &[&str] = &["ash", "bash", "dash", "fish", "ksh", "sh", "zsh"];

/// A program that runs code, and which of its options hold some.
pub(super) struct Interpreter {
    pub name: &'static str,
    /// Letters whose value is code.
    pub code: &'static str,
    /// Letters whose value names an installed module to run.
    pub module: &'static str,
    /// Letters that take some other value.
    pub takes: &'static str,
    /// Letters whose value is always in the same word.
    pub attached: &'static str,
    pub long_code: &'static [&'static str],
    pub long_takes: &'static [&'static str],
    /// Words in front of the file or the code.
    pub verbs: &'static [&'static str],
}

const INTERPRETER: Interpreter = Interpreter {
    name: "",
    code: "",
    module: "",
    takes: "",
    attached: "",
    long_code: &[],
    long_takes: &[],
    verbs: &[],
};

pub(super) const INTERPRETERS: &[Interpreter] = &[
    Interpreter {
        name: "bun",
        code: "ep",
        takes: "r",
        long_code: &["eval", "print"],
        long_takes: &["cwd", "env-file", "preload"],
        verbs: &["run"],
        ..INTERPRETER
    },
    Interpreter {
        name: "deno",
        takes: "c",
        long_takes: &["config", "import-map"],
        verbs: &["eval", "run"],
        ..INTERPRETER
    },
    Interpreter {
        name: "lua",
        code: "e",
        takes: "l",
        ..INTERPRETER
    },
    Interpreter {
        name: "node",
        code: "ep",
        takes: "Cr",
        long_code: &["eval", "print"],
        long_takes: &["import", "loader", "require"],
        ..INTERPRETER
    },
    Interpreter {
        name: "perl",
        code: "Ee",
        takes: "I",
        attached: "CFMimx",
        ..INTERPRETER
    },
    Interpreter {
        name: "php",
        code: "BERr",
        takes: "Scdstz",
        ..INTERPRETER
    },
    Interpreter {
        name: "pypy",
        code: "c",
        module: "m",
        takes: "WX",
        ..INTERPRETER
    },
    Interpreter {
        name: "python",
        code: "c",
        module: "m",
        takes: "WX",
        ..INTERPRETER
    },
    Interpreter {
        name: "ruby",
        code: "e",
        takes: "CEIr",
        attached: "FKTWix",
        ..INTERPRETER
    },
    Interpreter {
        name: "tclsh",
        ..INTERPRETER
    },
];

/// Programs whose output came from elsewhere or was encoded.
pub(super) const FETCHERS: &[&str] = &[
    "aria2c", "base32", "base64", "curl", "fetch", "http", "https", "nc", "ncat", "openssl",
    "wget", "xxd",
];

/// Words in inline code that delete files or start other programs.
pub(super) const CODE_MARKS: &[(&str, Risk)] = &[
    ("rmtree", Risk::Deletes),
    ("os.remove", Risk::Deletes),
    ("os.unlink", Risk::Deletes),
    (".unlink(", Risk::Deletes),
    ("rmsync", Risk::Deletes),
    ("unlinksync", Risk::Deletes),
    ("fs.rm", Risk::Deletes),
    ("rimraf", Risk::Deletes),
    ("removesync", Risk::Deletes),
    ("rm_rf", Risk::Deletes),
    ("rm -r", Risk::Deletes),
    ("rm -f", Risk::Deletes),
    ("os.system", Risk::Unseen),
    ("subprocess", Risk::Unseen),
    ("child_process", Risk::Unseen),
    ("execsync", Risk::Unseen),
    ("b64decode", Risk::Unseen),
    ("exec(", Risk::Unseen),
    ("eval(", Risk::Unseen),
    ("system(", Risk::Unseen),
];

/// Programs that pass on what a file holds.
pub(super) const READERS: &[&str] = &[
    "ack", "ag", "awk", "base32", "base64", "bat", "bzip2", "cat", "cp", "curl", "cut", "diff",
    "ditto", "egrep", "fgrep", "gawk", "gh", "git", "grep", "gzip", "head", "hexdump", "http",
    "jq", "less", "ln", "more", "mv", "nc", "ncat", "nl", "od", "openssl", "paste", "pbcopy", "rg",
    "rsync", "scp", "sed", "sftp", "socat", "sort", "strings", "tac", "tail", "tar", "uniq",
    "wget", "xxd", "yq", "zip",
];

/// Options that name a file or a folder to write to.
pub(super) struct Output {
    pub programs: &'static [&'static str],
    pub letters: &'static str,
    /// With their dashes.
    pub names: &'static [&'static str],
}

pub(super) const OUTPUTS: &[Output] = &[
    Output {
        programs: &["aria2c"],
        letters: "do",
        names: &["--dir", "--out"],
    },
    Output {
        programs: &["base32", "base64", "fetch", "gpg", "http", "https", "sort"],
        letters: "o",
        names: &["--output"],
    },
    Output {
        programs: &["curl"],
        letters: "Dco",
        names: &[
            "--cookie-jar",
            "--dump-header",
            "--etag-save",
            "--output",
            "--output-dir",
            "--stderr",
            "--trace",
            "--trace-ascii",
        ],
    },
    Output {
        programs: &["cp", "gcp", "ginstall", "gln", "gmv", "install", "ln", "mv"],
        letters: "t",
        names: &["--target-directory"],
    },
    Output {
        programs: &["bsdtar", "gtar", "tar"],
        letters: "C",
        names: &["--directory"],
    },
    Output {
        programs: &["7z", "7za"],
        letters: "o",
        names: &[],
    },
    Output {
        programs: &["openssl"],
        letters: "",
        names: &["-keyout", "-out"],
    },
    Output {
        programs: &["patch"],
        letters: "do",
        names: &["--directory", "--output"],
    },
    Output {
        programs: &["unzip"],
        letters: "d",
        names: &[],
    },
    Output {
        programs: &["wget"],
        letters: "OPao",
        names: &[
            "--append-output",
            "--directory-prefix",
            "--output-document",
            "--output-file",
            "--save-cookies",
        ],
    },
];

/// Programs that change every file they are given.
pub(super) const WRITERS: &[&str] = &[
    "chflags", "chgrp", "chmod", "chown", "code", "ed", "emacs", "ex", "mv", "nano", "nvim",
    "patch", "rm", "tee", "touch", "unlink", "vi", "vim",
];

/// Programs whose arguments are prose or patterns, not orders.
pub(super) const TALKERS: &[&str] = &[
    "ack", "ag", "echo", "egrep", "fgrep", "gh", "git", "glab", "grep", "man", "printf", "rg",
    "say", "tldr", "whatis", "which",
];

pub(super) const SYSTEM_PROGRAMS: &[(&str, Risk)] = &[
    ("at", Risk::RunsLater),
    ("batch", Risk::RunsLater),
    ("cryptsetup", Risk::Disk),
    ("csrutil", Risk::System),
    ("diskutil", Risk::Disk),
    ("dropdb", Risk::Database),
    ("dropuser", Risk::Database),
    ("fdisk", Risk::Disk),
    ("groupdel", Risk::System),
    ("halt", Risk::System),
    ("init", Risk::System),
    ("iptables", Risk::System),
    ("mkswap", Risk::Disk),
    ("networksetup", Risk::System),
    ("nft", Risk::System),
    ("nvram", Risk::System),
    ("op", Risk::Secret),
    ("osascript", Risk::Unseen),
    ("parted", Risk::Disk),
    ("pass", Risk::Secret),
    ("passwd", Risk::System),
    ("pfctl", Risk::System),
    ("poweroff", Risk::System),
    ("powershell", Risk::Unreadable),
    ("pwsh", Risk::Unreadable),
    ("reboot", Risk::System),
    ("secret-tool", Risk::Secret),
    ("security", Risk::Secret),
    ("sgdisk", Risk::Disk),
    ("shutdown", Risk::System),
    ("spctl", Risk::System),
    ("ssh-copy-id", Risk::Secret),
    ("telinit", Risk::System),
    ("tmutil", Risk::System),
    ("ufw", Risk::System),
    ("useradd", Risk::System),
    ("userdel", Risk::System),
    ("usermod", Risk::System),
    ("vault", Risk::Secret),
    ("wipefs", Risk::Disk),
];

/// Package managers and the words that change a public registry.
pub(super) const RUNNERS: &[(&str, &[&str])] = &[
    ("bun", &["publish"]),
    ("cargo", &["publish", "yank", "owner", "login"]),
    ("flit", &["publish"]),
    ("gem", &["push", "yank"]),
    ("hatch", &["publish"]),
    (
        "npm",
        &[
            "publish",
            "unpublish",
            "deprecate",
            "dist-tag",
            "owner",
            "access",
            "token",
        ],
    ),
    ("pnpm", &["publish"]),
    ("pod", &["trunk"]),
    ("poetry", &["publish"]),
    ("twine", &["upload"]),
    ("uv", &["publish"]),
    ("yarn", &["publish"]),
];

/// Targets of build tools that reach other people.
pub(super) const RUNNER_VERBS: &[&str] = &["deploy", "destroy", "publish", "release"];

pub(super) const CLOUD_PROGRAMS: &[&str] = &[
    "aws",
    "az",
    "bq",
    "cdk",
    "doctl",
    "eksctl",
    "firebase",
    "fly",
    "flyctl",
    "gcloud",
    "gsutil",
    "heroku",
    "helm",
    "helmfile",
    "hcloud",
    "netlify",
    "pulumi",
    "railway",
    "serverless",
    "sls",
    "supabase",
    "terraform",
    "terragrunt",
    "tofu",
    "vercel",
    "wrangler",
];

/// The first part of a verb counts too: `delete` stands for `delete-stack`.
pub(super) const CLOUD_VERBS: &[&str] = &[
    "--prod",
    "abandon",
    "add",
    "annotate",
    "apply",
    "attach",
    "autoscale",
    "cancel",
    "cordon",
    "create",
    "delete",
    "deploy",
    "deregister",
    "destroy",
    "detach",
    "disable",
    "drain",
    "edit",
    "enable",
    "expose",
    "force",
    "import",
    "install",
    "invoke",
    "label",
    "modify",
    "mv",
    "patch",
    "print-access-token",
    "print-identity-token",
    "promote",
    "publish",
    "purge",
    "push",
    "put",
    "rb",
    "reboot",
    "remove",
    "replace",
    "reset",
    "restart",
    "restore",
    "revoke",
    "rm",
    "rollback",
    "rsync",
    "scale",
    "send",
    "set-iam-policy",
    "start",
    "stop",
    "sync",
    "taint",
    "terminate",
    "undo",
    "uninstall",
    "up",
    "update",
    "upgrade",
];

pub(super) const DATABASE_PROGRAMS: &[&str] = &[
    "bq",
    "clickhouse",
    "clickhouse-client",
    "cqlsh",
    "duckdb",
    "mariadb",
    "mongo",
    "mongosh",
    "mycli",
    "mysql",
    "pgcli",
    "psql",
    "redis-cli",
    "sqlcmd",
    "sqlite3",
    "usql",
    "valkey-cli",
];

/// Words that empty a database on their own.
pub(super) const DATABASE_WORDS: &[&str] = &[
    "--force-reset",
    "FLUSHALL",
    "FLUSHDB",
    "db:drop",
    "db:purge",
    "db:reset",
    "flushall",
    "flushdb",
    "migrate:fresh",
    "migrate:reset",
];

pub(super) const DESTRUCTIVE_SQL: &[&str] = &[
    "drop column",
    "drop database",
    "drop index",
    "drop owned",
    "drop role",
    "drop schema",
    "drop table",
    "drop user",
    "drop view",
    "dropdatabase",
    "truncate table",
];

/// Words in the name of an MCP tool.
pub(super) const TOOL_VERBS: &[(&str, Risk)] = &[
    ("delete", Risk::Deletes),
    ("deploy", Risk::Deploys),
    ("destroy", Risk::Deletes),
    ("drop", Risk::Deletes),
    ("execute", Risk::Unseen),
    ("exec", Risk::Unseen),
    ("merge", Risk::Publishes),
    ("pay", Risk::Publishes),
    ("publish", Risk::Publishes),
    ("purge", Risk::Deletes),
    ("release", Risk::Publishes),
    ("remove", Risk::Deletes),
    ("revoke", Risk::System),
    ("send", Risk::Publishes),
    ("terminate", Risk::Deletes),
    ("transfer", Risk::Publishes),
    ("trash", Risk::Deletes),
    ("wipe", Risk::Deletes),
];
