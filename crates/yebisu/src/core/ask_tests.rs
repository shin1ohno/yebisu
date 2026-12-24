use super::*;

fn rows(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

#[test]
fn numbered_choices_are_read_with_their_question() {
    let ask = parse(&rows(
        "● Bash(cargo test)\n\n  Do you want to proceed?\n❯ 1. Yes\n  2. Yes, and don't ask again\n  3. No\n",
    ));
    assert_eq!(ask.lines, ["● Bash(cargo test)", "Do you want to proceed?"]);
    let keys: Vec<_> = ask.choices.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(keys, ["1", "2", "3"]);
    assert_eq!(ask.choices[1].label, "Yes, and don't ask again");
}

#[test]
fn only_the_last_block_counts_and_a_single_number_is_no_choice() {
    let ask = parse(&rows("1. old\n2. list\ntext\n1. Yes\n2. No"));
    assert_eq!(ask.choices[0].label, "Yes");
    assert_eq!(ask.choices.len(), 2);
    let ask = parse(&rows("Step 1. is done\n1. only one"));
    assert!(ask.choices.is_empty());
    assert_eq!(ask.lines.len(), 2);
}

#[test]
fn free_text_questions_keep_their_last_lines() {
    let many: Vec<String> = (0..40).map(|n| format!("line {n}")).collect();
    let ask = parse(&many);
    assert_eq!(ask.lines.len(), LINES);
    assert_eq!(ask.lines.last().map(String::as_str), Some("line 39"));
}
