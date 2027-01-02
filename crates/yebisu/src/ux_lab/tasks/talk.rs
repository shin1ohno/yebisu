//! What agents print while they work: short turns of prose, reads, edits and
//! test runs, in the way Claude Code, Codex and Gemini lay them out, in the
//! language their title is in.
use super::{projects::Project, seed::Rng};

const SAY: &[&str] = &[
    "I'll look at how this is wired up before I change anything.",
    "The value is computed twice, once here and once in the caller.",
    "That explains it: the default is applied after the check.",
    "This case has no test yet, so I'll add one first.",
    "The old behaviour is still used in one place. I'll keep it there.",
    "Now the same change for the second path.",
    "Two callers rely on the order, so I'll sort explicitly.",
    "The test fails for the right reason now.",
    "I'll make the smaller change and leave the rest as it is.",
    "Nothing else reads this field, so it can go.",
    "One more place needs the new name.",
    "The slow part is the loop over every row, not the query.",
    "Let me check what happens when the list is empty.",
    "This was hidden by the retry, which swallowed the error.",
    "That passes. I'll run the whole suite once more.",
];

const SAY_JA: &[&str] = &[
    "まず、いまの処理の流れを確認します。",
    "原因は、丸めた値をもう一度丸めていることでした。",
    "この場合のテストがまだ無いので、先に足します。",
    "呼び出し側が順序に依存しているので、明示的に並べ替えます。",
    "同じ修正をもう一方の経路にも入れます。",
    "空の一覧のときにどうなるかを確かめます。",
    "変更は小さく済みそうです。ほかの部分には触れません。",
    "期待どおりの理由で失敗するようになりました。",
    "古い名前が一か所だけ残っていたので直します。",
    "この項目はどこからも読まれていないので消します。",
    "遅いのは問い合わせではなく、行ごとの繰り返しでした。",
    "通りました。最後に全体のテストをもう一度流します。",
];

/// Lines of a change, without and with it.
const EDITS: &[(&str, &str)] = &[
    ("if items.length > 0 {", "if items.length > 1 {"),
    ("let limit = 20", "let limit = 50"),
    ("return round(total)", "return total"),
    ("retries: 1,", "retries: 3,"),
    ("timeout = 5", "timeout = 30"),
    ("sort(by_name)", "sort(by_date)"),
    ("lang: \"en\"", "lang: request.lang"),
    ("log.debug(event)", "log.info(event.id)"),
    ("padding: 8", "padding: 12"),
    ("cache = {}", "cache = Cache(size=256)"),
];

const FIND: &[&str] = &[
    "redirect",
    "fromCache",
    "retryAfter",
    "locale",
    "sortKey",
    "isDirty",
];

pub(crate) fn japanese(text: &str) -> bool {
    text.chars().any(|c| c >= '\u{3040}')
}

fn dim(text: &str) -> String {
    format!("\x1b[2m{text}\x1b[0m")
}

fn bold(text: &str) -> String {
    format!("\x1b[1m{text}\x1b[0m")
}

/// One turn's worth of chance: what is said, read, changed and run.
struct Turn {
    kind: usize,
    say: &'static str,
    file: &'static str,
    find: &'static str,
    count: usize,
    old: String,
    new: String,
    test: &'static str,
    passed: &'static str,
}

impl Turn {
    fn new(rng: &mut Rng, ja: bool, project: &Project) -> Self {
        let row = 12 + rng.below(380);
        let (old, new) = *rng.pick(EDITS);
        Self {
            kind: rng.below(10),
            say: rng.pick(if ja { SAY_JA } else { SAY }),
            file: rng.pick(project.files),
            find: rng.pick(FIND),
            count: 2 + rng.below(40),
            old: format!("\x1b[31m      {row} - {old}\x1b[0m"),
            new: format!("\x1b[32m      {row} + {new}\x1b[0m"),
            test: project.test.0,
            passed: project.test.1,
        }
    }

    fn claude(self) -> Vec<String> {
        let (file, count) = (self.file, self.count);
        let dot = "\x1b[32m●\x1b[0m";
        match self.kind {
            0..3 => vec![format!("● {}", self.say)],
            3..5 => vec![
                format!("{dot} {}({file})", bold("Read")),
                format!("  ⎿  Read {} lines", count * 9),
            ],
            5 => vec![
                format!("{dot} {}(pattern: \"{}\")", bold("Search"), self.find),
                format!("  ⎿  Found {count} files"),
            ],
            6..8 => vec![
                format!("{dot} {}({file})", bold("Update")),
                "  ⎿  Added 1 line, removed 1 line".into(),
                self.old,
                self.new,
            ],
            _ => vec![
                format!("{dot} {}({})", bold("Bash"), self.test),
                format!("  ⎿  {}", self.passed),
            ],
        }
    }

    fn codex(self) -> Vec<String> {
        let short = self.file.rsplit('/').next().unwrap_or(self.file);
        match self.kind {
            0..4 => vec![format!("• {}", self.say)],
            4..6 => vec![
                format!("• {}", bold("Explored")),
                dim(&format!("  └ Read {short}")),
                dim(&format!("    Search {}", self.find)),
            ],
            6..8 => vec![
                format!("• {} {} (+1 -1)", bold("Edited"), self.file),
                self.old,
                self.new,
            ],
            _ => vec![
                format!("• {} {}", bold("Ran"), self.test),
                dim(&format!("  └ {}", self.passed)),
            ],
        }
    }

    fn gemini(self) -> Vec<String> {
        match self.kind {
            0..5 => vec![format!("◆ {}", self.say)],
            5..7 => vec![format!(" ✓  ReadFile {}", self.file)],
            7 => vec![format!(" ✓  Edit {}", self.file), self.old, self.new],
            _ => vec![
                format!(" ✓  Shell {}", self.test),
                format!("    {}", self.passed),
            ],
        }
    }
}

/// A few lines that belong together, and an empty one after them.
fn turn(rng: &mut Rng, app: &str, ja: bool, project: &Project) -> Vec<String> {
    let turn = Turn::new(rng, ja, project);
    let mut lines = match app {
        "codex" => turn.codex(),
        "gemini" => turn.gemini(),
        _ => turn.claude(),
    };
    lines.push(String::new());
    lines
}

/// About `count` lines of work.
pub(crate) fn work(
    rng: &mut Rng,
    app: &str,
    ja: bool,
    project: &Project,
    count: usize,
) -> Vec<String> {
    let mut lines = Vec::new();
    while lines.len() < count {
        lines.extend(turn(rng, app, ja, project));
    }
    lines
}

/// A command and its output, as `app` shows them.
pub(crate) fn ran(app: &str, command: &str, output: &[String]) -> Vec<String> {
    let (head, first, rest) = match app {
        "codex" => (format!("• {} {command}", bold("Ran")), "  └ ", "    "),
        "gemini" => (format!(" ✓  Shell {command}"), "    ", "    "),
        _ => (
            format!("\x1b[32m●\x1b[0m {}({command})", bold("Bash")),
            "  ⎿  ",
            "     ",
        ),
    };
    let mut lines = vec![head];
    for (index, line) in output.iter().enumerate() {
        let lead = if index == 0 { first } else { rest };
        lines.push(format!("{lead}{line}"));
    }
    lines.push(String::new());
    lines
}

/// The prompt an agent was started with, as its terminal still shows it.
pub(crate) fn opening(title: &str) -> Vec<String> {
    let ask = if japanese(title) {
        format!("{title}。原因を調べて、テストも足してください")
    } else {
        format!("{title}. Find the cause first and add a test")
    };
    vec![format!("\x1b[2m❯ {ask}\x1b[0m"), String::new()]
}

/// The last words of a run that went well.
pub(crate) fn finished(rng: &mut Rng, ja: bool, project: &Project) -> String {
    let file = *rng.pick(project.files);
    let texts = if ja {
        [
            "直しました。テストも通っています。",
            "完了しました。確認をお願いします。",
            "変更は 1 ファイルだけで済みました。",
        ]
    } else {
        [
            "Done. All tests pass.",
            "Fixed, with a new test for the case.",
            "Finished. One file changed.",
        ]
    };
    format!("{} ({file})", rng.pick(&texts))
}

/// The last words of a run that did not.
pub(crate) fn failed(rng: &mut Rng, ja: bool) -> String {
    let texts = if ja {
        [
            "API Error: 529 混雑しています",
            "ビルドに失敗しました: 型が合いません",
            "ディスクの空きがありません",
        ]
    } else {
        [
            "API Error: 529 Overloaded",
            "Build failed: mismatched types",
            "No space left on device",
        ]
    };
    (*rng.pick(&texts)).into()
}
