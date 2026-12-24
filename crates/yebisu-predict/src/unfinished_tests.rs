use super::*;

#[test]
fn an_open_line_is_told_from_a_finished_one() {
    for (line, open) in [
        ("ls -la", false),
        ("echo I'm here", true),
        ("echo \"I'm here\"", false),
        ("echo I\\'m here", false),
        ("# I'm a comment", false),
        ("echo a#'b", true),
        ("cat > notes <<END", true),
        ("cat <<-'END'", true),
        ("cat <<< word", false),
        ("ls |", true),
        ("make &&", true),
        ("sleep 1 &", false),
        ("echo one \\", true),
        ("echo `date", true),
        ("for f in *; do", true),
        ("for f in *; do echo $f; done", false),
        ("if true; then ls", true),
        ("echo for you", false),
        ("while read x; do if a; then b; fi", true),
    ] {
        assert_eq!(Open::default().then(line).is_open(), open, "{line}");
    }
}

#[test]
fn what_was_open_is_closed_by_its_own_end() {
    let quote = Open::default().then("echo I'm");
    assert!(quote.then("still \"here").is_open());
    assert!(!quote.then("done'").is_open());
    let text = Open::default().then("cat <<END");
    let block = Open::default().then("for f in *; do").then("echo $f");
    assert!(block.is_open());
    assert!(!block.then("done").is_open());
    assert!(text.then("it's").is_open());
    assert!(!text.then("END").is_open());
}
