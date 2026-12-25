//! Programs that start the program named in their arguments, as data.
//!
//! An option that is missing here is not harmful: the word behind it is then
//! read both as its value and as the program.

use super::args::Options;

pub(super) struct Wrapper {
    /// `env`, or with a word in between, `uv run`.
    pub names: &'static [&'static str],
    pub options: Options,
    /// Options whose value is a command line for a shell.
    pub text_letters: &'static str,
    pub text_names: &'static [&'static str],
    /// Words of its own in front of the program: `timeout 5 make`.
    pub own: usize,
    /// Joins its words and gives them to a shell.
    pub joins: bool,
    /// Starts the program once per found item.
    pub many: bool,
    /// Without a program it takes commands from its input.
    pub reads_commands: bool,
}

const NO_OPTIONS: Options = Options {
    takes: "",
    alone: "",
    long_takes: &[],
    long_alone: &[],
};

const PLAIN: Wrapper = Wrapper {
    names: &[],
    options: NO_OPTIONS,
    text_letters: "",
    text_names: &[],
    own: 0,
    joins: false,
    many: false,
    reads_commands: false,
};

/// `docker exec` and its relatives; the container is a word of their own.
pub(super) const IN_CONTAINER: Wrapper = Wrapper {
    options: Options {
        takes: "euw",
        alone: "ditT",
        long_takes: &["detach-keys", "env", "env-file", "index", "user", "workdir"],
        long_alone: &["detach", "interactive", "no-TTY", "privileged", "tty"],
    },
    own: 1,
    ..PLAIN
};

pub(super) const WRAPPERS: &[Wrapper] = &[
    Wrapper {
        names: &[
            "arch",
            "builtin",
            "busybox",
            "chronic",
            "cross-env",
            "nocorrect",
            "noglob",
            "nohup",
            "setarch",
            "setsid",
            "unbuffer",
        ],
        options: Options {
            alone: "cfpw",
            ..NO_OPTIONS
        },
        ..PLAIN
    },
    Wrapper {
        names: &["caffeinate"],
        options: Options {
            takes: "tw",
            alone: "dimsu",
            ..NO_OPTIONS
        },
        ..PLAIN
    },
    Wrapper {
        names: &["chroot"],
        options: Options {
            long_takes: &["groups", "userspec"],
            long_alone: &["skip-chdir"],
            ..NO_OPTIONS
        },
        own: 1,
        ..PLAIN
    },
    Wrapper {
        names: &["command"],
        options: Options {
            alone: "pvV",
            ..NO_OPTIONS
        },
        ..PLAIN
    },
    Wrapper {
        names: &["direnv exec"],
        own: 1,
        ..PLAIN
    },
    Wrapper {
        names: &["entr"],
        options: Options {
            alone: "acdnprsxz",
            ..NO_OPTIONS
        },
        ..PLAIN
    },
    Wrapper {
        names: &["env"],
        options: Options {
            takes: "CLPUu",
            alone: "0iv",
            long_takes: &["argv0", "chdir", "unset"],
            long_alone: &[
                "block-signal",
                "debug",
                "default-signal",
                "ignore-environment",
                "ignore-signal",
                "list-signal-handling",
                "null",
            ],
        },
        text_letters: "S",
        text_names: &["--split-string"],
        ..PLAIN
    },
    Wrapper {
        names: &["exec"],
        options: Options {
            takes: "a",
            alone: "cl",
            ..NO_OPTIONS
        },
        ..PLAIN
    },
    Wrapper {
        names: &["flock"],
        options: Options {
            takes: "Ew",
            alone: "Feonsuxv",
            long_takes: &["conflict-exit-code", "timeout", "wait"],
            long_alone: &[
                "close",
                "exclusive",
                "nb",
                "no-fork",
                "nonblock",
                "shared",
                "unlock",
                "verbose",
            ],
        },
        text_letters: "c",
        text_names: &["--command"],
        own: 1,
        ..PLAIN
    },
    Wrapper {
        names: &["ionice"],
        options: Options {
            takes: "Pcnpu",
            alone: "t",
            long_takes: &["class", "classdata"],
            long_alone: &["ignore"],
        },
        ..PLAIN
    },
    Wrapper {
        names: &["nice"],
        options: Options {
            takes: "n",
            long_takes: &["adjustment"],
            ..NO_OPTIONS
        },
        ..PLAIN
    },
    Wrapper {
        names: &["nix-shell"],
        text_names: &["--command", "--run"],
        ..PLAIN
    },
    // What runs a program of a package: npm and its relatives.
    Wrapper {
        names: &[
            "bun x",
            "bunx",
            "npm exec",
            "npx",
            "pnpm dlx",
            "pnpm exec",
            "pnpx",
            "yarn dlx",
            "yarn exec",
        ],
        options: Options {
            takes: "pw",
            alone: "qry",
            long_takes: &[
                "cache",
                "filter",
                "node-options",
                "package",
                "prefix",
                "registry",
                "userconfig",
                "workspace",
            ],
            long_alone: &[
                "bun",
                "ignore-existing",
                "no",
                "no-install",
                "offline",
                "parallel",
                "prefer-offline",
                "quiet",
                "recursive",
                "silent",
                "workspaces",
                "yes",
            ],
        },
        text_letters: "c",
        text_names: &["--call"],
        ..PLAIN
    },
    Wrapper {
        names: &["parallel"],
        options: Options {
            takes: "CDEIJLNPSWadjlns",
            alone: "0Xkmpqrtuvx",
            long_takes: &[
                "arg-file",
                "colsep",
                "delay",
                "env",
                "halt",
                "header",
                "jobs",
                "joblog",
                "load",
                "max-args",
                "max-procs",
                "results",
                "retries",
                "return",
                "sshlogin",
                "sshloginfile",
                "tmpdir",
                "timeout",
                "workdir",
            ],
            long_alone: &[
                "bar",
                "dry-run",
                "eta",
                "group",
                "keep-order",
                "lb",
                "line-buffer",
                "no-notice",
                "no-run-if-empty",
                "null",
                "pipe",
                "progress",
                "resume",
                "tag",
                "ungroup",
                "verbose",
                "will-cite",
            ],
        },
        joins: true,
        many: true,
        reads_commands: true,
        ..PLAIN
    },
    Wrapper {
        names: &["script"],
        options: Options {
            takes: "BEIOTmot",
            alone: "aefkpqr",
            ..NO_OPTIONS
        },
        text_letters: "c",
        text_names: &["--command"],
        own: 1,
        ..PLAIN
    },
    Wrapper {
        names: &["stdbuf"],
        options: Options {
            takes: "eio",
            long_takes: &["error", "input", "output"],
            ..NO_OPTIONS
        },
        ..PLAIN
    },
    Wrapper {
        names: &["strace"],
        options: Options {
            takes: "EIOPSUXabeopsu",
            alone: "CDFYTcdfhiknqrtvwxyz",
            ..NO_OPTIONS
        },
        ..PLAIN
    },
    Wrapper {
        names: &["taskset"],
        options: Options {
            alone: "acp",
            ..NO_OPTIONS
        },
        own: 1,
        ..PLAIN
    },
    Wrapper {
        names: &["time"],
        options: Options {
            takes: "fo",
            alone: "Vahlpqv",
            long_takes: &["format", "output"],
            long_alone: &["append", "portability", "quiet", "verbose"],
        },
        ..PLAIN
    },
    Wrapper {
        names: &["gtimeout", "timeout"],
        options: Options {
            takes: "ks",
            alone: "fpv",
            long_takes: &["kill-after", "signal"],
            long_alone: &["foreground", "preserve-status", "verbose"],
        },
        own: 1,
        ..PLAIN
    },
    // What runs a program of a Python or Ruby project.
    Wrapper {
        names: &[
            "bundle exec",
            "conda run",
            "dotenv",
            "doppler run",
            "hatch run",
            "mise exec",
            "mise x",
            "pdm run",
            "pipenv run",
            "poetry run",
            "rye run",
            "uv run",
            "uvx",
        ],
        options: Options {
            takes: "CPfimnpw",
            alone: "Uqsv",
            long_takes: &[
                "cache-dir",
                "config-file",
                "config-setting",
                "default-index",
                "directory",
                "env-file",
                "exclude-newer",
                "extra",
                "extra-index-url",
                "find-links",
                "from",
                "group",
                "index",
                "index-strategy",
                "index-url",
                "link-mode",
                "module",
                "no-extra",
                "no-group",
                "only-group",
                "package",
                "prerelease",
                "project",
                "python",
                "python-platform",
                "resolution",
                "with",
                "with-editable",
                "with-requirements",
            ],
            long_alone: &[
                "active",
                "all-extras",
                "all-groups",
                "all-packages",
                "dev",
                "exact",
                "frozen",
                "isolated",
                "locked",
                "managed-python",
                "native-tls",
                "no-cache",
                "no-config",
                "no-dev",
                "no-env-file",
                "no-progress",
                "no-project",
                "no-sync",
                "offline",
                "only-dev",
                "quiet",
                "refresh",
                "reinstall",
                "script",
                "upgrade",
                "verbose",
            ],
        },
        ..PLAIN
    },
    // Many of their options may stand without a value; both readings are taken.
    Wrapper {
        names: &["fakeroot", "nsenter", "systemd-run", "unshare"],
        ..PLAIN
    },
    Wrapper {
        names: &["watch"],
        options: Options {
            takes: "nqs",
            alone: "Cbcdegprtwx",
            long_takes: &["equexit", "interval", "shotsdir"],
            long_alone: &[
                "beep",
                "chgexit",
                "color",
                "differences",
                "errexit",
                "exec",
                "no-color",
                "no-rerun",
                "no-title",
                "no-wrap",
                "precise",
            ],
        },
        joins: true,
        ..PLAIN
    },
    Wrapper {
        names: &["xargs"],
        options: Options {
            takes: "EIJLPRSadns",
            alone: "0eiloprtx",
            long_takes: &[
                "arg-file",
                "delimiter",
                "max-args",
                "max-chars",
                "max-procs",
                "process-slot-var",
            ],
            long_alone: &[
                "eof",
                "exit",
                "interactive",
                "max-lines",
                "no-run-if-empty",
                "null",
                "open-tty",
                "replace",
                "show-limits",
                "verbose",
            ],
        },
        many: true,
        ..PLAIN
    },
];

/// Programs that take commands in more ways than are worth listing.
pub(super) const CARRIERS: &[&str] = &[
    "byobu",
    "concurrently",
    "hyperfine",
    "screen",
    "tmux",
    "zellij",
];

/// The options of `ssh`. All of them are here, so none is unclear.
pub(super) const SSH: Options = Options {
    takes: "BDEFIJLOPQRSWbceilmopw",
    alone: "46ACGKMNTVXYafgknqstvxy",
    long_takes: &[],
    long_alone: &[],
};
