//! What an answer must prove, by what it allows (docs/bell-contract.md,
//! "Trust levels").
//!
//! The rules for risky calls only ever raise the need, never lower it. They
//! help against slips: a tired press on a wrist should not delete a disk. They
//! are not a security boundary. A program can hide what it does from any
//! reader of its command line, and a script file is not opened here.

mod args;
mod code;
mod command;
mod files;
mod git;
mod path;
mod shell;
mod start;
mod tables;
mod wrappers;

use crate::{
    card::{Effect, Reply},
    text,
    trust::Level,
};
use serde::{Deserialize, Serialize};

/// The `[policy]` table of the origin's configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Policy {
    /// What allowing one call or approving a plan needs when nothing is risky.
    pub allow: Level,
    /// How long a question stays open on the devices.
    pub lifetime_minutes: u32,
    /// While somebody is at the terminal, a push waits this long.
    pub present_delay_seconds: u32,
    /// Whether answers may be typed into terminals.
    pub screen_channel: bool,
    /// When a subagent's question may wait for a device. Claude does not draw
    /// it at the terminal meanwhile.
    pub subagents: Hold,
    /// Which ended turns count as a question.
    pub turn_end: TurnEnd,
    /// The owner's own rules, added to the built-in ones. A rule matches when
    /// its text occurs in the call; `*` stands for anything in between. Case
    /// and the amount of white space do not matter.
    pub high_risk: Vec<String>,
    /// Where this program keeps its keys, for the rules only. The usual place
    /// is known without it.
    #[serde(skip)]
    pub state_folder: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// Only while nobody is present at that terminal.
    Away,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEnd {
    /// Only turns that end with a question in prose.
    Questions,
    Always,
    Never,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            allow: Level::Unlocked,
            lifetime_minutes: 1_440,
            present_delay_seconds: 20,
            screen_channel: false,
            subagents: Hold::Away,
            turn_end: TurnEnd::Questions,
            high_risk: Vec::new(),
            state_folder: None,
        }
    }
}

impl Policy {
    /// The keys that the owner has set and that nothing in this version acts
    /// on. A setting that is silently ignored would be believed.
    pub fn without_effect(&self) -> Vec<&'static str> {
        let screen_channel = self.screen_channel.then_some("screen_channel");
        screen_channel.into_iter().collect()
    }
}

/// Why a call needs presence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Risk {
    /// Recursive, forced or mass deletion.
    Deletes,
    /// Runs with the rights of another user.
    Superuser,
    /// Rewrites history or throws away uncommitted work.
    Discards,
    /// Writes to a disk or a device.
    Disk,
    /// Runs something this reader cannot see, such as a downloaded script.
    Unseen,
    /// Changes the rights of a whole tree.
    Permissions,
    /// Touches keys, tokens or passwords.
    Secret,
    /// Changes what runs later without a question.
    RunsLater,
    /// Changes a cluster, a cloud account or a deployment.
    Deploys,
    /// Publishes, releases or merges.
    Publishes,
    /// Deletes data of a database.
    Database,
    /// Changes the system or its services.
    System,
    /// Writes outside the agent's folder.
    Outside,
    /// Cannot be understood.
    Unreadable,
    /// Leaves the agent's sandbox or its permission checks.
    Unguarded,
    /// Has an argument this program does not know.
    Unfamiliar,
    /// Matches a rule of the owner.
    OwnerRule,
}

impl Risk {
    /// The warning on the devices.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Deletes => "まとめて、または強制的に削除します",
            Self::Superuser => "管理者などの別の権限で実行します",
            Self::Discards => "履歴を書き換えるか、変更を捨てます",
            Self::Disk => "ディスクや装置に書き込みます",
            Self::Unseen => "ここに表示されない内容を実行します",
            Self::Permissions => "アクセス権をまとめて変えます",
            Self::Secret => "鍵や認証情報を扱います",
            Self::RunsLater => "後で自動的に実行される設定を変えます",
            Self::Deploys => "クラウドや本番環境を変えます",
            Self::Publishes => "公開、リリース、マージをします",
            Self::Database => "データベースの内容を消します",
            Self::System => "システムやサービスの状態を変えます",
            Self::Outside => "作業フォルダの外に書き込みます",
            Self::Unreadable => "内容を読み取れません",
            Self::Unguarded => "保護を外して実行します",
            Self::Unfamiliar => "yebisuの知らない指定が付いています",
            Self::OwnerRule => "設定した注意の規則に当てはまります",
        }
    }
}

impl Policy {
    /// The need of one choice, by the contract's table.
    pub fn need_for(&self, effect: Effect, risk: Option<Risk>) -> Level {
        match effect {
            Effect::Deny | Effect::Pick => Level::Locked,
            Effect::Allow if risk.is_some() => Level::Presence,
            Effect::Allow => self.allow,
            Effect::AllowMore => Level::Presence,
        }
    }

    /// The need of free text. Words can ask for anything, so they need at least
    /// what allowing needs, and never less than an unlocked device.
    pub fn reply(&self) -> Reply {
        match self.allow {
            Level::Locked | Level::Unlocked => Reply::Unlocked,
            Level::Presence => Reply::Presence,
        }
    }

    fn own(&self) -> path::Own {
        path::Own::new(self.state_folder.as_deref())
    }

    /// The first reason why running `command` is risky.
    pub fn command_risk(&self, command: &str) -> Option<Risk> {
        command::risk(command, self.own())
            .or_else(|| self.owner_rule(command))
            .or_else(|| {
                // Again without quotes and line continuations.
                let plain = (!self.high_risk.is_empty()).then(|| command::plain(command))?;
                self.owner_rule(&plain?)
            })
    }

    /// The first reason why writing the file `path` is risky for an agent that
    /// works in `folder`.
    pub fn write_risk(&self, path: &str, folder: &str) -> Option<Risk> {
        if path.is_empty() || !path.chars().all(text::is_plain) {
            return Some(Risk::Unreadable);
        }
        self.own()
            .write_risk(path)
            .or_else(|| path::write_risk(path))
            .or_else(|| path::is_outside(path, folder).then_some(Risk::Outside))
            .or_else(|| self.owner_rule(path))
    }

    /// The first reason why reading the file `path` is risky.
    pub fn read_risk(&self, path: &str) -> Option<Risk> {
        self.own()
            .risk(path)
            .or_else(|| path::is_secret(path).then_some(Risk::Secret))
            .or_else(|| self.owner_rule(path))
    }

    /// The first reason why calling a tool of an MCP server is risky. Only its
    /// name can be judged; what it does is up to the server.
    pub fn tool_risk(&self, name: &str, arguments: &str) -> Option<Risk> {
        command::tool_risk(name)
            .or_else(|| self.owner_rule(name))
            .or_else(|| self.owner_rule(arguments))
    }

    /// Whether a rule of the owner matches.
    pub fn owner_rule(&self, text: &str) -> Option<Risk> {
        if self.high_risk.is_empty() {
            return None;
        }
        let text = folded(text);
        self.high_risk
            .iter()
            .any(|rule| matches(&folded(rule), &text))
            .then_some(Risk::OwnerRule)
    }
}

/// The calls of this program that change nothing, without their options. Every
/// other one needs presence, so a new one is guarded until somebody adds it.
pub const OWN_LOOKS: &[&[&str]] = &[
    // keep-sorted start
    &["apns", "check"],
    &["ask-test"],
    &["devices"],
    &["help"],
    &["hooks", "status"],
    &["links"],
    &["report"],
    &["status"],
    &[],
    // keep-sorted end
];

/// The script of a command that is nothing but `sh -c SCRIPT`, for display.
pub fn inner_script(command: &str) -> Option<String> {
    command::inner_script(command)
}

/// Lower case, with every run of white space as one space.
fn folded(text: &str) -> String {
    text::clean_line(text).to_lowercase()
}

/// Whether the pieces of `rule` between `*` occur in `text` in this order. An
/// empty rule matches nothing.
fn matches(rule: &str, text: &str) -> bool {
    let mut rest = text;
    let mut any = false;
    for piece in rule
        .split('*')
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
    {
        let Some(at) = rest.find(piece) else {
            return false;
        };
        rest = &rest[at + piece.len()..];
        any = true;
    }
    any
}
