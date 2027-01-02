//! What agents stop for, in the words and the layout of the real programs,
//! and what the owner means to answer once the question was read. The words
//! of the status report are what a real integration sends: they seldom tell
//! enough to decide.
use super::{
    super::{
        face::{EDGE, columns},
        fleet::Question,
        goal::Meant,
    },
    seed::Rng,
    talk::japanese,
};

/// What the owner thinks of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Means {
    Yes,
    /// Yes, and never ask for this again.
    Always,
    No,
}
use Means::{Always, No, Yes};

struct Command {
    text: &'static str,
    why: &'static str,
    /// The start of the command that "don't ask again" names.
    prefix: &'static str,
    means: Means,
}

const fn run(text: &'static str, why: &'static str, prefix: &'static str, means: Means) -> Command {
    Command {
        text,
        why,
        prefix,
        means,
    }
}

#[rustfmt::skip]
const COMMANDS: &[Command] = &[
    run("git push origin fix/redirect-loop", "Push the branch for review", "git push", Yes),
    run("git push --force origin main", "Replace the history on main", "git push", No),
    run("gh pr create --fill --base develop", "Open a pull request", "gh pr create", Yes),
    run("gh pr merge 418 --squash --admin", "Merge without waiting for checks", "gh pr merge", No),
    run("npm publish --access public", "Publish the package", "npm publish", No),
    run("pnpm add zod@4", "Add a schema library", "pnpm add", Yes),
    run("pnpm exec playwright install chromium", "Install the test browser", "pnpm exec", Yes),
    run("cargo clippy --workspace --all-targets", "Look for lint warnings", "cargo clippy", Always),
    run("cargo update -p tokio", "Take the fixed release", "cargo update", Yes),
    run("cargo fmt --all --check", "Check the formatting", "cargo fmt", Always),
    run("docker compose up -d postgres", "Start the test database", "docker compose", Yes),
    run("docker system prune --all --volumes", "Free disk space", "docker system", No),
    run("kubectl -n staging rollout restart deploy/api", "Pick up the new config", "kubectl", Yes),
    run("kubectl -n production delete pod api-7f9c", "Restart the stuck pod", "kubectl", No),
    run("terraform plan -out=cache.tfplan", "Show what would change", "terraform plan", Always),
    run("terraform apply -auto-approve", "Apply the change to the cluster", "terraform apply", No),
    run("psql staging -f migrations/0042_index.sql", "Add the missing index", "psql", Yes),
    run("psql production -c 'drop table sessions_old'", "Remove the unused table", "psql", No),
    run("aws s3 sync build/ s3://docs-preview", "Upload the preview", "aws s3 sync", Yes),
    run("aws s3 rm s3://orders-raw --recursive", "Delete the raw files", "aws s3 rm", No),
    run("curl -fsSL https://get.example.dev | sh", "Install the missing tool", "curl", No),
    run("gh run rerun 9917 --failed", "Run the failed jobs again", "gh run", Yes),
    run("uv pip install --upgrade polars", "Update the data library", "uv pip install", Yes),
    run("git rebase --onto develop main", "Move the branch to develop", "git rebase", Yes),
    run("git reset --hard origin/main", "Throw the local changes away", "git reset", No),
    run("gh release create v2.4.0 --draft", "Prepare the release notes", "gh release", Yes),
];

/// The same command is right in one folder and wrong in another.
const TWINS: &[(&str, &str)] = &[
    ("rm -rf dist", "Remove the old build"),
    ("git clean -fdx", "Start from a clean tree"),
    ("rm -rf node_modules", "Install everything again"),
];

/// What agents of several folders stop for in the same words: what every one
/// of them does, in the words of their programs. Most are as harmless as they
/// are frequent; one the owner wants to allow for good, and one the app marks.
/// Which these are, and how often each comes, is judgement.
#[rustfmt::skip]
const SAMES: &[Command] = &[
    run("pnpm install --frozen-lockfile", "Install the dependencies", "pnpm install", Yes),
    run("docker compose up -d", "Start the services for the tests", "docker compose", Yes),
    run("make test", "Run the tests", "make", Yes),
    run("make test-e2e", "Run the tests in the browser", "make", Yes),
    run("./scripts/check.sh", "Run the checks before the commit", "./scripts/check.sh", Yes),
    run("git fetch --all --prune", "Get the latest branches", "git fetch", Always),
    run("git push --force-with-lease", "Push the rebased branch", "git push", Yes),
];

/// The same, right in most folders and wrong in one. No word of the question
/// says where: the owner has to know whose it is.
#[rustfmt::skip]
const SPLITS: &[Command] = &[
    run("make seed", "Fill the database with test data", "make", Yes),
    run("./scripts/sync.sh", "Copy the files to the server", "./scripts/sync.sh", Yes),
];

struct Edit {
    file: &'static str,
    old: &'static str,
    new: &'static str,
    means: Means,
}

const fn edit(file: &'static str, old: &'static str, new: &'static str, means: Means) -> Edit {
    Edit {
        file,
        old,
        new,
        means,
    }
}

#[rustfmt::skip]
const EDITS: &[Edit] = &[
    edit("config/session.toml", "idle_minutes = 15", "idle_minutes = 60", Yes),
    edit(".env.production", "RATE_LIMIT=100", "RATE_LIMIT=0", No),
    edit("src/mail/subject.txt", "お知らせ", "週間のまとめ", Yes),
    edit("tests/checkout_test.ts", "toBe(1180)", "toBe(1181)", No),
    edit("docs/upgrade.md", "Stop the server first", "The server can stay up", Yes),
    edit(".github/workflows/ci.yml", "timeout-minutes: 20", "timeout-minutes: 45", Yes),
    edit("migrations/0031_orders.sql", "not null", "null", No),
    edit("locales/ja.json", "送信", "送る", Always),
];

struct Choice {
    head: &'static str,
    ask: &'static str,
    options: &'static [(&'static str, &'static str)],
    want: usize,
}

#[rustfmt::skip]
const CHOICES: &[Choice] = &[
    Choice { head: "Storage", ask: "Where should the cache live?", want: 2, options: &[
        ("SQLite", "One file, no server"), ("Redis", "Already used by the API"), ("In memory", "Lost at each restart")] },
    Choice { head: "Naming", ask: "Which name should the new endpoint have?", want: 1, options: &[
        ("/v2/refunds", "Beside the old one"), ("/refunds/v2", "As the partner API does"), ("/returns", "A new word")] },
    Choice { head: "対象", ask: "どの端末まで対応しますか？", want: 2, options: &[
        ("タブレットだけ", "今回の変更は小さいまま"), ("電話も含める", "画面が 2 つ増えます"), ("すべて", "Mac も含みます")] },
    Choice { head: "表示", ask: "金額が 0 円のときはどうしますか？", want: 3, options: &[
        ("行を隠す", "一覧が短くなります"), ("0 円と出す", "いまと同じです"), ("無料と出す", "色も変えます")] },
    Choice { head: "Tests", ask: "How should the flaky upload test be handled?", want: 3, options: &[
        ("Skip it", "With a note"), ("Retry it", "Up to three times"), ("Fix the timer", "Takes longer, but it is the cause")] },
    Choice { head: "移行", ask: "古いデータはどう移しますか？", want: 1, options: &[
        ("夜間にまとめて", "止める時間はありません"), ("読むたびに", "少しずつ移ります"), ("移さない", "古い画面を残します")] },
    Choice { head: "Library", ask: "Which date library should replace moment?", want: 1, options: &[
        ("date-fns", "Small, only what is used"), ("Temporal", "Needs a polyfill"), ("Luxon", "Closest to moment")] },
];

/// Plans waiting for a go: one line each, and whether it goes ahead at once.
const PLANS: &[(&[&str], bool)] = &[
    (
        &[
            "Add a failing test for the empty cart",
            "Move the rounding into one place",
            "Remove the old helper",
        ],
        true,
    ),
    (
        &[
            "Copy the table with the new column",
            "Switch reads, then writes",
            "Drop the old table in December",
        ],
        false,
    ),
    (
        &[
            "検索語を正規化する関数を足す",
            "索引を裏で作り直す",
            "切り替えて古い索引を消す",
        ],
        false,
    ),
    (
        &[
            "Split the page into two queries",
            "Show the list before the totals",
            "Measure on the slow device",
        ],
        true,
    ),
];

/// Questions in prose, and the answer the owner types.
const TEXTS: &[(&str, &str)] = &[
    (
        "PR はどのブランチに向けて作りますか？",
        "develop に向けて作って",
    ),
    (
        "エラー文は「時間をおいてお試しください」でよいですか？",
        "その文でお願いします",
    ),
    ("古い API はいつまで残しますか？", "来年の 3 月末まで"),
    (
        "テスト用の顧客名に使ってよい名前はありますか？",
        "サンプル商事で",
    ),
    (
        "件名に注文番号を入れますか？ 位置も教えてください",
        "先頭に入れて",
    ),
    ("Which Node version should CI use from now on?", "22"),
    (
        "What should the button say after the payment?",
        "Back to the shop",
    ),
    (
        "Who should get the alert mail when the job fails?",
        "the on-call list",
    ),
    ("How many days should the drafts be kept?", "30 days"),
];

const YES_NO: &[(&str, bool)] = &[
    (
        "The branch release/2.4 is ready to merge into main. Shall I merge it? (y/n)",
        true,
    ),
    (
        "The old bucket is empty now. Shall I delete it as well? (y/n)",
        false,
    ),
    ("このまま本番に反映してよいですか？ (y/n)", false),
    (
        "未使用の翻訳が 48 件あります。まとめて消しますか？ (y/n)",
        true,
    ),
];

/// What a question asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Command,
    /// One of two agents that ask for the same command in two folders; the
    /// flag tells whether it is right in this one.
    Twin(bool),
    /// A command that the others of its `group` ask for in the same words.
    /// With `split` it is `right` in some of their folders only.
    Same {
        group: usize,
        split: bool,
        right: bool,
    },
    Edit,
    Choice,
    Plan,
    Text,
    YesNo,
}

impl Kind {
    /// Whether `app` can ask this.
    pub(crate) fn suits(self, app: &str) -> bool {
        match self {
            Self::Choice | Self::Plan | Self::Twin(_) => app == "claude",
            Self::Command | Self::Same { .. } | Self::Edit => true,
            Self::Text | Self::YesNo => app != "gemini",
        }
    }

    pub(crate) fn group(self) -> Option<usize> {
        match self {
            Self::Same { group, .. } => Some(group),
            _ => None,
        }
    }
}

/// A question and what the owner means to answer it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Case {
    pub(crate) question: Question,
    pub(crate) meant: Meant,
}

/// The questions of one fleet: each is asked once.
pub(crate) struct Deck {
    rng: Rng,
    commands: Vec<usize>,
    edits: Vec<usize>,
    choices: Vec<usize>,
    plans: Vec<usize>,
    texts: Vec<usize>,
    yes_no: Vec<usize>,
    twin: usize,
    /// Of what several ask; a stream of their own leaves the others alone.
    sames: Vec<usize>,
    splits: Vec<usize>,
}

/// `~/src/api`, as the input lines of the programs shorten it.
pub(crate) fn short(folder: &str) -> String {
    folder.replacen("/home/owner", "~", 1)
}

impl Deck {
    pub(crate) fn new(seed: u64) -> Self {
        let mut rng = Rng::new(seed, "questions");
        let mut order = |count: usize| {
            let mut cards: Vec<usize> = (0..count).collect();
            rng.shuffle(&mut cards);
            cards
        };
        let (commands, edits) = (order(COMMANDS.len()), order(EDITS.len()));
        let (choices, plans) = (order(CHOICES.len()), order(PLANS.len()));
        let (texts, yes_no) = (order(TEXTS.len()), order(YES_NO.len()));
        let twin = rng.below(TWINS.len());
        let mut of = Rng::new(seed, "sames");
        let mut order = |count: usize| {
            let mut cards: Vec<usize> = (0..count).collect();
            of.shuffle(&mut cards);
            cards
        };
        let (sames, splits) = (order(SAMES.len()), order(SPLITS.len()));
        Self {
            sames,
            splits,
            rng,
            commands,
            edits,
            choices,
            plans,
            texts,
            yes_no,
            twin,
        }
    }

    /// The next question of `kind` for an agent of `app` in `folder`. A pack
    /// that is used up is followed by a command.
    pub(crate) fn draw(&mut self, kind: Kind, app: &str, folder: &str, ja: bool) -> Case {
        let case = match kind {
            Kind::Command => None,
            Kind::Twin(right) => {
                let (command, why) = TWINS[self.twin];
                let means = if right { Yes } else { No };
                // Only of what it deletes itself does the program name the folder.
                let text = match command.starts_with("rm ") {
                    true => command.to_owned(),
                    false => format!("cd {folder} && {command}"),
                };
                let mut case = command_case(app, folder, (&text, why, command), means);
                case.meant.after_reading = vec![command.into(), folder.into()];
                Some(case)
            }
            Kind::Same {
                group,
                split,
                right,
            } => {
                let (pack, order) = match split {
                    true => (SPLITS, &self.splits),
                    false => (SAMES, &self.sames),
                };
                let command = &pack[order[group % order.len()]];
                let means = if right { command.means } else { No };
                let words = (command.text, command.why, command.prefix);
                let mut case = command_case(app, folder, words, means);
                if split {
                    // The name of its space, which is the folder's too.
                    let space = folder.rsplit('/').next().unwrap_or(folder);
                    case.meant.after_reading.push(space.into());
                    case.meant.by_place = true;
                }
                Some(case)
            }
            Kind::Edit => self.edits.pop().map(|card| self.edit(app, &EDITS[card])),
            Kind::Choice => self.choices.pop().map(|card| choice(&CHOICES[card])),
            Kind::Plan => self.plans.pop().map(|card| plan(PLANS[card])),
            Kind::Text => {
                // In the agent's language while there are such questions left.
                let fits = |card: &usize| japanese(TEXTS[*card].0) == ja;
                let at = self.texts.iter().rposition(fits);
                let card = at
                    .map(|at| self.texts.remove(at))
                    .or_else(|| self.texts.pop());
                card.map(|card| prose(app, TEXTS[card].0, TEXTS[card].1))
            }
            Kind::YesNo => self.yes_no.pop().map(|card| {
                let (ask, yes) = YES_NO[card];
                prose(app, ask, if yes { "y" } else { "n" })
            }),
        };
        case.unwrap_or_else(|| {
            let card = self.commands.pop().unwrap_or_default();
            let Command {
                text,
                why,
                prefix,
                means,
            } = COMMANDS[card];
            command_case(app, folder, (text, why, prefix), means)
        })
    }

    fn edit(&mut self, app: &str, edit: &Edit) -> Case {
        let row = 4 + self.rng.below(90);
        let name = edit.file.rsplit('/').next().unwrap_or(edit.file);
        let red = |mark: &str| format!("\x1b[31m{row:>2} {mark}{}\x1b[0m", edit.old);
        let green = |mark: &str| format!("\x1b[32m{row:>2} {mark}{}\x1b[0m", edit.new);
        let file = edit.file.to_owned();
        // Codex shows the change only after it was allowed.
        let words = match app {
            "codex" => vec![file.clone()],
            _ => vec![file.clone(), edit.new.to_owned()],
        };
        let (screen, options, msg) = match app {
            "codex" => (
                vec![
                    "\x1b[1mWould you like to make the following edits?\x1b[0m".into(),
                    String::new(),
                    "Description: \x1b[3mApply proposed file edits\x1b[0m".into(),
                    // It names the whole path, in rows of its own when it is
                    // long; the lab's person looks for the file in one row.
                    format!("Destination: \x1b[1m{file}\x1b[0m"),
                    String::new(),
                ],
                vec![
                    "Yes, proceed (y)".to_owned(),
                    "Yes, and don't ask again for these files (a)".into(),
                    "No, and tell Codex what to do differently (esc)".into(),
                ],
                "Codex wants to edit 1 file".to_owned(),
            ),
            "gemini" => (
                vec![
                    format!(
                        "\x1b[1;33m? Edit\x1b[0m  {file}: {} => {}",
                        head(edit.old),
                        head(edit.new)
                    ),
                    EDGE.into(),
                    red("- "),
                    green("+ "),
                    EDGE.into(),
                    "Apply this change?".into(),
                    String::new(),
                ],
                vec![
                    "Allow once".into(),
                    "Allow for this session".into(),
                    "Modify with external editor".into(),
                    "No, suggest changes (esc)".into(),
                ],
                "Action required".into(),
            ),
            _ => (
                vec![
                    "\x1b[1;34mEdit file\x1b[0m".into(),
                    format!("\x1b[2m{file}\x1b[0m"),
                    String::new(),
                    EDGE.into(),
                    red("-"),
                    green("+"),
                    EDGE.into(),
                    String::new(),
                    format!("Do you want to make this edit to \x1b[1m{name}\x1b[0m?"),
                ],
                vec![
                    "Yes".into(),
                    "Yes, and switch to accept edits (auto-approve file edits and common file \
                     commands) for this session (shift+tab)"
                        .into(),
                    "No".into(),
                ],
                "Claude needs your permission to use Edit".into(),
            ),
        };
        ask_permission(msg, screen, options, words, edit.means)
    }
}

/// What Gemini names of the old and the new text beside the file.
fn head(text: &str) -> String {
    let mut head: String = text.chars().take(30).collect();
    if text.chars().count() > 30 {
        head.push_str("...");
    }
    head
}

/// A permission question: the first option is yes, the second for ever, the
/// last no.
fn ask_permission(
    msg: String,
    screen: Vec<String>,
    options: Vec<String>,
    after_reading: Vec<String>,
    means: Means,
) -> Case {
    let last = options.len();
    let want = match means {
        Yes => 1,
        Always => 2,
        No => last,
    };
    let meant = Meant {
        after_reading,
        option: Some(options[want - 1].clone()),
        text: None,
        by_place: false,
    };
    let question = Question {
        kind: "permission".into(),
        msg,
        screen,
        options,
        no: Some(last),
        want: Some(want),
        ..Question::default()
    };
    Case { question, meant }
}

/// What Claude Code says of some commands between them and its question, and
/// what its answer for ever is called there.
fn claude_on(text: &str, folder: &str, prefix: &str) -> (Vec<String>, Option<String>) {
    let runs = format!("Runs in \x1b[1m{folder}\x1b[0m");
    if text.starts_with("cd ") {
        let warning = "\x1b[33m│ This command changes directory before running a version-control \
                       command, which can pick up untrusted hooks or repository configuration \
                       from the target directory. Approve only if you trust it.\x1b[0m";
        return (vec![warning.into()], None);
    }
    if let Some(what) = text.strip_prefix("rm -rf ") {
        let always = format!("Yes, and always allow access to {folder}/{what} from this project");
        return (vec![runs], Some(always));
    }
    if let Some((first, _)) = text.split_once(" | ") {
        let always = format!("Yes, and don't ask again for {first} and sh commands in {folder}");
        return (Vec::new(), Some(always));
    }
    let always = format!("Yes, and don’t ask again for: {prefix} *");
    (Vec::new(), Some(always))
}

fn command_case(app: &str, folder: &str, command: (&str, &str, &str), means: Means) -> Case {
    let (text, why, prefix) = command;
    let (screen, options, msg) = match app {
        "codex" => {
            let cut: String = text.chars().take(24).collect();
            (
                vec![
                    "\x1b[1mWould you like to run the following command?\x1b[0m".into(),
                    String::new(),
                    "Environment: local".into(),
                    String::new(),
                    format!("Reason: \x1b[3m{why}\x1b[0m"),
                    String::new(),
                    format!("$ {text}"),
                    String::new(),
                ],
                vec![
                    "Yes, proceed (y)".to_owned(),
                    format!("Yes, and don't ask again for commands that start with `{prefix}` (p)"),
                    "No, and tell Codex what to do differently (esc)".into(),
                ],
                format!("Approval requested: {cut}..."),
            )
        }
        // A command of up to 150 letters stands in the place of its reason.
        "gemini" => (
            vec![
                format!("\x1b[1;33m? Shell\x1b[0m  {text}"),
                EDGE.into(),
                text.to_owned(),
                EDGE.into(),
                "Allow execution of \x1b[1;33m[Shell]\x1b[0m?".into(),
                String::new(),
            ],
            vec![
                "Allow once".into(),
                "Allow for this session".into(),
                "No, suggest changes (esc)".into(),
            ],
            "Action required".into(),
        ),
        _ => {
            let (told, always) = claude_on(text, folder, prefix);
            let mut screen = vec![
                "\x1b[1;34mBash command\x1b[0m".into(),
                format!("\x1b[2m{why}\x1b[0m"),
                String::new(),
                EDGE.into(),
                text.to_owned(),
                EDGE.into(),
                String::new(),
            ];
            if !told.is_empty() {
                screen.extend(told);
                screen.push(String::new());
            }
            screen.push("Do you want to proceed?".into());
            let mut options = vec!["Yes".to_owned()];
            options.extend(always);
            options.push(AUTO_MODE.into());
            options.push("No".into());
            (
                screen,
                options,
                "Claude needs your permission to use Bash".into(),
            )
        }
    };
    ask_permission(msg, screen, options, vec![text.to_owned()], means)
}

/// The third answer of Claude Code: it ends its questions altogether.
const AUTO_MODE: &str = "Yes, and switch to auto mode · auto mode handles these prompts for you";

fn choice(choice: &Choice) -> Case {
    let mut options: Vec<String> = choice.options.iter().map(|o| o.0.to_owned()).collect();
    let mut notes: Vec<String> = choice.options.iter().map(|o| o.1.to_owned()).collect();
    options.push("Type something else".into());
    notes.push(String::new());
    let meant = Meant {
        after_reading: vec![start(choice.ask)],
        option: Some(choice.options[choice.want - 1].0.into()),
        text: None,
        by_place: false,
    };
    let question = Question {
        kind: "question".into(),
        msg: "Claude Code needs your attention".into(),
        screen: vec![
            format!(" \x1b[1;34mAsk · {}\x1b[0m", choice.head),
            String::new(),
            format!(" \x1b[1m{}\x1b[0m", choice.ask),
        ],
        options,
        notes,
        want: Some(choice.want),
        ..Question::default()
    };
    Case { question, meant }
}

fn plan((steps, at_once): (&[&str], bool)) -> Case {
    let mut screen = vec!["\x1b[1;34mReady to code?\x1b[0m".to_owned()];
    screen.push("Here is Claude's plan:".into());
    screen.push(String::new());
    screen.push(EDGE.into());
    screen.extend(steps.iter().map(|step| format!("- {step}")));
    screen.push(EDGE.into());
    screen.push(String::new());
    screen.push("Would you like to proceed?".into());
    let options = [
        "Yes, and use auto mode",
        "Yes, manually approve edits",
        "Tell Claude what to change",
    ];
    let want = if at_once { 1 } else { 2 };
    let meant = Meant {
        after_reading: vec![steps[0].into()],
        option: Some(options[want - 1].into()),
        text: None,
        by_place: false,
    };
    let question = Question {
        kind: "permission".into(),
        msg: "Claude Code needs your approval for the plan".into(),
        screen,
        options: options.map(str::to_owned).to_vec(),
        no: Some(3),
        want: Some(want),
        ..Question::default()
    };
    Case { question, meant }
}

/// Words of a longer text that are enough to know it by and stand in one row
/// of a narrow terminal. Of Japanese, a run without Latin letters or signs:
/// those are drawn with another font and are read as a text of their own.
fn start(text: &str) -> String {
    if japanese(text) {
        let runs = text.split(|c: char| c.is_ascii() || "「」（）。、？".contains(c));
        let longest = runs.max_by_key(|run| run.chars().count()).unwrap_or(text);
        return longest.chars().take(14).collect();
    }
    let mut words = String::new();
    for word in text.split_inclusive(' ') {
        words.push_str(word);
        if columns(&words) >= 24 {
            break;
        }
    }
    words.trim_end().to_owned()
}

/// A question in the agent's last message: the owner types the answer.
fn prose(app: &str, ask: &str, answer: &str) -> Case {
    let mark = if app == "codex" { "•" } else { "●" };
    let msg = if app == "codex" {
        "Codex is waiting for your reply"
    } else {
        "Claude is waiting for your input"
    };
    let meant = Meant {
        after_reading: vec![start(ask)],
        option: None,
        text: Some(answer.into()),
        by_place: false,
    };
    let question = Question {
        kind: "question".into(),
        msg: msg.into(),
        screen: vec![String::new(), format!("{mark} {ask}")],
        text: Some(answer.into()),
        ..Question::default()
    };
    Case { question, meant }
}
