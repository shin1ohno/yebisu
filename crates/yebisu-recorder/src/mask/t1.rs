//! Rule set `t1`: what terminals show and session records do not, and the
//! places where r1 looks away. A pattern masks its first group that took part,
//! or the whole match when it has none.
//!
//! `anchors` are lower case; a line that has none of them, in any case, cannot
//! match, and the pattern is not tried on it.

use super::{page::is_frame, shape};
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

fn always(_: &str, _: &Range<usize>) -> bool {
    true
}

fn value<'a>(line: &'a str, at: &Range<usize>) -> &'a str {
    line.get(at.clone()).unwrap_or_default()
}

/// A short piece after a vendor's prefix is a token that was cut, not a word:
/// `ghp_a1B2…` but not `npm_config`.
fn is_cut_token(line: &str, at: &Range<usize>) -> bool {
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
fn is_no_remark(line: &str, at: &Range<usize>) -> bool {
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
        "&",
        "***",
    ];
    let text = value(line, at).to_lowercase();
    text.chars().count() >= 4 && !REMARKS.iter().any(|remark| text.starts_with(remark))
}

/// `トークン: 12,345` counts tokens.
fn is_no_amount(line: &str, at: &Range<usize>) -> bool {
    let text = value(line, at);
    text.len() >= 6
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || b",.".contains(&byte))
}

/// Length of the part of a token that everybody knows. Fragments of it are not
/// looked for: every JSON Web Token begins alike.
pub(super) fn public_prefix(token: &str) -> usize {
    const PREFIXES: &[&str] = &[
        "github_pat_",
        "sk-ant-api03-",
        "sk-ant-oat01-",
        "sk-ant-ort01-",
        "sk-ant-admin01-",
        "sk-ant-",
        "sk-proj-",
        "sk-svcacct-",
        "sk-admin-",
        "sk-or-v1-",
        "sk-",
        "AKIA",
        "ASIA",
        "AIza",
        "npm_",
        "pypi-AgEIcHlwaS5vcmc",
        "pypi-",
        "hf_",
        "sk_live_",
        "sk_test_",
        "rk_live_",
        "rk_test_",
        "whsec_",
        "dop_v1_",
        "glsa_",
        "SG.",
        "tskey-auth-",
        "tskey-api-",
        "tskey-client-",
        "lin_api_",
        "lin_oauth_",
        "ntn_",
        "ya29.",
        "1//0",
        "GOCSPX-",
        "dckr_pat_",
        "hvs.",
        "ATATT3",
        "gsk_",
        "xai-",
        "r8_",
        "sbp_",
        "ops_eyJ",
        "AGE-SECRET-KEY-1",
    ];
    if token.starts_with("eyJ") {
        return token.find('.').map_or(token.len(), |dot| dot + 4);
    }
    if let Some(prefix) = PREFIXES.iter().find(|prefix| token.starts_with(**prefix)) {
        return prefix.len();
    }
    // ghp_, glpat-, xoxb-, shpat_ and their relatives.
    token
        .bytes()
        .take(7)
        .position(|byte| byte == b'_' || byte == b'-')
        .map_or(0, |at| at + 1)
}

/// Every letter case of the labels that r1 knows.
macro_rules! label {
    () => {
        r"[A-Za-z0-9_.-]{0,40}(?:secret|token|passw(?:or)?d|api[_-]?key|credential|private)[A-Za-z0-9_.-]{0,40}"
    };
}

/// Prefixes that occur in nothing but tokens: also right after a letter, as in
/// `\nghp_…` inside a JSON string.
macro_rules! distinct {
    () => {
        r"gh[pousr]_|github_pat_|sk-ant-|glpat-|gl(?:rt|dt|cbt|ptt|ft|imt|agent|oas)-|xox[abeprs]-|xapp-"
    };
}

pub(super) const RULES: &[Rule] = &[
    Rule {
        kind: "vendor-token",
        shape: Shape::Known,
        anchors: &[
            "ghp_",
            "gho_",
            "ghu_",
            "ghs_",
            "ghr_",
            "github_pat_",
            "sk-ant-",
            "glpat-",
            "glrt-",
            "gldt-",
            "glcbt-",
            "glptt-",
            "glft-",
            "glimt-",
            "glagent-",
            "gloas-",
            "xoxa-",
            "xoxb-",
            "xoxe",
            "xoxp-",
            "xoxr-",
            "xoxs-",
            "xoxc",
            "xapp-",
            "akia",
            "asia",
            "aiza",
        ],
        pattern: concat!(
            r"gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{22,}|sk-ant-[A-Za-z0-9_-]{20,}",
            r"|gl(?:pat|rt|dt|cbt|ptt|ft|imt|agent|oas)-[A-Za-z0-9_-]{20,}",
            r"|xox[ecabprs](?:\.xox[bp])?-[A-Za-z0-9-]{10,}|xapp-[A-Za-z0-9-]{10,}",
            r"|AIza[0-9A-Za-z_-]{35}",
            r"|(?:^|[^A-Za-z0-9])((?:AKIA|ASIA)[A-Z0-9]{16})(?-u:\b)",
            r"|\\[nrt]((?:AKIA|ASIA)[A-Z0-9]{16})(?-u:\b)",
        ),
        accept: always,
    },
    Rule {
        kind: "vendor-token",
        shape: Shape::Known,
        anchors: &[
            "sk-",
            "npm_",
            "pypi-",
            "hf_",
            "sk_live_",
            "sk_test_",
            "rk_live_",
            "rk_test_",
            "whsec_",
            "dop_v1_",
            "doo_v1_",
            "dor_v1_",
            "glsa_",
            "sg.",
            "tskey-",
            "lin_api_",
            "lin_oauth_",
            "ntn_",
            "ya29.",
            "1//0",
            "gocspx-",
            "dckr_pat_",
            "shpat_",
            "shpca_",
            "shppa_",
            "shpss_",
            "hvs.",
            "hvb.",
            "atatt3",
            "gsk_",
            "xai-",
            "r8_",
            "sbp_",
            "ops_eyj",
            "age-secret-key-1",
            ":aa",
            "eyj",
            "sntrys_",
            "sntryu_",
            "figd_",
            "pplx-",
            "nvapi-",
            "tvly-",
            "dp.pt.",
            "dp.st.",
            "re_",
            "sq0csp-",
            "sq0atp-",
            "pmak-",
            "aq.ab",
        ],
        pattern: concat!(
            r"(?:(?-u:\b)|\\[nrt])(",
            r"sk-[A-Za-z0-9_-]{20,}|npm_[A-Za-z0-9]{36}|pypi-[A-Za-z0-9_-]{50,}|hf_[A-Za-z0-9]{30,}",
            r"|(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}|whsec_[A-Za-z0-9+/=]{24,}",
            r"|do[por]_v1_[0-9a-f]{64}|glsa_[A-Za-z0-9_]{32,}",
            r"|SG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}|tskey-[a-z]+-[A-Za-z0-9-]{10,}",
            r"|lin_(?:api|oauth)_[A-Za-z0-9]{32,}|ntn_[A-Za-z0-9]{40,}|ya29\.[A-Za-z0-9_-]{20,}",
            r"|1//0[A-Za-z0-9_-]{20,}|GOCSPX-[A-Za-z0-9_-]{20,}|dckr_pat_[A-Za-z0-9_-]{20,}",
            r"|shp(?:at|ca|pa|ss)_[a-fA-F0-9]{32}|hv[sb]\.[A-Za-z0-9_-]{20,}",
            r"|ATATT3[A-Za-z0-9_=-]{40,}|gsk_[A-Za-z0-9]{40,}|xai-[A-Za-z0-9]{40,}",
            r"|r8_[A-Za-z0-9]{30,}|sbp_[0-9a-f]{40}|ops_eyJ[A-Za-z0-9_-]{40,}",
            r"|AGE-SECRET-KEY-1[0-9A-Z]{58}|[0-9]{8,10}:AA[A-Za-z0-9_-]{33}",
            r"|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            r"|sntry[su]_[A-Za-z0-9+/=_-]{40,}|figd_[A-Za-z0-9_-]{30,}|pplx-[A-Za-z0-9]{40,}",
            r"|nvapi-[A-Za-z0-9_-]{40,}|tvly-[A-Za-z0-9-]{24,}|dp\.(?:pt|st)\.[A-Za-z0-9._-]{40,}",
            r"|re_[A-Za-z0-9]{8}_[A-Za-z0-9]{20,}|sq0(?:csp|atp)-[A-Za-z0-9_-]{22,}",
            r"|PMAK-[0-9a-f]{24}-[0-9a-f]{34}|AQ\.Ab[A-Za-z0-9_-]{30,}",
            r")",
        ),
        accept: always,
    },
    Rule {
        // A token that a narrow column, an ellipsis or a slow typist cut.
        kind: "vendor-token",
        shape: Shape::Known,
        anchors: &[
            "ghp_",
            "gho_",
            "ghu_",
            "ghs_",
            "ghr_",
            "github_pat_",
            "sk-ant-",
            "glpat-",
            "glrt-",
            "gldt-",
            "glcbt-",
            "glptt-",
            "glft-",
            "glimt-",
            "glagent-",
            "gloas-",
            "xoxa-",
            "xoxb-",
            "xoxe",
            "xoxp-",
            "xoxr-",
            "xoxs-",
            "xapp-",
            "akia",
            "asia",
            "aiza",
            "sk-proj-",
            "sk-svcacct-",
            "npm_",
            "sk_live_",
            "rk_live_",
            "tskey-auth-",
            "lin_api_",
            "hf_",
            "eyjhbgcioi",
            "eyj0exaioi",
            "eyjrawqioi",
        ],
        pattern: concat!(
            r"(?-u:\b)((?:",
            distinct!(),
            r"|sk-proj-|sk-svcacct-|(?:sk|rk)_live_|tskey-auth-|lin_api_)[A-Za-z0-9_-]{4,}",
            r"|(?:npm|hf)_[A-Za-z0-9]{8,}|(?:AKIA|ASIA)[A-Z0-9]{6,}|AIza[0-9A-Za-z_-]{6,}",
            r"|eyJ(?:hbGciOi|0eXAiOi|raWQiOi)[A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]*){0,2})",
        ),
        accept: is_cut_token,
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
        kind: "auth-header",
        shape: Shape::Labelled,
        anchors: &["authorization"],
        pattern: r#"(?i)(?-u:\b)(?:proxy-)?authorization["']?[ \t]{0,16}[:=][ \t]{0,16}["']?(?:basic|bearer|token|digest|negotiate|apikey|aws4-hmac-sha256)[ \t]+([^\s"']{8,})"#,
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
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &[
            "--p",
            "--token",
            "--secret",
            "--api",
            "--client-secret",
            "--access-key",
            "--auth-token",
        ],
        pattern: r#"(?i)(?:^|[\s"'])--(?:password|passwd|pass|token|secret|api-?key|client-secret|access-key|auth-token|passphrase)[ =]["']?([^\s"'<>$\[{(-][^\s"']{3,})"#,
        accept: always,
    },
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["curl"],
        pattern: r#"(?-u:\b)curl(?-u:\b)[^\n]*?\s(?:-u|--user)[ =]?["']?[^\s:"'$]+:([^\s"'$]{4,})"#,
        accept: always,
    },
    Rule {
        kind: "cli-secret",
        shape: Shape::Labelled,
        anchors: &["mysql"],
        pattern: r#"(?-u:\b)mysql(?:dump|admin)?(?-u:\b)[^\n]*?\s-p([^\s"'$-][^\s"']{3,})"#,
        accept: always,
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
        kind: "passphrase",
        shape: Shape::Labelled,
        anchors: &["password", "passphrase", "passcode"],
        pattern: r"(?i)(?:^|[^\w-])pass(?:word|phrase|code)[ \t]{0,4}[:=][ \t]{0,4}([^\s:=<$\[(*{][^\n]{0,200}?)(?:[ \t]{2,}|[ \t]*$)",
        accept: is_no_remark,
    },
    Rule {
        kind: "otp",
        shape: Shape::Labelled,
        anchors: &["pin"],
        pattern: r"(?-u:\b)PIN(?: code)?[ \t]{0,4}[:=][ \t]{0,4}([0-9]{4,8})(?-u:\b)",
        accept: always,
    },
    Rule {
        kind: "ja-secret",
        shape: Shape::Labelled,
        anchors: &[
            "パス",
            "暗証番号",
            "合言葉",
            "秘密",
            "シークレット",
            "キー",
            "鍵",
            "トークン",
            "リカバリ",
            "復旧",
            "回復",
            "バックアップ",
        ],
        pattern: r#"(?:パスワード|パスフレーズ|パスコード|暗証番号|合言葉|秘密鍵|秘密の?(?:値|キー|鍵)|シークレット(?:キー)?|(?:API|ＡＰＩ|アクセス|認証|署名|暗号化?)[ 　]?(?:キー|鍵|トークン)|リフレッシュトークン|(?:リカバリー?|復旧|回復|バックアップ)(?:コード|キー))[ \t　]{0,4}(?:[:：=＝]|は|が)[ \t　]{0,4}[「『"'`（(]{0,2}([!-~]{4,})"#,
        accept: is_no_amount,
    },
    Rule {
        kind: "ja-secret",
        shape: Shape::Labelled,
        anchors: &[
            "secret",
            "token",
            "passw",
            "api_key",
            "api-key",
            "apikey",
            "credential",
            "private",
        ],
        pattern: concat!(
            r"(?i)",
            label!(),
            r#"[ \t　]{0,4}(?:[：＝]|は|が)[ \t　]{0,4}[「『"'`（(]{0,2}([!-~]{8,})"#,
        ),
        accept: is_no_amount,
    },
    Rule {
        kind: "otp",
        shape: Shape::Labelled,
        anchors: &["ワンタイム", "コード", "番号"],
        pattern: r"(?:ワンタイム(?:パスワード|コード)|(?:認証|確認|検証|ログイン|セキュリティ)(?:コード|番号))[ \t　]{0,4}(?:[:：=＝]|は|が)?[ \t　]{0,4}[「『（(]?([0-9]{3}[ -]?[0-9]{3,5}|[A-Z0-9]{4}-[A-Z0-9]{4})",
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

/// Ends of a line that can still grow into a secret: a known prefix with too
/// little after it, or a label with a value shorter than the rules ask for.
/// The first group is the value so far. The address of a server looks the same
/// up to its `@`: it waits, and is covered only behind the cursor.
pub(super) const ADDRESS: &str =
    r"(?i)(?-u:\b)[a-z][a-z0-9+.-]{0,31}://[^\s/:@]{0,64}:([0-9]*[^\s/0-9][^\s]*)$";
pub(super) const UNFINISHED: &[&str] = &[
    concat!(
        r"(?-u:\b)(?:",
        distinct!(),
        r"|sk-proj-|sk-svcacct-|(?:sk|rk)_live_|tskey-[a-z]+-|lin_api_|AIza)([A-Za-z0-9_-]{0,35})$",
    ),
    // Lower-case letters alone are a package name: `sk-learn`.
    r"(?-u:\b)sk-([a-z]{0,20}[A-Z0-9][A-Za-z0-9_-]{0,19})$",
    r"(?-u:\b)(?:AKIA|ASIA)([A-Z0-9]{0,15})$",
    r"(?-u:\b)(?:npm|hf|gsk|ntn|r8)_([A-Za-z0-9]{0,39}[A-Z0-9][A-Za-z0-9]{0,39})$",
    r"(?-u:\b)eyJ([A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*(?:\.[A-Za-z0-9_-]*)?)$",
];

/// The same for labels, asked only where the cursor stands right behind the
/// value: somebody is typing it.
pub(super) const TYPED: &[&str] = &[
    concat!(
        r"(?i)(?:^|[^A-Za-z0-9_.-])",
        label!(),
        r#"["']?[ \t]{0,16}[:=][ \t]{0,16}["']?([^\s"'`,;&$<(\[{][^\s"'`,;&]*)$"#,
    ),
    r"(?i)(?:^|[^\w-])pass(?:word|phrase|code)[ \t]{0,4}[:=][ \t]{0,4}([^\s:=<$\[(*{].*)$",
    r#"(?i)(?:^|[\s"'])--(?:password|passwd|pass|token|secret|api-?key|client-secret|access-key|auth-token|passphrase)[ =]["']?([^\s"'<>$\[{(-][^\s"']*)$"#,
    r#"(?i)(?-u:\b)authorization["']?[ \t]{0,16}[:=][ \t]{0,16}["']?[a-z0-9-]{1,20}[ \t]+([^\s"']+)$"#,
    r#"(?:パスワード|パスフレーズ|パスコード|暗証番号|秘密鍵|シークレット(?:キー)?|(?:API|アクセス|認証)[ 　]?(?:キー|トークン))[ \t　]{0,4}(?:[:：=＝]|は)[ \t　]{0,4}[「『"'`（(]{0,2}([!-~]+)$"#,
    r#"(?:^|[ \t;"'(])[A-Z][A-Z0-9_]{0,60}(?:_KEY|_PWD|_PASS|_PASSPHRASE|_DSN|_AUTH|_PAT|_PIN|_OTP)=["']?([^\s"'$<(][^\s"']*)$"#,
];

/// Whether an unfinished value counts something instead: `tokens: 12.5k`.
pub(super) fn is_count(value: &str) -> bool {
    value
        .trim_end_matches(['k', 'K', 'm', 'M', '%', 's'])
        .bytes()
        .all(|byte| byte.is_ascii_digit() || b",./".contains(&byte))
}

/// A value on a line of its own that nothing names.
pub(super) fn lone_secret(line: &str) -> Option<Range<usize>> {
    let around =
        |character: char| is_frame(character) || matches!(character, ' ' | '⎿' | '$' | '>');
    let token = line.trim_start_matches(around);
    let start = line.len() - token.len();
    let token = token.trim_end_matches(around);
    shape::is_lone_secret(token).then(|| start..start + token.len())
}
