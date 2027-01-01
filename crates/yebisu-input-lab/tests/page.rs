//! What the public page offers: its prepared orders show what their stories
//! say, and the lab answers the page as a person would see it.
use std::collections::HashMap;

use serde_json::{Value, json};
use yebisu_input_lab::web::Session;

const PRESETS: &str = include_str!("../page/presets.json");

/// One run of the page: every letter gets a code of its own, as in
/// letters.js, and is spelled again in the answers.
struct Page {
    session: Session,
    letters: HashMap<char, char>,
    source: &'static str,
    /// What `switch-source` changes to.
    tongue: &'static str,
    answer: Value,
    faults: HashMap<&'static str, Vec<String>>,
    arrived: HashMap<&'static str, String>,
}

const SIDES: [(&str, &str); 2] = [("old", "legacy"), ("new", "fresh")];

impl Page {
    fn new(options: &Value) -> Self {
        let mut session = Session::new(&json!({}));
        let answer = session.call(&json!({"new": options}));
        Self {
            session,
            letters: HashMap::new(),
            source: "en",
            tongue: "ja",
            answer,
            faults: HashMap::new(),
            arrived: HashMap::new(),
        }
    }

    /// The code for a letter, as letters.js gives it to the lab, and whether
    /// the input source leaves it alone.
    fn code(&mut self, char: char) -> (char, bool) {
        let itself = self.source == "ko" && !char.is_ascii_alphabetic();
        let in_port = self.state()["cursor"]["field"] == "forward";
        if in_port && char.is_ascii_digit() {
            return (char, itself);
        }
        // The core tells Korean and Zhuyin by their letters.
        let first = match self.source {
            "ko" if !itself => 0xb9c8,
            "zhuyin" => 0x3109,
            _ => 0xe000,
        };
        let Some(code) = u32::try_from(self.letters.len())
            .ok()
            .and_then(|at| char::from_u32(first + at))
        else {
            panic!("no code for {char}");
        };
        self.letters.insert(code, char);
        (code, itself)
    }

    fn spell(&self, text: &str) -> String {
        text.chars()
            .map(|char| self.letters.get(&char).copied().unwrap_or(char))
            .collect()
    }

    fn step(&mut self, word: &str) {
        let (step, char) = word.split_once('=').unwrap_or((word, ""));
        match step {
            "switch-source" if self.source == "en" => self.source = self.tongue,
            "switch-source" => self.source = "en",
            "switch-korean" => self.source = "ko",
            _ => {}
        }
        let mut request = json!({"step": step});
        if step == "switch-source" && self.source != "en" {
            request["tongue"] = self.source.into();
        }
        if let Some(char) = char.chars().next() {
            let (code, itself) = self.code(char);
            request["char"] = code.to_string().into();
            request["itself"] = itself.into();
        }
        self.answer = self.session.call(&request);
        assert!(self.answer["error"].is_null(), "no step {word}");
        for (side, name) in SIDES {
            let answer = &self.answer[name];
            let events = answer["log"].as_array().into_iter().flatten();
            for event in events.flat_map(|entry| entry["events"].as_array().into_iter().flatten()) {
                if let Some(fault) = event["fault"].as_str() {
                    self.faults.entry(side).or_default().push(fault.into());
                } else if let Some(at) = event["arrived"].as_str() {
                    let text = self.spell(event["text"].as_str().unwrap_or_default());
                    let text = match event["kind"].as_str() {
                        Some("text") => text,
                        Some("release") => String::new(),
                        _ => format!("<{text}>"),
                    };
                    *self.arrived.entry(side).or_default() += &if text.is_empty() {
                        text
                    } else {
                        format!("{at}:{text} ")
                    };
                }
            }
            if answer["state"]["stuck"].to_string().contains("dead") {
                self.faults.entry(side).or_default().push("dead".into());
            }
        }
    }

    fn type_all(&mut self, letters: &str) {
        for char in letters.chars() {
            match char {
                ' ' => self.tap("space"),
                ',' if self.source == "zh" => self.tap("comma"),
                char => {
                    self.step(&format!("press:letter={char}"));
                    self.step("lift:letter");
                }
            }
        }
    }

    fn tap(&mut self, key: &str) {
        self.step(&format!("press:{key}"));
        self.step(&format!("lift:{key}"));
    }

    fn state(&self) -> &Value {
        &self.answer["fresh"]["state"]
    }

    fn arrived(&self) -> &str {
        self.arrived.get("new").map_or("", |text| text.trim_end())
    }

    /// Nothing went wrong in the new core.
    fn is_clean(&self) {
        assert_eq!(self.faults.get("new"), None);
    }
}

fn hand(timing: &str) -> Page {
    Page::new(&json!({"timing": timing, "flows": timing == "mac"}))
}

#[test]
fn every_prepared_order_shows_what_it_says() {
    let Ok(Value::Array(presets)) = serde_json::from_str(PRESETS) else {
        panic!("presets.json is not a list");
    };
    for preset in presets {
        let exact = preset["exact"] == true;
        let mut page = Page::new(&json!({
            "hardware": preset["soft"] != true, "timing": preset["timing"], "flows": !exact,
            "filled": preset["filled"] == true,
        }));
        for step in preset["steps"].as_array().into_iter().flatten() {
            page.step(step.as_str().unwrap_or_default());
        }
        for (side, _) in SIDES {
            let failed = page.faults.contains_key(side);
            let says = preset[side].as_str().unwrap_or("works");
            assert_eq!(
                failed,
                says == "fails",
                "{}: {side}: {:?}",
                preset["name"],
                page.faults
            );
        }
        if preset["exact"] != true {
            assert!(
                page.state()["held"] == "",
                "{}: something waits",
                preset["name"]
            );
        }
    }
}

#[test]
fn text_waits_for_the_page_to_let_time_pass() {
    let mut page = hand("ipad");
    page.step("switch-source");
    page.type_all("ka");
    assert_eq!(page.state()["marked"], "");
    assert_eq!(page.state()["uikit"]["queued"], 2);
    page.step("rest");
    let marked = page.state()["marked"].as_str().unwrap_or_default();
    assert_eq!(page.spell(marked), "ka");
    page.is_clean();
}

#[test]
fn an_open_syllable_is_told_apart_from_what_the_program_has() {
    let mut page = hand("ipad");
    page.step("switch-korean");
    for letter in ["g", "k", "s"] {
        page.type_all(letter);
        page.step("rest");
    }
    let waits = page.state()["syllable"].as_str().unwrap_or_default();
    assert_eq!(page.spell(waits), "s");
    page.tap("return");
    page.step("rest");
    assert_eq!(page.arrived(), "A:gk A:s A:<enter>");
    page.is_clean();
}

#[test]
fn digits_signs_and_the_space_end_a_syllable() {
    let mut page = hand("ipad");
    page.step("switch-korean");
    page.type_all("g 1");
    page.step("press:letter=k");
    page.step("lift:letter");
    page.tap("return");
    page.step("rest");
    assert_eq!(page.arrived(), "A:g  A:1 A:k A:<enter>");
    page.is_clean();
}

#[test]
fn a_held_letter_repeats_only_where_uikit_repeats_it() {
    // docs/uikit-facts.md F37.
    for (source, expected) in [("switch-source", "kk"), ("switch-korean", "k")] {
        let mut page = hand("ipad");
        page.step(source);
        page.step("press:letter=k");
        page.step("rest");
        page.step("repeat");
        page.step("rest");
        page.step("lift:letter");
        let state = page.state();
        let text = [&state["marked"], &state["syllable"]].map(|text| text.as_str().unwrap_or(""));
        assert_eq!(page.spell(&text.concat()), expected, "{source}");
        page.is_clean();
    }
}

#[test]
fn a_delete_takes_letters_of_any_width() {
    let mut page = hand("ipad");
    page.step("press:open:settings");
    page.step("lift:open:settings");
    page.step("tap-field:0");
    page.step("switch-source");
    page.type_all("k");
    page.step("accept");
    page.step("switch-korean");
    page.tap("delete");
    page.type_all("gk");
    page.tap("delete");
    page.step("rest");
    let field = page.state()["open"][0]["fields"][0]
        .as_str()
        .unwrap_or_default();
    assert_eq!(page.spell(field), "g");
    page.is_clean();
}

#[test]
fn a_mac_types_korean_too() {
    let mut page = hand("mac");
    page.step("switch-korean");
    page.type_all("gks");
    page.tap("return");
    assert_eq!(page.arrived(), "A:gk A:s A:<enter>");
    page.is_clean();
}

#[test]
fn an_accent_stays_in_the_place_it_was_typed_in() {
    // The key translation puts it on the next letter, wherever that is typed
    // (docs/uikit-facts.md F70).
    let mut page = hand("ipad");
    page.tap("accent");
    page.step("rest");
    assert_eq!(page.state()["accent"], true);
    assert_eq!(page.state()["takes_accent"], false);
    page.step("open:find");
    page.type_all("e");
    page.step("rest");
    let field = &page.state()["open"][0]["fields"][0];
    assert_eq!(page.spell(field.as_str().unwrap_or_default()), "e");
    assert_eq!(page.arrived(), "A:^");
    page.is_clean();
}

#[test]
fn one_accent_is_offered_at_a_time() {
    let mut page = hand("ipad");
    page.step("open:find");
    page.tap("accent");
    page.type_all("o");
    page.step("rest");
    assert_eq!(page.state()["takes_accent"], false);
    page.step("press:accent");
    assert_eq!(page.answer["fresh"]["log"], json!([]));
    page.step("close");
    assert_eq!(page.state()["takes_accent"], true);
    page.is_clean();
}

#[test]
fn every_other_key_leaves_the_accent_behind() {
    for (key, wire) in [("escape", "escape"), ("arrow", "left"), ("return", "enter")] {
        let mut page = hand("ipad");
        page.tap("accent");
        page.tap(key);
        page.type_all("e");
        page.step("rest");
        assert_eq!(page.arrived(), format!("A:^ A:<{wire}> A:e"));
        page.is_clean();
    }
}

#[test]
fn letters_after_a_stalled_shortcut_go_where_it_leads() {
    // By a shortcut or a tap, and they are composed there.
    for tapped in [false, true] {
        let mut page = hand("stall");
        page.step("switch-source");
        page.type_all("ka");
        if tapped {
            page.step("open:find");
        } else {
            page.tap("open:find");
        }
        page.type_all("ki");
        page.step("rest");
        assert_eq!(page.arrived(), "A:ka");
        let field = &page.state()["open"][0]["fields"][0];
        assert_eq!(page.spell(field.as_str().unwrap_or_default()), "ki");
        assert_ne!(page.state()["marked"], "");
        page.is_clean();
    }
}

/// The main queue comes behind the keys that waited, and only the new core has
/// its block run before each of them.
#[test]
fn after_a_stall_the_old_version_loses_what_was_typed_into_a_new_field() {
    let mut page = hand("stall");
    page.step("switch-source");
    page.step("open:rename");
    page.type_all("ka");
    page.step("rest");
    let lost = page.faults.get("old").map(Vec::as_slice);
    assert_eq!(lost, Some(&["lost".to_owned(), "lost".to_owned()][..]));
    page.is_clean();
    let field = &page.state()["open"][0]["fields"][0];
    assert_eq!(page.spell(field.as_str().unwrap_or_default()), "ka");
}

#[test]
fn a_held_delete_goes_on_where_the_composition_ends() {
    let mut page = hand("ipad");
    page.type_all("ls");
    page.step("switch-source");
    page.type_all("k");
    page.step("rest");
    page.step("press:delete");
    page.step("rest");
    page.step("repeat");
    page.step("rest");
    page.step("lift:delete");
    assert_eq!(page.arrived(), "A:l A:s A:<backspace>");
    page.is_clean();
}

#[test]
fn a_key_behind_a_delete_that_empties_the_composition_arrives() {
    for (key, wire) in [("escape", "escape"), ("arrow", "left"), ("return", "enter")] {
        let mut page = hand("ipad");
        page.step("switch-source");
        page.type_all("k");
        page.step("rest");
        page.tap("delete");
        page.step(&format!("press:{key}"));
        // The page puts the key on its list: it is not for the composition.
        let entry = &page.answer["fresh"]["log"][0];
        assert_eq!(entry["composing"], false, "{key}");
        page.step(&format!("lift:{key}"));
        page.step("rest");
        assert_eq!(page.arrived(), format!("A:<{wire}>"));
    }
}

#[test]
fn a_syllable_is_one_character_for_the_program() {
    let mut page = hand("ipad");
    page.step("switch-korean");
    page.type_all("gk");
    page.step("rest");
    let log = page.answer["fresh"]["log"].as_array().map_or(0, Vec::len);
    let word = &page.answer["fresh"]["log"][log - 1]["word"];
    let open = word.as_array().and_then(|word| word.last());
    let open = open.and_then(Value::as_str).unwrap_or_default();
    assert_eq!(page.spell(open), "gk");
    page.tap("delete");
    page.step("rest");
    let waits = page.state()["syllable"].as_str().unwrap_or_default();
    assert_eq!(page.spell(waits), "g");
    page.is_clean();
}

#[test]
fn chinese_takes_a_candidate_as_each_input_source_does() {
    let mut page = hand("ipad");
    page.tongue = "zh";
    page.step("switch-source");
    page.type_all("ni,ma");
    page.step("rest");
    page.tap("space");
    page.step("rest");
    assert_eq!(page.arrived(), "A:ni A:, A:ma");
    page.is_clean();

    // UIKit loses a Space right behind the letters, and they stay marked (F86).
    let mut page = hand("ipad");
    page.tongue = "zh";
    page.step("switch-source");
    page.type_all("ma ");
    page.step("rest");
    assert_eq!(page.arrived(), "");
    assert_ne!(page.state()["marked"], "");
    page.tap("return");
    page.step("rest");
    assert_eq!(page.arrived(), "A:ma");
    page.is_clean();

    // Escape accepts in Zhuyin and drops in Pinyin (docs/uikit-facts.md F20).
    for (tongue, kept) in [("zhuyin", "A:su"), ("zh", "")] {
        let mut page = hand("ipad");
        page.tongue = tongue;
        page.step("switch-source");
        page.type_all("su");
        page.step("rest");
        page.tap("escape");
        page.step("rest");
        assert_eq!(page.arrived(), kept, "{tongue}");
        page.is_clean();
    }
}
