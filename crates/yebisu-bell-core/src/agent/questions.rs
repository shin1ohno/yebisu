//! An agent's own questions with options, the same for every agent.

use super::{MAX_SHOWN, evidence, id, trimmed};
use crate::{
    Error, Result,
    ask::Ask,
    card::{Choice, Effect, Kind, MAX_CHOICES, MAX_LABEL, MAX_PARTS, MAX_TEXT, Part, Reply},
    desk::Commit,
    policy::Policy,
    text,
};

/// Questions of one request that are shown at all.
const MAX_LISTED: usize = 32;

/// One question as the agent asked it, not yet cleaned.
#[derive(Clone, Default)]
pub(super) struct Question {
    pub header: String,
    pub text: String,
    pub options: Vec<Answer>,
    /// Several options may be picked.
    pub multi: bool,
    /// The person may answer in their own words.
    pub own: bool,
}

#[derive(Clone, Default)]
pub(super) struct Answer {
    pub label: String,
    pub description: String,
    /// What the option would look like, when the agent sent that.
    pub preview: String,
}

/// What one question was answered with.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Picked {
    pub labels: Vec<String>,
    pub own: Option<String>,
}

/// Whether the shown card tells every option apart and can carry them all.
pub(super) fn is_clear(questions: &[Question]) -> bool {
    !questions.is_empty()
        && questions.len() <= MAX_PARTS
        // First of all, because labels are then compared with each other.
        && questions
            .iter()
            .all(|question| question.options.len() <= MAX_CHOICES)
        && questions.iter().all(|question| {
            let shown: Vec<String> = question
                .options
                .iter()
                .map(|option| text::cut(&text::clean_line(&option.label), MAX_LABEL).0)
                .collect();
            let distinct = shown
                .iter()
                .enumerate()
                .all(|(at, label)| !label.is_empty() && !shown[..at].contains(label));
            distinct
                && (question.own || !shown.is_empty())
                && !text::clean_line(&question.text).is_empty()
        })
}

/// The card's content. Without `answerable` it only shows the questions, and
/// `refusal` says why.
pub(super) fn ask(
    agent: &str,
    place: String,
    questions: &[Question],
    answerable: bool,
    refusal: &str,
    policy: &Policy,
) -> Ask {
    let mut number = 0;
    let mut parts: Vec<Part> = Vec::new();
    for question in questions.iter().take(MAX_PARTS) {
        let mut choices = Vec::new();
        for option in question.options.iter().filter(|_| answerable) {
            choices.push(Choice {
                id: id(number),
                label: trimmed(&option.label),
                effect: Effect::Pick,
                need: policy.need_for(Effect::Pick, None),
            });
            number += 1;
        }
        parts.push(Part {
            header: trimmed(&question.header),
            text: trimmed(&question.text),
            multi: question.multi && answerable,
            custom: question.own && answerable,
            choices,
        });
    }
    if parts.is_empty() {
        parts.push(Part {
            header: String::new(),
            text: "エージェントが質問しています".to_owned(),
            multi: false,
            custom: false,
            choices: Vec::new(),
        });
    }
    let free = matches!(questions, [only] if only.options.is_empty() && only.own);
    let one = matches!(questions, [only] if only.own);
    let body = body(questions);
    Ask {
        agent: agent.to_owned(),
        place,
        kind: if free && answerable {
            Kind::Text
        } else {
            Kind::Choice
        },
        title: "質問".to_owned(),
        body: if answerable {
            trimmed(&body)
        } else {
            trimmed(&format!("{refusal}\n{body}"))
        },
        parts,
        reply: if one && answerable {
            policy.reply()
        } else {
            Reply::None
        },
        evidence: evidence(&complete(questions)).0,
    }
}

/// The options with their explanations, numbered as a notice's actions are, and
/// a question too long for its part.
fn body(questions: &[Question]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for question in questions.iter().take(MAX_LISTED) {
        if questions.len() > 1 && !question.header.is_empty() {
            lines.push(format!("【{}】", text::clean_line(&question.header)));
        }
        // Cleaned text can be longer than what was asked.
        let text = trimmed(&question.text);
        if text.len() > MAX_TEXT || questions.len() > MAX_PARTS {
            lines.push(text);
        }
        for (at, option) in question.options.iter().take(MAX_LISTED).enumerate() {
            let label = text::clean_line(&option.label);
            let description = text::clean_line(&option.description);
            let separator = if description.is_empty() { "" } else { ": " };
            lines.push(format!("{}. {label}{separator}{description}", at + 1));
        }
        if lines.iter().map(String::len).sum::<usize>() > MAX_SHOWN {
            break;
        }
    }
    lines.join("\n")
}

fn complete(questions: &[Question]) -> String {
    let mut out = String::new();
    for (at, question) in questions.iter().enumerate() {
        if at > 0 {
            out.push('\n');
        }
        let header = text::clean_line(&question.header);
        let header = if header.is_empty() {
            header
        } else {
            format!(" 【{header}】")
        };
        out.push_str(&format!(
            "質問 {}/{}{header}\n{}\n",
            at + 1,
            questions.len(),
            question.text
        ));
        if question.multi {
            out.push_str("(複数選べます)\n");
        }
        for option in &question.options {
            let label = text::clean_line(&option.label);
            let description = text::clean_line(&option.description);
            out.push_str(&format!("- {label}\n"));
            if !description.is_empty() {
                out.push_str(&format!("  {description}\n"));
            }
            for line in option.preview.lines() {
                out.push_str(&format!("  | {line}\n"));
            }
        }
    }
    out
}

/// Turns an accepted answer back into the agent's own labels. The desk has
/// checked it against the card; this checks it against what was asked.
pub(super) fn picked(questions: &[Question], commit: &Commit) -> Result<Vec<Picked>> {
    let refused = Err(Error::Shape("answer"));
    if let Some(reply) = &commit.reply {
        return match questions {
            [only] if only.own && commit.answers.is_empty() => Ok(vec![Picked {
                labels: Vec::new(),
                own: Some(reply.clone()),
            }]),
            _ => refused,
        };
    }
    if questions.is_empty() || commit.answers.len() != questions.len() {
        return refused;
    }
    let mut number = 0;
    let mut all = Vec::new();
    for (question, answer) in questions.iter().zip(&commit.answers) {
        // In the order of the options, as a terminal would list them.
        let mut labels = Vec::new();
        for option in &question.options {
            if answer.choices.contains(&id(number)) {
                labels.push(option.label.clone());
            }
            number += 1;
        }
        let count = labels.len() + usize::from(answer.text.is_some());
        if labels.len() != answer.choices.len()
            || count == 0
            || (count > 1 && !question.multi)
            || (answer.text.is_some() && !question.own)
        {
            return refused;
        }
        all.push(Picked {
            labels,
            own: answer.text.clone(),
        });
    }
    Ok(all)
}
