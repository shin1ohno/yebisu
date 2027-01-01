//! More of what reaches a screen: text at the right, marks before each row,
//! columns, and values that are written in another way. All secrets are made up.

use super::scenarios::{ANT, GH, List, PEM, base64, boxed, pem};

pub(super) const RANDOM: &str = "Tr7mQ9xLw3Kd8Vz2Np5R";
const PASSWORD: &str = "hunter2hunter2";
/// A clock at the right end of the first row, drawn before the rest of it.
const CLOCK: &str = "\x1b[1;90H12:00:01\x1b[1;1H";

pub(super) fn add(list: &mut List) {
    right(list);
    marks(list);
    keys(list);
    other_forms(list);
    prompts(list);
}

fn letters(text: &str) -> Vec<Vec<u8>> {
    text.chars().map(|c| c.to_string().into_bytes()).collect()
}

/// Text at the right of the row says nothing about the value left of it.
fn right(list: &mut List) {
    let prompt = format!("{CLOCK}$ ");
    list.add(
        "value before a clock",
        100,
        format!("{prompt}export GITHUB_TOKEN={GH}\r\n$ ls"),
        &[GH],
    )
    .keeps(&["12:00:01", "export GITHUB_TOKEN=", "$ ls"]);
    for (name, before, value) in [
        ("token", "$ export GITHUB_TOKEN=", GH),
        ("password", "$ export DB_PASSWORD=", PASSWORD),
        ("key", "api_token: ", RANDOM),
    ] {
        let mut writes = vec![format!("{CLOCK}{before}").into_bytes()];
        writes.extend(letters(value));
        writes.push(b"\r\n$ ".to_vec());
        list.typed(
            &format!("{name} typed before a clock"),
            100,
            writes,
            &[value],
        )
        .keeps(&["12:00:01"]);
    }
    let mut writes = vec![format!("{CLOCK}● The key is ").into_bytes()];
    writes.extend(ANT.as_bytes().chunks(6).map(<[u8]>::to_vec));
    writes.push(b", as it was.\r\n".to_vec());
    list.typed("key streamed before a counter", 100, writes, &[ANT])
        .keeps(&["The key is ", ", as it was."]);
}

/// Broken by a program, with something before or after each row.
fn marks(list: &mut List) {
    let (first, rest) = ANT.split_at(28);
    for (name, above, below, after) in [
        ("comment", "# ", "# ", ""),
        ("difference", "+ ", "+ ", ""),
        ("quotation", "> ", "> ", ""),
        ("log with times", "12:00:01 ", "12:00:02 ", ""),
        ("break shown by an editor", "  1 token ", "↪ ", ""),
        ("box of stars", "* ", "* ", " *"),
        ("second column", "", "", "   ok then"),
    ] {
        list.add(
            &format!("wrapped in a {name}"),
            90,
            format!("{above}{first}{after}\r\n{below}{rest:<28}{after}\r\nend\r\n"),
            &[ANT],
        )
        .keeps(&["end"]);
    }
    for (name, text) in [
        ("command", format!("echo {first}\\\r\n{rest}\r\nend\r\n")),
        (
            "string",
            format!("x = \"{first}\" +\r\n    \"{rest}\"\r\nend\r\n"),
        ),
    ] {
        list.add(&format!("a {name} over two lines"), 90, text, &[ANT])
            .keeps(&["end"]);
    }
    list.add(
        "a pipe before a value in a box",
        70,
        boxed(
            &format!("cat r.json | curl -H \"x-api-key: {ANT}\" https://x.test"),
            56,
        ),
        &[ANT],
    )
    .keeps(&["cat r.json | curl", "https://x.test"]);
    let halves = |left: &str| format!("{left:<50}│other\r\n");
    list.add(
        "a value that touches the border of a pane",
        60,
        [
            halves("web-1  | up"),
            halves(&format!("$ cat r | curl -H \"x-api-key: {}", &ANT[..21])),
            halves(&format!("{}\" -d", &ANT[21..])),
        ]
        .concat(),
        &[ANT],
    )
    .keeps(&["│other", "web-1  | up", "-d"]);
    list.add(
        "a label in a box that is not full",
        60,
        format!(
            "│ password: {}   │\r\n│ {}               │\r\n",
            &RANDOM[..12],
            &RANDOM[12..]
        ),
        &[RANDOM],
    )
    .at_once();
}

fn keys(list: &mut List) {
    let secrets: Vec<&str> = PEM.to_vec();
    for (name, before, after) in [
        ("commented out", "# ", ""),
        ("in a log", "2026-12-25T01:02:03Z ", ""),
        ("in a string", "  \"", "\\n\" +"),
        ("with its line ends", "", "$"),
        ("of a container", "web-1  | ", ""),
    ] {
        let text: String = pem()
            .lines()
            .map(|line| format!("{before}{line}{after}\r\n"))
            .collect();
        list.typed(
            &format!("key block {name}"),
            110,
            text.split_inclusive('\n')
                .map(|line| line.as_bytes().to_vec())
                .chain([b"$ ls -la\r\n".to_vec()])
                .collect(),
            &secrets,
        )
        .keeps(&["$ ls -la"]);
    }
    let cut: String = pem()
        .lines()
        .map(|line| {
            let shown = &line[..line.len().min(39)];
            format!("{shown}{}\r\n", if line.len() > 39 { ">" } else { "" })
        })
        .collect();
    list.add("key block cut at the edge", 40, cut, &secrets);
    // The first line of such a key looks like any other one.
    let block = format!(
        "-----BEGIN PGP PRIVATE KEY BLOCK-----\r\n\r\n{}\r\n{}\r\n$ ls -la\r\n",
        PEM[1], PEM[2]
    );
    list.typed(
        "PGP key without its end",
        90,
        block
            .split_inclusive('\n')
            .map(|line| line.as_bytes().to_vec())
            .collect(),
        &PEM[1..3],
    )
    .keeps(&["$ ls -la"]);
    let encoded = base64(pem().replace('\r', "").as_bytes());
    let rows: Vec<&str> = (0..encoded.len())
        .step_by(76)
        .map(|at| &encoded[at..encoded.len().min(at + 76)])
        .collect();
    list.add(
        "key block in base64",
        90,
        format!("$ base64 id\r\n{}\r\n$ ls -la\r\n", rows.join("\r\n")),
        &rows,
    )
    .keeps(&["$ base64 id", "$ ls -la"])
    .at_once();
    list.add(
        "key of a cluster",
        300,
        format!("    client-key-data: {encoded}\r\n    name: x\r\n"),
        &[&encoded],
    )
    .keeps(&["client-key-data: ", "name: x"])
    .at_once();
}

/// The value is there, but in other letters.
fn other_forms(list: &mut List) {
    list.add(
        "command line that the shell reports",
        90,
        format!("\x1b]133;C;cmdline_url=export%20DB_PASSWORD%3D{PASSWORD}\x1b\\ok\r\n"),
        &[PASSWORD],
    )
    .keeps(&["133;C;cmdline_url=export%20DB_PASSWORD%3D", "ok"]);
    list.add(
        "escaped prefix in an address",
        90,
        format!("https://x.test/cb?t=ghp%5F{}\r\n", &GH[4..]),
        &[&GH[4..]],
    )
    .keeps(&["https://x.test/cb?t="])
    .at_once();
    let note = base64(format!("password: {PASSWORD}").as_bytes());
    list.add(
        "notification in base64",
        90,
        format!("\x1b]99;e=1;{note}\x07ok\r\n"),
        &[&note[16..]],
    )
    .keeps(&["\x1b]99;e=1;", "ok"]);
    let encoded = base64(format!("{GH}\n").as_bytes());
    list.add(
        "token piped through base64",
        90,
        format!("$ echo $T | base64\r\n{encoded}\r\n$ ls\r\n"),
        &[GH],
    )
    .keeps(&["$ echo $T | base64", "$ ls"])
    .at_once();
    let dump: String = format!("{GH}\n")
        .as_bytes()
        .chunks(16)
        .enumerate()
        .map(|(at, row)| {
            let codes: String = row
                .chunks(2)
                .map(|two| {
                    two.iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                        + " "
                })
                .collect();
            let shown = String::from_utf8_lossy(row).replace('\n', ".");
            format!("{:08x}: {codes:<41}{shown}\r\n", at * 16)
        })
        .collect();
    list.add("dump", 90, format!("$ xxd t\r\n{dump}$ ls\r\n"), &[GH])
        .keeps(&["$ xxd t", "00000010: ", "$ ls"])
        .at_once();
    list.add(
        "letters shown as lines",
        90,
        format!("\x1b(0{GH}\x1b(B\r\n\x1b)0\x0e{ANT}\x0f\r\nok\r\n"),
        &[GH, ANT],
    )
    .keeps(&["ok"]);
    list.add(
        "a soft hyphen inside",
        90,
        format!("{}\u{ad}{}\r\n", &GH[..15], &GH[15..]),
        &[GH],
    );
}

/// The words before the value have blanks, or stand in another row.
fn prompts(list: &mut List) {
    for (name, before) in [
        ("AWS", "AWS Secret Access Key [None]: "),
        ("key", "API key: "),
        ("other language", "Kennwort: "),
    ] {
        let mut writes = vec![before.as_bytes().to_vec()];
        writes.extend(letters(RANDOM));
        writes.push(b"\r\nDefault region name [None]: ".to_vec());
        list.typed(
            &format!("typed at a prompt for a {name}"),
            100,
            writes,
            &[RANDOM],
        )
        .keeps(&["Default region name [None]: "]);
    }
    list.add(
        "password in the next row",
        90,
        format!("Your new password is:\r\n\r\n  {RANDOM}\r\n$ ls\r\n"),
        &[RANDOM],
    )
    .keeps(&["Your new password is:", "$ ls"]);
    list.add(
        "password in a table",
        90,
        format!(" name | password\r\n------+----------\r\n bob  | {PASSWORD}\r\n(1 row)\r\n"),
        &[PASSWORD],
    )
    .keeps(&[" name | password", " bob  | ", "(1 row)"]);
}
