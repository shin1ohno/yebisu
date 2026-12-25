//! Turns of phrase that ask the person at the end of a paragraph, in Japanese
//! and English. Every list is short on purpose: a phrase stands here because
//! agents end their turns with it.

/// Sentences that may follow a question without answering it.
const MAX_ASIDES: usize = 3;

/// `?` after these is politeness, not a question that work waits for.
const COURTESIES: [&str; 20] = [
    "anything else",
    "what else can",
    "what else would",
    "else i can",
    "else you'd like",
    "how can i help",
    "how may i help",
    "help you with today",
    "what would you like to work on",
    "what are you working on",
    "他に何か",
    "ほかに何か",
    "何か他に",
    "何かほかに",
    "他にご",
    "ほかにご",
    "他にも何か",
    "お手伝いできること",
    "何かお手伝い",
    "何をお手伝い",
];

/// How a sentence begins that only adds to the question before it.
const ASIDES: [&str; 26] = [
    "by default",
    "either way",
    "i lean",
    "i recommend",
    "i suggest",
    "i would go with",
    "i would recommend",
    "i would suggest",
    "i'd go with",
    "i'd lean",
    "i'd recommend",
    "i'd suggest",
    "if not,",
    "if so,",
    "if yes,",
    "if you say",
    "just let me know",
    "let me know",
    "my preference",
    "my recommendation",
    "my suggestion",
    "otherwise",
    "please let me know",
    "thank",
    "the default is",
    "recommended",
];

/// The same anywhere in a Japanese sentence.
const JAPANESE_ASIDES: [&str; 13] = [
    "おすすめ",
    "オススメ",
    "お勧め",
    "推奨",
    "私としては",
    "個人的には",
    "デフォルト",
    "既定では",
    "特になければ",
    "指定がなければ",
    "返事がなければ",
    "よろしくお願い",
    "お待ちし",
];

/// Whether the end of `paragraph` asks the person something.
pub fn asks(paragraph: &str) -> bool {
    last_word(paragraph).is_some_and(|said| is_question(&said) || is_request(&said))
}

/// Whether `paragraph` asks to choose from the list that follows it. "What
/// changed?" before a list is a heading.
pub fn offers(paragraph: &str) -> bool {
    const CHOICE: [&str; 22] = [
        "can i",
        "do i",
        "do you",
        "may i",
        "ok to",
        "okay to",
        "prefer",
        "shall",
        "should i",
        "should we",
        "want me",
        "which",
        "would you",
        "いいですか",
        "いいでしょう",
        "いずれ",
        "しますか",
        "ましょうか",
        "よろしい",
        "どちら",
        "どの",
        "どれ",
    ];
    last_word(paragraph).is_some_and(|said| {
        let choice = || CHOICE.iter().any(|word| said.contains(word));
        is_request(&said) || (is_question(&said) && choice())
    })
}

/// The last sentence that is not only an addition, in lower case.
fn last_word(paragraph: &str) -> Option<String> {
    let said = without_brackets(paragraph).to_lowercase().replace('’', "'");
    let mut sentences = sentences(&said);
    let mut asides = 0;
    while let Some(last) = sentences.pop() {
        if asides < MAX_ASIDES && !sentences.is_empty() && is_aside(last) {
            asides += 1;
            continue;
        }
        return Some(last.to_owned());
    }
    None
}

/// Text in brackets behind a question belongs to it. A paragraph that is all in
/// brackets is taken as it stands.
fn without_brackets(paragraph: &str) -> String {
    let mut kept = String::with_capacity(paragraph.len());
    let mut depth = 0_u32;
    for character in paragraph.chars() {
        match character {
            '(' | '（' => depth += 1,
            ')' | '）' if depth > 0 => depth -= 1,
            _ if depth == 0 => kept.push(character),
            _ => {}
        }
    }
    // One that is never closed is no bracket.
    if depth > 0 || !kept.chars().any(char::is_alphanumeric) {
        let bracket = |c: char| "()（）".contains(c);
        return paragraph.replace(bracket, " ");
    }
    kept
}

/// Each with its closing mark.
fn sentences(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut from = 0;
    let mut marks = text.char_indices().peekable();
    while let Some((at, mark)) = marks.next() {
        let next = marks.peek().map(|(_, next)| *next);
        let ends = match mark {
            '。' | '？' | '！' => !next.is_some_and(|next| "？！?!".contains(next)),
            // `v1.2`, `file.rs` and `a?b` go on.
            '.' | '?' | '!' => next.is_none_or(|next| {
                next.is_whitespace() || (mark != '.' && !next.is_ascii() && !"？！".contains(next))
            }),
            _ => false,
        };
        if ends {
            let to = at + mark.len_utf8();
            found.push(&text[from..to]);
            from = to;
        }
    }
    found.push(&text[from..]);
    found
        .into_iter()
        .map(|sentence| sentence.trim_matches(|c: char| !is_word(c)))
        .filter(|sentence| sentence.chars().any(char::is_alphanumeric))
        .collect()
}

/// Letters, and the marks that say what kind of sentence it is. Emoji, dashes
/// and the like around a sentence do not matter.
fn is_word(character: char) -> bool {
    character.is_alphanumeric() || "?？!！。.□'".contains(character)
}

fn is_aside(sentence: &str) -> bool {
    ASIDES.iter().any(|start| sentence.starts_with(start))
        || JAPANESE_ASIDES.iter().any(|word| sentence.contains(word))
}

fn is_question(sentence: &str) -> bool {
    // Polite Japanese asks without the mark.
    const ENDINGS: [&str; 5] = ["ですか", "ますか", "ませんか", "でしょうか", "ましょうか"];
    let bare = sentence.trim_end_matches(['!', '！', '。', '.']);
    let asks = bare.ends_with(['?', '？']) || ENDINGS.iter().any(|end| bare.ends_with(end));
    asks && !COURTESIES.iter().any(|words| sentence.contains(words))
}

/// Whether the sentence tells the person to choose, decide or answer.
fn is_request(sentence: &str) -> bool {
    let bare = sentence.trim_end_matches(['!', '！', '。', '.', ':', '：']);
    is_japanese_request(bare) || is_english_request(bare)
}

fn is_japanese_request(sentence: &str) -> bool {
    /// "Tell me if there is anything": the usual farewell.
    const FAREWELLS: [&str; 10] = [
        "あれば",
        "あったら",
        "ありましたら",
        "ございましたら",
        "必要なら",
        "必要であれば",
        "必要でしたら",
        "必要に応じて",
        "場合は",
        "ときは",
    ];
    const ENDS: [&str; 11] = [
        "してください",
        "をお願いいたします",
        "をお願いします",
        "お願いします",
        "をお待ちしております",
        "をお待ちしています",
        "を待っています",
        "を待ちます",
        "をください",
        "ください",
        "待ちです",
    ];
    const DEEDS: [&str; 25] = [
        "選んで",
        "お選び",
        "選択",
        "決めて",
        "お決め",
        "決定",
        "指定",
        "教えて",
        "お教え",
        "聞かせて",
        "お聞かせ",
        "知らせて",
        "お知らせ",
        "指示",
        "回答",
        "答えて",
        "お答え",
        "返信",
        "返事",
        "返答",
        "判断",
        "承認",
        "許可",
        "了承",
        "確認",
    ];
    if FAREWELLS.iter().any(|words| sentence.contains(words)) {
        return false;
    }
    let Some(asked) = ENDS.iter().find_map(|end| sentence.strip_suffix(end)) else {
        return false;
    };
    let Some(deed) = DEEDS.iter().find(|deed| asked.ends_with(**deed)) else {
        return false;
    };
    // "Please check the result" asks for no answer; "check whether" does.
    let before = asked.trim_end_matches(*deed);
    let before = before.trim_end_matches(['ご', 'の', 'を', '、', 'て', 'で']);
    *deed != "確認" || before.ends_with(['か', '否']) || before.ends_with("どうか")
}

fn is_english_request(sentence: &str) -> bool {
    /// "Let me know if you have questions": the usual farewell.
    const FAREWELLS: [&str; 9] = [
        "if anything",
        "if there's",
        "if there is",
        "if you have",
        "if you hit",
        "if you need",
        "if you run into",
        "if you want",
        "if you'd like",
    ];
    const WAITS: [&str; 6] = [
        "waiting for your ",
        "waiting on your ",
        "awaiting your ",
        "i need your ",
        "i'll need your ",
        "waiting for you to ",
    ];
    /// What follows "let me know" or "tell me" when it asks.
    const OPEN: [&str; 12] = [
        " which",
        " whether",
        " what",
        " how",
        " when",
        " where",
        " who",
        " your ",
        " if i should",
        " if we should",
        " if that works",
        " if this works",
    ];
    const DEEDS: [&str; 10] = [
        "please choose",
        "please pick",
        "please select",
        "please decide",
        "please confirm",
        "please specify",
        "please clarify",
        "please approve",
        "please advise",
        "please reply",
    ];
    const CHOOSE: [&str; 9] = [
        "choose one",
        "choose between",
        "choose which",
        "pick one",
        "pick between",
        "select one",
        "confirm whether",
        "confirm which",
        "reply with",
    ];
    if FAREWELLS.iter().any(|words| sentence.contains(words)) {
        return false;
    }
    let tells = ["let me know", "tell me"].iter().any(|ask| {
        let rest = sentence.split_once(ask).map(|(_, rest)| rest);
        rest.is_some_and(|rest| OPEN.iter().any(|open| rest.starts_with(open)))
    });
    tells
        || WAITS.iter().any(|words| sentence.contains(words))
        || DEEDS.iter().any(|words| sentence.contains(words))
        || CHOOSE.iter().any(|words| sentence.starts_with(words))
}
