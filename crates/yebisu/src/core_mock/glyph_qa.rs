//! What the mock Herdr 2 core prints for the Simulator tests that look at
//! drawn glyphs (scripts/ios/smoke-qa/Tests/SmokeQA+Drawn.swift): only with
//! `YEBISU_GLYPH_QA` at launch, after the banner of each attached pane.

/// The launch variable that names one of the cases below.
const ENV: &str = "YEBISU_GLYPH_QA";
/// Takes the coloured banner away, so any colour left is an emoji's.
const CLEAR: &str = "\x1b[2J\x1b[H";

/// The text of this launch's case, empty in any other build or launch.
pub(super) fn launch_output() -> String {
    if !cfg!(all(target_os = "ios", target_abi = "sim")) {
        return String::new();
    }
    std::env::var(ENV).map_or_else(|_| String::new(), |case| output(&case))
}

fn output(case: &str) -> String {
    match case {
        // herdr-app #844: one regular and one bold row, a blank one between.
        "leading-emoji" => {
            format!("{CLEAR}\r\n\u{1f449} next\r\n\r\n\x1b[1m\u{1f449} next\x1b[0m\r\n")
        }
        // herdr-app #270: seven emoji on one row, two blanks between.
        "emoji-row" => {
            let row = [
                "\u{1f9e0}",
                "\u{1f339}",
                "\u{1f389}",
                "\u{1f680}",
                "\u{1f525}",
                "\u{1f4be}",
                "\u{2764}\u{fe0f}",
            ]
            .join("  ");
            format!("{CLEAR}\r\n{row}\r\n")
        }
        // herdr-app #1022: enough text to tell a pane with it from one
        // that shows its background alone.
        "text" => format!("\r\n{}", format!("{}\r\n", "PN-text ".repeat(5)).repeat(12)),
        _ => String::new(),
    }
}

#[cfg(test)]
#[path = "glyph_qa_tests.rs"]
mod tests;
