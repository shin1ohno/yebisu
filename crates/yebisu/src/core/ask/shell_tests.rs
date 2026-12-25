use super::*;

/// The commands with their words in brackets.
fn read(line: &str) -> Vec<String> {
    let of = |command: &Simple| {
        let words = command.words.iter().map(|word| format!("[{}]", word.text));
        words.collect::<String>()
    };
    commands(line).iter().map(of).collect()
}

#[test]
fn commands_end_where_a_shell_ends_them() {
    assert_eq!(
        read("a b; c|d && e & f\ng"),
        ["[a][b]", "[c]", "[d]", "[e]", "[f]", "[g]"]
    );
    assert_eq!(read("a 2>&1 &> log | b"), ["[a][2>&1][&>][log]", "[b]"]);
    assert_eq!(read("{ a; } && (b)"), ["[a]", "[b]"]);
    assert_eq!(read("a \\\n b c\\ d"), ["[a][b][c d]"]);
    assert_eq!(read("a -n ${NS} x{1,2}"), ["[a][-n][${NS}][x{1,2}]"]);
}

#[test]
fn quotes_keep_words_together() {
    assert_eq!(read("a 'b; c' \"d | e\""), ["[a][b; c][d | e]"]);
    assert_eq!(read(r#"a "say \"hi\"" && b"#), [r#"[a][say "hi"]"#, "[b]"]);
    let words = commands("a 'b c' 'd' e");
    let phrases: Vec<bool> = words[0].words.iter().map(|word| word.phrase).collect();
    assert_eq!(phrases, [false, true, false, false]);
    // Without an end they are letters.
    assert_eq!(read("it's\nb; c"), ["[it's]", "[b]", "[c]"]);
    assert_eq!(read("a \"b\nc; d"), ["[a][\"b]", "[c]", "[d]"]);
}

#[test]
fn a_substitution_is_a_command_of_its_own() {
    assert_eq!(read("a $(b c) d"), ["[b][c]", "[a][$(b c)][d]"]);
    assert_eq!(
        read("a \"x $(b (c)) y\" d"),
        ["[b]", "[c]", "[a][x $(b (c)) y][d]"]
    );
    assert_eq!(read("a \"`b c`\""), ["[b][c]", "[a][`b c`]"]);
    assert_eq!(read("a <(b ')' c)"), ["[b][)][c]", "[a][<(b ')' c)]"]);
}

#[test]
fn a_comment_goes_to_the_end_of_its_row() {
    assert_eq!(read("# don't\na # it's\nb#c"), ["[a]", "[b#c]"]);
}

#[test]
fn a_here_document_is_text_for_its_command() {
    let all = commands("cat <<'EOF' > n.md | b\nDon't; x\nEOF\nrm c");
    let texts: Vec<&str> = all.iter().map(|command| command.fed.as_str()).collect();
    assert_eq!(texts, ["Don't; x\nEOF\n", "", ""]);
    assert_eq!(all[2].words[0].text, "rm");
    // Its end is not there: nothing is taken for text.
    assert_eq!(read("cat <<EOF\nrm c"), ["[cat]", "[rm][c]"]);
    assert_eq!(read("a <<< b\nc"), ["[a][b]", "[c]"]);
}
