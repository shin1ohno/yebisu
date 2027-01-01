//! Passwords and keys in Japanese sentences. Between the word and the value
//! stands a colon, a particle, a bracket, an arrow or half a sentence.

use super::t1::{Rule, Shape, always, is_mixed, is_no_amount, value};
use std::ops::Range;

/// What a value is called. A screen shows `パ` written as two characters
/// without its mark.
macro_rules! word {
    () => {
        r"(?:パスワード|ハスワート|パスフレーズ|ハスフレース|パスコード|ハスコート|暗証番号|合言葉|秘密鍵|秘密の?(?:値|キー|鍵)|シークレット(?:キー)?|(?:API|ＡＰＩ|アクセス|認証|署名|暗号化?)[ 　]?(?:キー|鍵|トークン)|リフレッシュトークン|(?:リカバリー?|復旧|回復|バックアップ)(?:コード|キー))"
    };
}

/// Letters between the word and a colon: `は以下の通り`.
macro_rules! rest_of_sentence {
    () => {
        r"[\p{Hiragana}\p{Katakana}\p{Han}ー、・（）() 　]{0,16}"
    };
}

/// `パスワード: 未設定` says something about a password.
fn is_no_sentence(line: &str, at: &Range<usize>) -> bool {
    const REMARKS: &[&str] = &[
        "設定",
        "未",
        "なし",
        "無し",
        "必須",
        "任意",
        "不要",
        "入力",
        "変更",
        "忘れ",
        "確認",
        "ください",
        "です",
        "ます",
        "する",
        "した",
        "して",
        "有効",
        "無効",
        "認証",
        "保存",
        "管理",
        "場合",
        "文字",
        "以上",
        "以内",
        "同じ",
        "上記",
        "以下",
        "参照",
        "省略",
        "非表示",
        "生成",
        "エラー",
        "一致",
        "欄",
        "フィールド",
        "マネージャ",
        "ハッシュ",
        "暗号",
    ];
    let text = value(line, at);
    !text.is_ascii()
        && !text.contains(['*', '＊', '●', '•', '…', '・', '✓', '✗', '|', '│', '`'])
        && text.chars().count() >= 4
        && !REMARKS.iter().any(|remark| text.contains(remark))
}

const WORDS: &[&str] = &[
    "パス",
    "ハス",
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
];

pub(super) const RULES: &[Rule] = &[
    Rule {
        kind: "ja-secret",
        shape: Shape::Labelled,
        anchors: WORDS,
        pattern: concat!(
            word!(),
            r#"(?:です)?[ \t　]{0,4}(?:[:：=＝]|は|が)[ \t　]{0,4}[「『"'`（(]{0,2}([!-~]{4,})"#
        ),
        accept: is_no_amount,
    },
    Rule {
        // `パスワードをXに変更しました`, `パスワード（X）`, `以下の通り：X`.
        kind: "ja-secret",
        shape: Shape::Labelled,
        anchors: WORDS,
        pattern: concat!(
            r"(?:トークン|",
            word!(),
            r")(?:を|に|[ 　]{1,4}|",
            rest_of_sentence!(),
            r#"[:：=＝→⇒「『（(])[ \t　]{0,4}[「『"'`（(]{0,2}([!-~]{6,})"#
        ),
        accept: is_mixed,
    },
    Rule {
        // `ログイン情報 bob / X`
        kind: "ja-secret",
        shape: Shape::Labelled,
        anchors: &["情報", "アカウント"],
        pattern: r"(?:ログイン|認証|アカウント|接続)情報?[^\n/／]{0,60}[/／][ 　]*([!-~]{6,})",
        accept: is_mixed,
    },
    Rule {
        // Whatever its script, up to the end of the line.
        kind: "ja-secret",
        shape: Shape::Labelled,
        anchors: &["パス", "ハス", "合言葉"],
        pattern: r"(?:パスワード|ハスワート|パスフレーズ|ハスフレース|合言葉)[ \t　]{0,4}[:：=＝][ \t　]{0,4}[「『]?([^\s「『][^\n」』]{3,60}?)(?:[」』]|[ \t　]{2,}|[ \t　]*$)",
        accept: is_no_sentence,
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
        pattern: r#"(?i)[A-Za-z0-9_.-]{0,40}(?:secret|token|passw(?:or)?d|api[_-]?key|credential|private)[A-Za-z0-9_.-]{0,40}[ \t　]{0,4}(?:[：＝]|は|が)[ \t　]{0,4}[「『"'`（(]{0,2}([!-~]{8,})"#,
        accept: is_no_amount,
    },
    Rule {
        kind: "otp",
        shape: Shape::Labelled,
        anchors: &["ワンタイム", "コード", "番号"],
        pattern: r"(?:ワンタイム(?:パスワード|コード)|(?:認証|確認|検証|ログイン|セキュリティ)(?:コード|番号))[ \t　]{0,4}(?:[:：=＝]|は|が)?[ \t　]{0,4}[「『（(]?([0-9]{3}[ -]?[0-9]{3,5}|[A-Z0-9]{4}-[A-Z0-9]{4})",
        accept: always,
    },
];

/// Behind the word, with the cursor right behind the value.
pub(super) const TYPED: &[&str] = &[concat!(
    word!(),
    r#"(?:です)?[ \t　]{0,4}(?:[:：=＝→]|は)[ \t　]{0,4}[「『"'`（(]{0,2}([!-~]+)$"#
)];
