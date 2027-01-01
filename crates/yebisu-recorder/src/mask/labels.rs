//! Values that only the words before them give away, as programs, files and
//! people write them outside Japan. r1 knows `label: value` where the label is
//! one word; here are the labels with blanks, the short ones, and the forms
//! that have no colon.

use super::{
    shape,
    t1::{Rule, Shape, always, is_literal, is_mixed, is_no_remark, value},
};
use std::ops::Range;

/// Keys with a word that says that nobody may see them.
macro_rules! key {
    () => {
        r"(?:api|access|auth(?:entication|orization)?|private|secret|sign(?:ing)?|encrypt(?:ion)?|account|licen[cs]e|session|master|root|(?:pre-?)?shared|service|client|webhook|deploy|recovery|security|activation|product|storage|admin|consumer|project|personal)[ _-]?(?:access[ _-]?|api[ _-]?|secret[ _-]?)?key"
    };
}

/// Short names of a password, alone or as the last part of a longer name.
macro_rules! pass {
    () => {
        r"(?:(?:^|[^A-Za-z0-9])(?:pass|passwd|password|passphrase|passcode|pwd|pw)|(?-i:[a-z](?:Pass|Passwd|Password|Pwd|PW)))"
    };
}

/// From a label to its value: `"key" : `, `Key [None]: `, `key is `.
macro_rules! is {
    () => {
        r#"["'`]?[ \t]*(?:(?:\[[^\]\n]{0,20}\]|\([^)\n]{0,20}\))[ \t]*)?(?:[:=：＝→]|(?-u:\b)is(?-u:\b))[ \t　]*"#
    };
}

/// A value in quotes, blanks included, or one word.
macro_rules! word {
    () => {
        r#"(?:"((?:[^"\\\n]|\\.){4,200})"|'([^'\n]{4,200})'|`([^`\n]{4,200})`|([^\s"'`<(\[{][^\s"'`]{3,}))"#
    };
}

/// The name of a variable that holds a secret.
macro_rules! name {
    () => {
        r"(?i:[a-z0-9_]*(?:key|token|secret|pass|password|passwd|passphrase|pwd|pat|auth|cookie|credentials?|dsn|pin|otp))"
    };
}

/// A key that nobody reads out: long, mixed, no words.
fn is_key(line: &str, at: &Range<usize>) -> bool {
    let text = value(line, at);
    let lower = text.to_ascii_lowercase();
    text.len() >= 8
        && is_mixed(line, at)
        && !["sha1:", "sha256:", "sha512:", "md5:", "id_"]
            .iter()
            .any(|start| lower.starts_with(start))
        && (shape::is_no_word(text) || text.len() >= 40)
}

/// base64 of `user:password`.
fn is_login(line: &str, at: &Range<usize>) -> bool {
    shape::decoded(value(line, at)).is_some_and(|text| text.contains(':') || text.contains('\0'))
}

fn is_random(line: &str, at: &Range<usize>) -> bool {
    shape::is_random(value(line, at))
}

/// `host:5432:database:user:password`, not `file:12:5:warning:text`.
fn is_database_login(line: &str, at: &Range<usize>) -> bool {
    let start = line[..at.start]
        .rfind(char::is_whitespace)
        .map_or(0, |at| at + 1);
    let mut fields = line[start..at.start].split(':');
    let host = fields.next().unwrap_or_default();
    let database = fields.nth(1).unwrap_or_default();
    !host.contains('/') && !database.bytes().all(|byte| byte.is_ascii_digit()) && is_mixed(line, at)
}

pub(super) const RULES: &[Rule] = &[
    Rule {
        kind: "labelled-key",
        shape: Shape::Labelled,
        anchors: &["key~"],
        pattern: concat!(
            r"(?i)",
            key!(),
            is!(),
            r#"["'`]?([^\s"'`,;&<>(){}\[\]|]{6,})"#
        ),
        accept: is_key,
    },
    Rule {
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &[
            "pass~",
            "passwd~",
            "password~",
            "passphrase~",
            "passcode~",
            "pwd~",
            "pw~",
        ],
        pattern: concat!(r"(?i)", pass!(), is!(), word!()),
        accept: is_mixed,
    },
    Rule {
        // The whole rest of the line: a passphrase has blanks.
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &["password~", "passphrase~", "passcode~"],
        pattern: r"(?i)(?:^|[^\w-])pass(?:word|phrase|code)[ \t]{0,4}(?:\[[^\]\n]{0,40}\][ \t]{0,4})?[:=][ \t]{0,4}([^\s:=<$\[(*{][^\n]{0,200}?)(?:[ \t]{2,}|[ \t]*$)",
        accept: is_no_remark,
    },
    Rule {
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &[
            "pass~",
            "passwd~",
            "password~",
            "passphrase~",
            "passcode~",
            "pwd~",
        ],
        pattern: r#"(?i)["'][a-z0-9_. -]{0,40}(?:passw(?:or)?d|passphrase|passcode|pwd|pass)["'][ \t]{0,8}[:=][ \t]{0,8}(?:"((?:[^"\\\n]|\\.){4,200})"|'((?:[^'\\\n]|\\.){4,200})')"#,
        accept: is_literal,
    },
    Rule {
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &["password ", "passphrase ", "passwd ", "passcode "],
        pattern: concat!(
            r"(?i)(?:^|[^\w-])pass(?:word|phrase|wd|code)[ \t]+(?:(?:for|of)[ \t]+[^\s:]{1,64}[ \t]*)?(?:[:=]|is|was|to)[ \t]*",
            word!()
        ),
        accept: is_mixed,
    },
    Rule {
        // A table of names and values, `.netrc` over several lines.
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &["passw", "secret", "token", "key ", "passphrase"],
        pattern: r"(?i)^[ \t]*(?:password|passwd|passphrase|secret|token|(?:api|access|secret|private)[ _-]?(?:access[ _-]?)?key)[ \t]+(\S{6,})[ \t]*$",
        accept: is_mixed,
    },
    Rule {
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &["login"],
        pattern: r"(?i)(?-u:\b)login[ \t]+\S+[ \t]+(?:account[ \t]+\S+[ \t]+)?password[ \t]+(\S{4,})",
        accept: is_no_remark,
    },
    Rule {
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &[":5432:", ":5433:", ":6432:", ":*:"],
        pattern: r"(?:^|[ \t])[^\s:]+:(?:5432|5433|6432|\*):[^\s:]+:[^\s:]+:(\S{4,})",
        accept: is_database_login,
    },
    Rule {
        kind: "env-secret",
        shape: Shape::Labelled,
        anchors: &["set ", "setenv ", "env "],
        pattern: concat!(
            r"(?:^|[^\w-])(?:set[ \t]+(?:-{1,2}[A-Za-z]+[ \t]+){1,4}|setenv[ \t]+|ENV[ \t]+)",
            name!(),
            r#"[ \t]+(?:"([^"$\n][^"\n]{3,200})"|'([^'\n]{4,200})'|([^\s"'$<(-][^\s"']{3,}))"#
        ),
        accept: is_no_remark,
    },
    Rule {
        kind: "env-secret",
        shape: Shape::Labelled,
        anchors: &["$env:"],
        pattern: concat!(
            r"(?i)\$env:",
            name!(),
            r#"[ \t]*=[ \t]*(?:"([^"$\n][^"\n]{3,200})"|'([^'\n]{4,200})'|([^\s"'$<(][^\s"']{3,}))"#
        ),
        accept: is_no_remark,
    },
    Rule {
        kind: "env-secret",
        shape: Shape::Labelled,
        anchors: &[
            "key=",
            "_pwd=",
            "_pass=",
            "passphrase=",
            "_dsn=",
            "_auth=",
            "_cookie=",
            "_pat=",
            "_pin=",
            "_otp=",
            "_signature=",
            "secret=",
            "token=",
            "password=",
            "passwd=",
            "credential=",
            "credentials=",
        ],
        pattern: r#"(?:^|[ \t;"'(])[A-Z][A-Z0-9_]{0,60}(?:_KEY|_PWD|_PASS|_PASSPHRASE|_DSN|_AUTH|_COOKIE|_PAT|_PIN|_OTP|_SIGNATURE|SECRET|TOKEN|PASSWORD|PASSWD|_CREDENTIALS?)=(?:"([^"$<][^"\n]{5,})|'([^'$<][^'\n]{5,})|([^\s"'$<(][^\s"']{5,}))"#,
        accept: always,
    },
    Rule {
        // A registry's login: `"auth": "<base64 of user:password>"`.
        kind: "encoded-login",
        shape: Shape::Labelled,
        anchors: &["auth\"", "auth'", "_auth", "basic"],
        pattern: r#"(?i)(?:["']_?auth["'][ \t]*[:=][ \t]*["']|_auth[ \t]*=[ \t]*["']?|(?-u:\b)basic[ \t]+)([a-z0-9+/_-]{8,}={0,2})"#,
        accept: is_login,
    },
    Rule {
        // The secret numbers of a JSON web key.
        kind: "web-key",
        shape: Shape::Labelled,
        anchors: &[
            "\"d\"", "\"p\"", "\"q\"", "\"k\"", "\"dp\"", "\"dq\"", "\"qi\"", "'d'", "'k'",
        ],
        pattern: r#"["'](?:d|p|q|k|dp|dq|qi)["'][ \t]*:[ \t]*["']([A-Za-z0-9_-]{32,})["']"#,
        accept: is_random,
    },
    Rule {
        // crypt(3) and its relatives, as in /etc/shadow.
        kind: "password-hash",
        shape: Shape::Known,
        anchors: &[
            "$1$", "$5$", "$6$", "$7$", "$y$", "$gy$", "$sm3$", "$2a$", "$2b$", "$2x$", "$2y$",
            "$argon2", "$scrypt$", "$pbkdf2",
        ],
        pattern: concat!(
            r"\$(?:1|5|6|7|y|gy|sm3)\$(?:[A-Za-z0-9=,]{1,24}\$)?[./A-Za-z0-9]{0,64}\$[./A-Za-z0-9]{20,}",
            r#"|\$2[abxy]\$[0-9]{2}\$[./A-Za-z0-9]{50,}|\$(?:argon2(?:id|i|d)|scrypt|pbkdf2[a-z0-9-]*)\$[^\s:"']{20,}"#,
        ),
        accept: always,
    },
    Rule {
        kind: "seed-phrase",
        shape: Shape::Labelled,
        anchors: &["phrase", "mnemonic", "seed", "recovery"],
        pattern: r#"(?i)(?:seed|mnemonic|recovery|secret|backup)(?:[ _-]?(?:phrase|words?|seed|code))?["']?[ \t]*(?:[:=]|is)[ \t]*["']?((?-i:(?:[a-z]{3,8}[ ,]{1,2}){11,23}[a-z]{3,8}))"#,
        accept: always,
    },
    Rule {
        // The secret half of a pair whose first half is known.
        kind: "aws-secret",
        shape: Shape::Known,
        anchors: &["akia", "asia"],
        pattern: r"(?:AKIA|ASIA)[A-Z0-9]{16}[^A-Za-z0-9/+=]{1,8}([A-Za-z0-9/+]{40,44})(?:[^A-Za-z0-9/+=]|$)",
        accept: always,
    },
    Rule {
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &[
            "passwort",
            "kennwort",
            "mot de passe",
            "contrase",
            "senha",
            "wachtwoord",
            "hasło",
            "ароль",
            "密码",
            "密碼",
            "口令",
            "비밀번호",
            "암호",
        ],
        pattern: concat!(
            r"(?i)(?:passwort|kennwort|mot de passe|contrase(?:ñ|n)a|senha|wachtwoord|hasło|пароль|密码|密碼|口令|비밀번호|암호)",
            r#"["']?[ \t　]{0,4}(?:[:=：＝→]|ist|est|es|是|为|為)[ \t　]{0,4}"#,
            word!()
        ),
        accept: is_mixed,
    },
    Rule {
        kind: "otp",
        shape: Shape::Labelled,
        anchors: &["pin"],
        pattern: r"(?-u:\b)PIN(?: code)?[ \t]{0,4}[:=][ \t]{0,4}([0-9]{4,8})(?-u:\b)",
        accept: always,
    },
    Rule {
        kind: "otp",
        shape: Shape::Labelled,
        anchors: &["otp", "2fa", "mfa", "code", "password", "pin"],
        pattern: r"(?i)(?-u:\b)(?:otp|2fa|mfa|totp|(?:one[- ]time|verification|device|user|login|pairing|security|auth(?:entication)?|confirmation|recovery|backup)[ -](?:pass)?(?:code|password|pin)s?)(?-u:\b)[^\n0-9A-Za-z]{0,6}(?:is|:|=)?[^\n0-9A-Za-z]{0,6}([0-9]{3}[ -]?[0-9]{3,5}|[A-Z0-9]{4}-[A-Z0-9]{4}(?:-[A-Z0-9]{4})*)(?-u:\b)",
        accept: always,
    },
];

/// The same at the end of a line, where the cursor stands right behind the
/// value: somebody is typing it.
pub(super) const TYPED: &[&str] = &[
    concat!(
        r"(?i)(?:^|[^A-Za-z0-9_.-])(?:",
        r"[A-Za-z0-9_.-]{0,40}(?:secret|token|passw(?:or)?d|credential|private)[A-Za-z0-9_.-]{0,40}|",
        r"[A-Za-z0-9_.-]{0,40}",
        key!(),
        r")",
        is!(),
        r#"["']?([^\s"'`,;&$<(\[{][^\s"'`,;&]*)$"#,
    ),
    concat!(
        r"(?i)",
        pass!(),
        is!(),
        r#"["']?([^\s"'`$<(\[{/~.][^\s"'`]*)$"#
    ),
    r"(?i)(?:^|[^\w-])pass(?:word|phrase|code)(?:[ \t]+(?:for|of)[ \t]+[^\s:]+)?[ \t]{0,4}(?:\[[^\]\n]{0,40}\][ \t]{0,4})?[:=][ \t]{0,4}([^\s:=<$\[(*{].*)$",
    r#"(?i)(?-u:\b)authorization["']?[ \t]{0,16}[:=][ \t]{0,16}["']?[a-z0-9-]{1,20}[ \t]+([^\s"']+)$"#,
    r#"(?:^|[ \t;"'(])[A-Z][A-Z0-9_]{0,60}(?:_KEY|_PWD|_PASS|_PASSPHRASE|_DSN|_AUTH|_PAT|_PIN|_OTP)=["']?([^\s"'$<(][^\s"']*)$"#,
    concat!(
        r"(?:^|[^\w-])(?:set[ \t]+(?:-{1,2}[A-Za-z]+[ \t]+){1,4}|setenv[ \t]+)",
        name!(),
        r#"[ \t]+["']?([^\s"'$<(-][^\s"']*)$"#
    ),
    r"(?i)(?:passwort|kennwort|mot de passe|contrase(?:ñ|n)a|senha|пароль|密码|密碼|비밀번호)[ \t　]{0,4}[:=：＝][ \t　]{0,4}(\S+)$",
];

#[cfg(test)]
#[path = "labels_tests.rs"]
mod tests;
