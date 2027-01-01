//! Rule set `t2`: what terminals show and session records do not, and the
//! places where r1 looks away. A pattern masks its first group that took part,
//! or the whole match when it has none.
//!
//! `anchors` are lower case; a line that has none of them, in any case, cannot
//! match, and the pattern is not tried on it. Here are the values that have a
//! form of their own; `vendors` has those with a prefix, `labels`, `cli` and
//! `ja` those that the words around them give away.

use super::{cli, ja, labels, page::is_frame, paths, shape, vendors};
use std::ops::Range;

/// How far a value is trusted to be a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    /// Its own form gives it away: it is looked for everywhere from then on.
    Known,
    /// Only the words before it say so.
    Labelled,
}

pub(super) struct Rule {
    pub kind: &'static str,
    pub shape: Shape,
    pub anchors: &'static [&'static str],
    pub pattern: &'static str,
    /// The last word on a match: the line and where the value is in it.
    pub accept: fn(&str, &Range<usize>) -> bool,
}

pub(super) fn always(_: &str, _: &Range<usize>) -> bool {
    true
}

pub(super) fn value<'a>(line: &'a str, at: &Range<usize>) -> &'a str {
    line.get(at.clone()).unwrap_or_default()
}

/// A short piece after a vendor's prefix is a token that was cut, not a word:
/// `ghp_a1B2…` but not `npm_config`.
pub(super) fn is_cut_token(line: &str, at: &Range<usize>) -> bool {
    let text = value(line, at);
    let secret = &text[public_prefix(text).min(text.len())..];
    // An AWS key has no small letters, and neither has `ASIAPACIFIC`.
    let capitals = !text.starts_with("AKIA") && !text.starts_with("ASIA");
    secret
        .bytes()
        .any(|byte| byte.is_ascii_digit() || (capitals && byte.is_ascii_uppercase()))
}

/// `host:8080/@scope` is a port and a path, not a password.
fn is_no_port(line: &str, at: &Range<usize>) -> bool {
    if line
        .get(at.end..)
        .is_some_and(|rest| rest.starts_with("@sha256:"))
    {
        return false; // docker://image:tag@digest
    }
    let text = value(line, at);
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    digits == 0 || digits > 5 || !matches!(text.as_bytes().get(digits), None | Some(b'/' | b'?'))
}

/// `Password: required` says something about a password.
pub(super) fn is_no_remark(line: &str, at: &Range<usize>) -> bool {
    const REMARKS: &[&str] = &[
        "required",
        "incorrect",
        "invalid",
        "none",
        "null",
        "true",
        "false",
        "string",
        "option",
        "self",
        "not ",
        "the ",
        "must ",
        "is ",
        "enter",
        "your",
        "redacted",
        "undefined",
        "optional",
        "expired",
        "updated",
        "changed",
        "missing",
        "&",
        "***",
    ];
    let text = value(line, at).to_lowercase();
    text.chars().count() >= 4 && !REMARKS.iter().any(|remark| text.starts_with(remark))
}

/// What stands in quotes behind the name of a password, and is neither a type,
/// nor a variable, nor what a form calls the field.
pub(super) fn is_literal(line: &str, at: &Range<usize>) -> bool {
    let text = value(line, at);
    let lower = text.to_lowercase();
    let digit = text.bytes().any(|byte| byte.is_ascii_digit());
    is_no_remark(line, at)
        && !["$", "<", "{", "%", "@", "process.", "env"]
            .iter()
            .any(|start| lower.starts_with(start))
        && !["text", "hidden", "varchar", "pass"].contains(&lower.as_str())
        && (digit || !(lower.contains("passw") || lower.contains("passphrase")))
        && (digit || text.is_ascii())
}

/// A word that nobody writes about a password: letters with a digit or a sign
/// among them, and neither a path, an address, a file, a measure nor code.
pub(super) fn is_mixed(line: &str, at: &Range<usize>) -> bool {
    let text = value(line, at).trim_end_matches([',', ';', '.', ')', ']', '}', '"', '\'']);
    if !is_no_remark(line, at) || text.len() < 4 || shape::is_measure(text) {
        return false;
    }
    let letters = text.bytes().filter(u8::is_ascii_alphabetic).count();
    let signs = text
        .bytes()
        .any(|byte| byte.is_ascii_digit() || b"!@#$%^&*~?+".contains(&byte));
    // `get_pw_entry(&mut buf)` and `Output<Sha512>` are code.
    let call = text.split_once(['(', '<']).is_some_and(|(name, _)| {
        name.len() >= 2
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_.:!".contains(&byte))
    });
    // A passphrase in quotes; the label alone has to do.
    let spaced = text.contains(' ');
    !call
        && (spaced || (letters >= 2 && signs))
        && ![
            "/", "~", "./", "../", "$", "<", "{", "%", "(", "[", "-", "#", "*", "&", "id_",
        ]
        .iter()
        .any(|start| text.starts_with(start))
        && ![
            "://", "::", "()", "->", "${", "=>", "\\", ".rs", ".pem", ".json", ".md", ".key",
        ]
        .iter()
        .any(|part| text.contains(part))
}

/// `トークン: 12,345` counts tokens.
pub(super) fn is_no_amount(line: &str, at: &Range<usize>) -> bool {
    let text = value(line, at);
    let number = text
        .bytes()
        .all(|byte| byte.is_ascii_digit() || b",.".contains(&byte));
    !number || (text.len() >= 6 && !text.contains([',', '.']))
}

fn is_random(line: &str, at: &Range<usize>) -> bool {
    shape::is_random(value(line, at))
}

/// Length of the part of a token that everybody knows. Fragments of it are not
/// looked for: every JSON Web Token begins alike.
pub(super) fn public_prefix(token: &str) -> usize {
    if token.starts_with("eyJ") {
        return token.find('.').map_or(token.len(), |dot| dot + 4);
    }
    if token.starts_with("AKIA") || token.starts_with("ASIA") {
        return 4;
    }
    vendors::prefix_of(token).unwrap_or_else(|| {
        // Like the ones that are known.
        token
            .bytes()
            .take(7)
            .position(|byte| byte == b'_' || byte == b'-')
            .map_or(0, |at| at + 1)
    })
}

/// What can stand between a label and its value. An anchor that ends in `~` is
/// a label, and stands for itself with each of these.
pub(super) const SIGNS: &[&str] = &[
    ":", "=", "\"", "'", "`", " :", " =", " [", " (", " is", "：", "＝", "→",
];

/// The anchor of tokens that only two dots give away.
pub(super) const DOTTED: &str = "two dots";

const FORMS: &[Rule] = &[
    Rule {
        kind: "vendor-token",
        shape: Shape::Known,
        anchors: &["akia", "asia"],
        // A digit before it can be the end of a time.
        pattern: r"(?:^|[^A-Za-z]|\\[nrt])((?:AKIA|ASIA)[A-Z0-9]{16})(?-u:\b)",
        accept: always,
    },
    Rule {
        kind: "vendor-token",
        shape: Shape::Known,
        anchors: &["akia", "asia", "eyjhbgcioi", "eyj0exaioi", "eyjrawqioi"],
        pattern: r"(?-u:\b)((?:AKIA|ASIA)[A-Z0-9]{6,}|eyJ(?:hbGciOi|0eXAiOi|raWQiOi)[A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]*){0,2})",
        accept: is_cut_token,
    },
    Rule {
        // The end of a token whose middle was left out: `sk-…Lz8Xc7Vb6Nm5`.
        kind: "vendor-token",
        shape: Shape::Known,
        anchors: &[
            "sk-",
            "ghp_",
            "gho_",
            "ghs_",
            "github_pat_",
            "xoxb-",
            "xoxp-",
            "glpat-",
            "akia",
        ],
        pattern: r"(?-u:\b)(?:sk-|gh[pos]_|github_pat_|xox[bp]-|glpat-|AKIA)[A-Za-z0-9_-]{0,40}(?:\.{2,}|…|\*{2,}|•{2,})([A-Za-z0-9_-]{8,})",
        accept: is_cut_token,
    },
    Rule {
        kind: "vendor-token",
        shape: Shape::Known,
        anchors: &[
            "eyj",
            ":aa",
            "re_",
            ".atlasv1.",
            "v1.0-",
            "aaaaaaaaaaaaaaaaaa",
        ],
        pattern: concat!(
            r"(?:(?-u:\b)|\\[nrt])(",
            r"[0-9]{8,10}:AA[A-Za-z0-9_-]{33}",
            r"|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            r"|re_[A-Za-z0-9]{8}_[A-Za-z0-9]{20,}",
            r"|[A-Za-z0-9]{14}\.atlasv1\.[A-Za-z0-9_-]{40,}",
            // An origin key of Cloudflare.
            r"|v1\.0-[0-9a-f]{24}-[0-9a-f]{60,}",
            // Twitter's: bytes that are nearly all zero, then a percent-encoded pair.
            r"|A{18,24}[A-Za-z0-9]{2,8}A{5,9}[A-Za-z0-9%]{20,60}%3D[A-Za-z0-9]{40,}",
            r")",
        ),
        accept: always,
    },
    Rule {
        // A bot of Discord: its number, a time and a signature.
        kind: "vendor-token",
        shape: Shape::Known,
        anchors: &[DOTTED],
        pattern: r"(?-u:\b)([MNO][A-Za-z0-9_-]{22,28}\.[A-Za-z0-9_-]{6}\.[A-Za-z0-9_-]{27,})",
        accept: always,
    },
    Rule {
        // `-----BEGIN ` in base64, as kubectl prints it. What a certificate and
        // a public key begin with is told apart.
        kind: "encoded-key",
        shape: Shape::Known,
        anchors: &["ls0tls1crudjti"],
        pattern: r"LS0tLS1CRUdJTi[A-Za-z0-9+/_-]+={0,2}",
        accept: |line, at| shape::encodes_key(value(line, at)),
    },
    Rule {
        kind: "webhook",
        shape: Shape::Known,
        anchors: &["hooks.slack.com/", "/api/webhooks/"],
        pattern: r"(?:hooks\.slack\.com/(?:services|workflows|triggers)|discord(?:app)?\.com/api/webhooks)/([A-Za-z0-9/_-]{10,})",
        accept: always,
    },
    Rule {
        kind: "url-credential",
        shape: Shape::Known,
        anchors: &["://"],
        pattern: r"(?i)(?-u:\b)[a-z][a-z0-9+.-]{0,31}://(?::([^\s/@]+)|([^\s/:@]{20,})|[^\s/:@]{1,64}:([^\s@]{1,256}(?:@[^\s@]{1,64})?))@[a-z0-9\[]",
        accept: is_no_port,
    },
    Rule {
        kind: "url-query",
        shape: Shape::Labelled,
        anchors: &[
            "sig=",
            "signature=",
            "code=",
            "key=",
            "auth=",
            "credential=",
        ],
        pattern: r#"(?i)[?&](?:sig|signature|code|key|auth|x-amz-signature|x-goog-signature|x-amz-credential)=([^&\s"'<>]{12,})"#,
        accept: always,
    },
    Rule {
        // Whoever has the link is let in: `/reset?t=…`, `/invite/…`.
        kind: "url-ticket",
        shape: Shape::Labelled,
        anchors: &[
            "reset", "invit", "magic", "verif", "confirm", "activat", "login", "signin", "sign-in",
            "onetime", "one-time", "unlock", "ticket",
        ],
        pattern: r#"(?i)https?://[^\s"'<>]{0,200}?(?:reset|invit|magic|verif|confirm|activat|log-?in|sign-?in|one-?time|unlock|ticket)[^\s"'<>]{0,80}?[/=]([a-z0-9_~-]{16,})"#,
        accept: is_random,
    },
    Rule {
        kind: "auth-header",
        shape: Shape::Labelled,
        anchors: &["authorization"],
        pattern: r#"(?i)(?-u:\b)(?:proxy-)?authorization["']?[ \t]{0,16}[:=][ \t]{0,16}["']?(?:basic|bearer|token|digest|negotiate|apikey|bot|aws4-hmac-sha256)[ \t]+([^\s"']{8,})"#,
        accept: always,
    },
    Rule {
        kind: "auth-header",
        shape: Shape::Labelled,
        anchors: &["bearer"],
        pattern: r"(?i)(?-u:\b)bearer[ \t]+([A-Za-z0-9._~+/-]{20,}=*)",
        accept: always,
    },
    Rule {
        kind: "auth-header",
        shape: Shape::Labelled,
        anchors: &["cookie"],
        pattern: r#"(?i)(?-u:\b)(?:set-)?cookie["']?[ \t]{0,4}:[ \t]{0,4}["']?([^\s"';=]+=[^\s"']{8,}[^"'\n]*)"#,
        accept: always,
    },
    Rule {
        kind: "auth-header",
        shape: Shape::Labelled,
        anchors: &["x-"],
        pattern: r#"(?i)(?-u:\b)x-[a-z0-9-]{0,30}(?:auth|key|signature)[a-z0-9-]{0,20}["']?[ \t]{0,4}:[ \t]{0,4}["']?([^\s"']{8,})"#,
        accept: always,
    },
];

/// Every rule but those of `vendors`, which are made when they are compiled.
pub(super) fn rules() -> impl Iterator<Item = &'static Rule> {
    [FORMS, labels::RULES, cli::RULES, ja::RULES]
        .into_iter()
        .flatten()
}

/// The address of a server looks like a password up to its `@`: it waits, and
/// is covered only behind the cursor.
pub(super) const ADDRESS: &str =
    r"(?i)(?-u:\b)[a-z][a-z0-9+.-]{0,31}://[^\s/:@]{0,64}:([0-9]*[^\s/0-9][^\s]*)$";
/// Anchors of tokens that begin like nothing else, besides those of `vendors`.
pub(super) const BEGINNINGS: &[&str] = &["akia", "asia", "eyj"];
/// Ends of a line where one of them can still grow. The first group is the
/// value so far.
pub(super) const UNFINISHED: &[&str] = &[
    r"(?-u:\b)(?:AKIA|ASIA)([A-Z0-9]{0,15})$",
    r"(?-u:\b)eyJ([A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]*)?)$",
];

/// The same for labels, asked only where the cursor stands right behind the
/// value: somebody is typing it.
pub(super) fn typed() -> impl Iterator<Item = &'static str> {
    [labels::TYPED, cli::TYPED, ja::TYPED]
        .into_iter()
        .flatten()
        .copied()
}

/// Each of the patterns above needs one of these, or letters of another script.
pub(super) const TYPED_WORDS: &[&str] = &[
    // keep-sorted start
    "auth",
    "contrase",
    "cookie",
    "credential",
    "dsn",
    "kennwort",
    "key",
    "otp",
    "pass",
    "pat",
    "pin",
    "private",
    "pw",
    "secret",
    "senha",
    "token",
    // keep-sorted end
];

/// Whether an unfinished value counts something instead: `tokens: 12.5k`.
pub(super) fn is_count(value: &str) -> bool {
    value
        .trim_end_matches(['k', 'K', 'm', 'M', '%', 's'])
        .bytes()
        .all(|byte| byte.is_ascii_digit() || b",./".contains(&byte))
}

/// The values on a line that has nothing else, and that nothing names.
pub(super) fn lone_secrets(line: &str) -> Vec<Range<usize>> {
    let around =
        |character: char| is_frame(character) || matches!(character, ' ' | '⎿' | '$' | '>');
    let token = line.trim_start_matches(around);
    let start = line.len() - token.len();
    let values = paths::lone_secrets(token.trim_end_matches(around)).into_iter();
    values.map(|at| start + at.start..start + at.end).collect()
}

/// The same for a title, a folder or arguments: in the path that goes to the end of
/// it, which can have blanks, and in its last word.
pub(super) fn lone_in_prose(line: &str) -> Vec<Range<usize>> {
    let from = |start: usize| {
        let values = lone_secrets(&line[start..]).into_iter();
        values.map(move |at| start + at.start..start + at.end)
    };
    let mut found: Vec<Range<usize>> = paths::start(line).into_iter().flat_map(from).collect();
    let last = line.rfind([';', ' ']).map_or(0, |at| at + 1);
    for value in from(last) {
        if found.iter().all(|known| known.end <= value.start) {
            found.push(value);
        }
    }
    found
}
