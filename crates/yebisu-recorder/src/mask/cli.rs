//! Passwords as arguments. Most programs name the flag; some have a letter of
//! their own, and only the name of the program tells what it means.

use super::t1::{Rule, Shape, is_no_remark};

/// An argument: in quotes with its blanks, or one word that no shell expands.
macro_rules! argument {
    () => {
        r#"(?:"([^"$\n][^"\n]{3,200})"|'([^'\n]{4,200})'|([^\s"'<>$\[{(-][^\s"']{3,}))"#
    };
}

/// Flags that every program means the same by.
macro_rules! flag {
    () => {
        r#"(?i)(?:^|[\s"'`(])--?(?:[a-z0-9-]{0,30}-)?(?:password|passwd|pass|token|secret|api-?key|access-key|secret-key|auth-key|passphrase)[ \t=]"#
    };
}

/// Not over the end of the command.
macro_rules! more {
    () => {
        r"(?-u:\b)[^\n|;&]*?"
    };
}

pub(super) const RULES: &[Rule] = &[
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &[
            "-pass",
            "-token",
            "-secret",
            "-api",
            "-access-key",
            "-auth-key",
        ],
        pattern: concat!(flag!(), argument!()),
        accept: is_no_remark,
    },
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["curl", "wget", "http ", "xh "],
        pattern: r#"(?-u:\b)(?:curl|wget|https?|xh)(?-u:\b)[^\n]*?\s(?:-u|--user|-U|--proxy-user|-a|--auth)[ =]?(?:"[^\s:"$]+:([^"$\n]{4,200})"|'[^\s:']+:([^'\n]{4,200})'|[^\s:"'$]+:([^\s"'$]{4,}))"#,
        accept: is_no_remark,
    },
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["mysql", "mariadb"],
        pattern: r#"(?-u:\b)(?:mysql|mariadb)(?:dump|admin|import|check|show|-dump|-admin)?(?-u:\b)[^\n]*?\s["']?-p(?:"([^"$\n]{4,200})"|'([^'\n]{4,200})'|([^\s"'$-][^\s"']{3,}))"#,
        accept: is_no_remark,
    },
    Rule {
        // The value stands behind the letter `p`, with a blank or without.
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["sshpass", "login", "mongo", "7z", "cqlsh", "rar "],
        pattern: concat!(
            r"(?-u:\b)(?:sshpass|(?:docker|podman|nerdctl|buildah|skopeo|helm|crane|oras|regctl|az|cf|oc|ibmcloud)[^\n|;&]*?(?-u:\b)login|mongo(?:sh|dump|restore|export|import|stat|top|files)?|7z[azrs]?|cqlsh|(?:un)?rar)",
            more!(),
            r#"[ \t]["']?-h?p[ \t=]?"#,
            argument!()
        ),
        accept: is_no_remark,
    },
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["redis-cli", "valkey-cli", "ldap", "sqlcmd", "bcp ", "zip "],
        pattern: concat!(
            r"(?-u:\b)(?:(?:redis|valkey)-cli",
            more!(),
            r"[ \t]-a|ldap(?:search|modify|add|delete|passwd|whoami|compare)",
            more!(),
            r"[ \t]-w|(?:sqlcmd|bcp|(?:un)?zip)",
            more!(),
            r"[ \t]-P)[ \t]?",
            argument!()
        ),
        accept: is_no_remark,
    },
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["pass:"],
        pattern: r#"[ \t]-pass(?:in|out)?[ \t]+["']?pass:([^\s"']+)"#,
        accept: is_no_remark,
    },
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["--from-literal"],
        pattern: r#"--from-literal[= \t]+(?:"[^\s="]+=([^"$\n]{4,200})"|'[^\s=']+=([^'\n]{4,200})'|[^\s="']+=["']?([^\s"'$]{4,}))"#,
        accept: is_no_remark,
    },
    Rule {
        // echo password | sudo -S
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["echo ", "printf "],
        pattern: concat!(
            r"(?-u:\b)(?:echo|printf)[ \t]+(?:-[neE]+[ \t]+)?",
            argument!(),
            r"[ \t]*\|[ \t]*(?:sudo[^\n|]*?[ \t]-[A-Za-z]*S(?-u:\b)|[^\n|]*?--(?:[a-z-]*stdin|with-token|passphrase-fd)|(?:sudo[ \t]+)?(?:cryptsetup|passwd|chpasswd|smbpasswd))"
        ),
        accept: is_no_remark,
    },
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["htpasswd", "smbclient", "smbmap", "rpcclient"],
        pattern: r#"(?-u:\b)(?:htpasswd[ \t]+-[A-Za-z]*b[A-Za-z]*[ \t]+\S+[ \t]+\S+[ \t]+|(?:smbclient|smbmap|rpcclient)[^\n|;&]*?[ \t]-U[ \t]?["']?[^\s%"']+%)["']?([^\s"'$]{4,})"#,
        accept: is_no_remark,
    },
];

/// A flag, and the cursor right behind its value.
pub(super) const TYPED: &[&str] = &[concat!(flag!(), r#"["']?([^\s"'<>$\[{(-][^\s"']*)$"#)];
