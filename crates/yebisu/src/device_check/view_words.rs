//! A failure in the owner's words. The record's own reason is for who repairs it:
//! it is English and names events, so it stands behind this.

/// What went wrong, by the shape of the recorded reason.
pub(super) fn plainly(why: &str) -> &'static str {
    let has = |any: &[&str]| any.iter().any(|part| why.contains(part));
    if has(&["which nobody was asked to type"]) {
        "頼んでいない文字かキーが届きました。"
    } else if has(&["before the owner's turn"]) {
        "アプリの準備中に、文字かキーが届きました。"
    } else if has(&["after the gesture had ended"]) {
        "操作が終わったあとに、同じものがもう一度届きました。"
    } else if has(&["the app ended"]) {
        "操作の途中で、アプリが自分で終了しました。"
    } else if has(&[
        "nothing came",
        "gave nothing",
        "gave \"\"",
        "copied nothing",
        "nothing followed",
        "nothing was",
        "no marked text was",
        "was never",
        "was not dropped",
        "did not",
        "received nothing",
        "received \"\"",
        " stayed ",
    ]) {
        "操作のあとに起きるはずのことが、起きませんでした。"
    } else if has(&["changed the pasteboard without yebisu"]) {
        "yebisu がコピーしていないのに、クリップボードの中身が変わりました。"
    } else if has(&["went on after its release"]) {
        "キーを離したあとも、入力が続きました。"
    } else if has(&[" copied "]) {
        "コピーされたものが、求めたものと違います。"
    } else if has(&[
        "received",
        "arrived",
        "was sent",
        "handed over",
        " gave \"",
        "out of order",
        "on the other side of",
    ]) {
        "届いたものが、求めたものと違います。"
    } else {
        "画面か動きが、求めたものと違います。"
    }
}

/// The recorded reason behind it.
pub(super) fn record_says(why: &str) -> String {
    format!("記録：{why}")
}

#[cfg(test)]
#[path = "view_words_tests.rs"]
mod tests;
