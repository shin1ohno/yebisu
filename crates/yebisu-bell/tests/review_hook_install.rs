//! The installer against many made-up settings files: whatever is in them,
//! installing only adds, and removing gives every byte back.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::State;
use serde_json::Value;
use std::path::Path;
use yebisu_bell::hooks_install::Hooks;

/// A small generator, so that a failure can be repeated from its number.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }

    fn space(&mut self) -> &'static str {
        ["", "", " ", "\n", "\n  ", "\r\n\t", "  \n\n    "][usize::try_from(self.roll(7)).unwrap()]
    }

    fn list(&mut self, open: char, close: char, items: Vec<String>) -> String {
        let mut text = String::from(open);
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                text.push(',');
            }
            text.push_str(self.space());
            text.push_str(item);
            text.push_str(self.space());
        }
        text.push(close);
        text
    }

    fn word(&mut self) -> String {
        [
            r#""plain""#,
            r#""quote \" and } ] , :""#,
            r#""日本語 \u3042 \\""#,
            r#""echo x # yebisu-bell but not ours""#,
            r#""""#,
            "-1.50e+3",
            "true",
            "null",
        ][usize::try_from(self.roll(8)).unwrap()]
        .to_owned()
    }

    fn value(&mut self, depth: u32) -> String {
        match self.roll(if depth == 0 { 1 } else { 3 }) {
            0 => self.word(),
            1 => {
                let items = (0..self.roll(3)).map(|_| self.value(depth - 1)).collect();
                self.list('[', ']', items)
            }
            _ => {
                let items = (0..self.roll(3))
                    .map(|index| format!("\"k{index}\"{}:{}", self.space(), self.value(depth - 1)))
                    .collect();
                self.list('{', '}', items)
            }
        }
    }

    fn handler(&mut self) -> String {
        let command = format!("\"command\": {}", self.word());
        let more = format!("\"timeout\":{}", self.roll(100));
        self.list('{', '}', vec![command, more])
    }

    fn event(&mut self) -> String {
        // At least one, because an empty list means the same as none and goes.
        let groups = (0..=self.roll(2))
            .map(|_| {
                let handlers = (0..=self.roll(2)).map(|_| self.handler()).collect();
                let hooks = format!("\"hooks\":{}", self.list('[', ']', handlers));
                let matcher = format!("\"matcher\":{}", self.word());
                let items = if self.roll(2) == 0 {
                    vec![hooks]
                } else {
                    vec![matcher, hooks]
                };
                self.list('{', '}', items)
            })
            .collect();
        self.list('[', ']', groups)
    }

    fn settings(&mut self) -> String {
        let mut sections: Vec<String> = (0..self.roll(4))
            .map(|index| format!("\"s{index}\"{}:{}", self.space(), self.value(3)))
            .collect();
        if self.roll(4) > 0 {
            let events: Vec<String> = ["Stop", "PermissionRequest", "PreToolUse", "SessionEnd"]
                .into_iter()
                .take(usize::try_from(1 + self.roll(4)).unwrap())
                .map(|event| format!("\"{event}\"{}:{}", self.space(), self.event()))
                .collect();
            let at = usize::try_from(self.roll(sections.len() as u64 + 1)).unwrap();
            let hooks = format!("\"hooks\"{}:{}", self.space(), self.list('{', '}', events));
            sections.insert(at, hooks);
        }
        if sections.is_empty() {
            return "{}".to_owned();
        }
        format!("{}{}", self.list('{', '}', sections), self.space())
    }
}

#[test]
fn any_settings_survive() {
    for number in 1..=300_u64 {
        let mut dice = Dice(number.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let original = dice.settings();
        let before: Value = serde_json::from_str(&original).expect("the generator writes JSON");
        let directory = State::new();
        let file = directory.path().join("settings.json");
        std::fs::write(&file, &original).unwrap();
        let hooks =
            Hooks::new(directory.path(), Path::new("/bin/sh"), Path::new("/state")).unwrap();

        hooks.install().unwrap();
        let installed = std::fs::read_to_string(&file).unwrap();
        let after: Value = serde_json::from_str(&installed).unwrap();
        assert!(hooks.status().unwrap().working(), "{number}: {installed}");
        for (name, section) in before.as_object().unwrap() {
            if name != "hooks" {
                assert_eq!(&after[name], section, "{number}");
                continue;
            }
            for (event, groups) in section.as_object().unwrap() {
                let groups = groups.as_array().unwrap();
                let kept = &after["hooks"][event].as_array().unwrap()[..groups.len()];
                assert_eq!(kept, groups, "{number}: {event}");
            }
        }

        hooks.uninstall().unwrap();
        let removed = std::fs::read_to_string(&file).unwrap();
        assert_eq!(removed, original, "{number}");
    }
}
