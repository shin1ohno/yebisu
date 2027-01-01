//! What reaches a screen, and the secrets in it. All secrets are made up.

/// One way a secret gets into a recording.
pub(super) struct Scenario {
    pub name: String,
    pub cols: u16,
    pub rows: u16,
    /// What the program writes, in the pieces it writes it in.
    pub writes: Vec<Vec<u8>>,
    pub secrets: Vec<String>,
    /// Text that has to stay readable.
    pub keeps: Vec<&'static str>,
    /// The first half alone gives nothing away, and nobody can know that a
    /// second one comes: a pause of seconds between them is not covered.
    pub at_once: bool,
}

pub(super) const GH: &str = "ghp_a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8";
pub(super) const ANT: &str = "sk-ant-api03-Zx8Qw7Er6Ty5Ui4Op3As2Df1Gh0Jk9Lz8Xc7Vb6Nm5";
pub(super) const JWT: &str = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiI4MTkyMzc0NjUiLCJuYW1lIjoiUTd6In0.Kq3Vw8Zt1Yb6Nc4Rm9Xf2Hs7Lp5Jd0Ge8Ua";
/// An OpenSSH key; the first line has the usual beginning.
pub(super) const PEM: [&str; 4] = [
    "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtzc2gtZW",
    "QyNTUxOQAAACDkq9Zr1x7m2n3b4v5c6x7z8a9s0d1f2g3h4j5k6l7q8w9e0r1t2y3u4i5o",
    "8Kx2Vq9Lm4Tz7Wb1Yc6Nd3Rf5Hg0Js8Pa2Ue4Xi7Zo9Mk1Bv3Cn6Dl5Fw0Gt8Ej2Ih4QzR",
    "Aq7Rb2Sc9Td4Ue1Vf6Wg3Xh8Yi5Zj0Ak==",
];

pub(super) fn boxed(text: &str, width: usize) -> String {
    let characters: Vec<char> = text.chars().collect();
    characters
        .chunks(width)
        .map(|chunk| {
            let text: String = chunk.iter().collect();
            format!("│ {text:<width$} │\r\n")
        })
        .collect()
}

pub(super) fn pem() -> String {
    format!(
        "-----BEGIN OPENSSH PRIVATE KEY-----\r\n{}\r\n-----END OPENSSH PRIVATE KEY-----\r\n",
        PEM.join("\r\n")
    )
}

pub(super) struct List(Vec<Scenario>);

impl List {
    pub fn add(
        &mut self,
        name: &str,
        cols: u16,
        text: impl Into<Vec<u8>>,
        secrets: &[&str],
    ) -> &mut Scenario {
        self.typed(name, cols, vec![text.into()], secrets)
    }

    pub fn typed(
        &mut self,
        name: &str,
        cols: u16,
        writes: Vec<Vec<u8>>,
        secrets: &[&str],
    ) -> &mut Scenario {
        self.0.push(Scenario {
            name: name.to_owned(),
            cols,
            rows: 24,
            writes,
            secrets: secrets.iter().map(|secret| (*secret).to_owned()).collect(),
            keeps: Vec::new(),
            at_once: false,
        });
        let last = self.0.len() - 1;
        &mut self.0[last]
    }
}

impl Scenario {
    pub fn keeps(&mut self, text: &[&'static str]) -> &mut Self {
        self.keeps.extend(text);
        self
    }

    pub fn at_once(&mut self) -> &mut Self {
        self.at_once = true;
        self
    }

    pub fn rows(&mut self, rows: u16) -> &mut Self {
        self.rows = rows;
        self
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.writes.concat()
    }
}

pub(in crate::mask) fn all() -> Vec<Scenario> {
    let mut list = List(Vec::new());
    whole(&mut list);
    broken(&mut list);
    grown(&mut list);
    labelled(&mut list);
    keys(&mut list);
    unseen(&mut list);
    super::layouts::add(&mut list);
    super::joins::add(&mut list);
    list.0
}

/// On one line, in one go.
fn whole(list: &mut List) {
    list.add(
        "assignment",
        120,
        format!("export GITHUB_TOKEN={GH}\r\nnext line\r\n"),
        &[GH],
    )
    .keeps(&["export GITHUB_TOKEN=", "next line"]);
    list.add("bare", 120, format!("$ echo\r\n{GH}\r\n$ ls\r\n"), &[GH])
        .keeps(&["$ echo", "$ ls"]);
    list.add(
        "after Japanese",
        120,
        format!("トークンは{GH}です。鍵{ANT}を使う\r\n"),
        &[GH, ANT],
    )
    .keeps(&["トークンは", "です。鍵", "を使う"]);
    list.add(
        "AWS after Japanese",
        120,
        "キーはAKIAQ3EGZ7XW2M5N8KTPです\r\n",
        &["AKIAQ3EGZ7XW2M5N8KTP"],
    )
    .keeps(&["キーは", "です"]);
    list.add(
        "after an escaped line end",
        120,
        format!(r#"{{"text":"token\n{GH}\nAKIAQ3EGZ7XW2M5N8KTP"}}"#),
        &[GH, "AKIAQ3EGZ7XW2M5N8KTP"],
    );
    list.add(
        "web token",
        160,
        format!("got {JWT} from server\r\n"),
        &[JWT],
    )
    .keeps(&["got ", " from server"]);
    list.add(
        "coloured inside",
        120,
        format!(
            "{}\x1b[1;31m{}\x1b[0m{}\r\n",
            &GH[..12],
            &GH[12..20],
            &GH[20..]
        ),
        &[GH],
    );
    list.add(
        "cut by an ellipsis",
        80,
        format!("│ {}… │ active │\r\n", &GH[..18]),
        &[&GH[..18]],
    )
    .keeps(&["active"]);
    list.add(
        "repeated characters",
        80,
        "sk-ant-api03-Zx8Qw7Er6Ty5U\x1b[5b4Op3As2Df1Gh0Jk9\r\n",
        &["sk-ant-api03-Zx8Qw7Er6Ty5UUUUUU4Op3As2Df1Gh0Jk9"],
    );
    list.add(
        "hidden text",
        120,
        format!("\x1b[8m{GH}\x1b[0m visible\r\n"),
        &[GH],
    )
    .keeps(&["visible"]);
    list.add(
        "synchronized update",
        120,
        format!("\x1b[?2026h\x1b[2Jkey: {ANT}\x1b[?2026l"),
        &[ANT],
    );
    list.add(
        "web hook",
        120,
        // In two parts here and below: a scanner for lost secrets reads this file too.
        [
            "https://hooks.slack.com/services/",
            "T0AB1CD2E/B3FG4HI5J/aB3dE5fG7hJ9kL1mN3pQ5rS7\r\n",
        ]
        .concat(),
        &["aB3dE5fG7hJ9kL1mN3pQ5rS7"],
    );
    list.add(
        "invisible characters inside",
        120,
        format!("{}\u{200b}{}\r\n", &GH[..15], &GH[15..]),
        &[GH],
    );
    for (name, kind, value) in [
        ("npm", "npm_", "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5"),
        (
            "Tailscale",
            "tskey-auth-",
            "kAbCdEfGh1CNTRL-aBcDeFgHiJkLmNoPqRsTuVwXyZ",
        ),
        (
            "Linear",
            "lin_api_",
            "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5bC7d",
        ),
        (
            "1Password",
            "ops_",
            "eyJzaWduSW5BZGRyZXNzIjoibXkuMXBhc3N3b3JkLmNvbSIsInVzZXJBdXRoIjp7fX0",
        ),
        (
            "Telegram",
            "8123456789:",
            "AAE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5b",
        ),
    ] {
        let token = &*[kind, value].concat();
        list.add(name, 120, format!("using {token} now\r\n"), &[token])
            .keeps(&["using ", " now"]);
    }
}

/// Over several rows, or not from left to right.
fn broken(list: &mut List) {
    list.add(
        "wrapped by the terminal",
        30,
        format!("token is {GH} ok\r\n"),
        &[GH],
    )
    .keeps(&["token is ", " ok"]);
    list.add(
        "wrapped three times",
        18,
        format!("{ANT}\r\nend\r\n"),
        &[ANT],
    )
    .keeps(&["end"]);
    list.add(
        "wrapped and scrolled out",
        20,
        format!("{ANT}{}", "\r\nline".repeat(8)),
        &[ANT],
    )
    .rows(4);
    list.add(
        "scrolls out while it is written",
        12,
        format!("a\r\nb\r\n{JWT}\r\nc"),
        &[JWT],
    )
    .rows(3);
    list.add("wrapped in a box", 60, boxed(ANT, 30), &[ANT]);
    list.add(
        "wrapped in a box behind a label",
        60,
        boxed(&format!("GITHUB_TOKEN={GH} and more text"), 30),
        &[GH],
    )
    .keeps(&["and mo", "re text"]);
    list.add(
        "broken inside the prefix",
        60,
        boxed(&format!("here is the long key you want gh{}", &GH[2..]), 32),
        &[GH],
    )
    .at_once();
    list.add("wrapped web token in a box", 60, boxed(JWT, 40), &[JWT]);
    list.add(
        "password in an address in a box",
        60,
        boxed(
            "postgres://service:Zx8Qw7Er6Ty5Ui4Op3@db.internal:5432/app",
            28,
        ),
        &["Zx8Qw7Er6Ty5Ui4Op3"],
    );
    let halves = |left: &str, right: &str| format!("{left:<38}│ {right:<38}\r\n");
    list.add(
        "next to another pane",
        80,
        [
            halves(&format!("$ echo {}", &ANT[..31]), "running tests"),
            halves(&ANT[31..], "test result: ok"),
            halves("$ ", "done"),
        ]
        .concat(),
        &[ANT],
    )
    .keeps(&["running tests", "test result: ok", "done"]);
    list.add(
        "indented without a box",
        80,
        format!(
            "  ⎿  {}\r\n     {}\r\n     ok then\r\n",
            &ANT[..30],
            &ANT[30..]
        ),
        &[ANT],
    )
    .keeps(&["ok then"]);
    list.add(
        "tail before head",
        120,
        format!("\x1b[1;20H{}\x1b[1;1Htoken: {}\r\n", &GH[12..], &GH[..12]),
        &[GH],
    )
    .at_once();
    list.add(
        "column by column",
        120,
        {
            let mut text = String::new();
            for (at, character) in GH
                .chars()
                .enumerate()
                .filter(|(at, _)| at % 2 == 0)
                .chain(GH.chars().enumerate().filter(|(at, _)| at % 2 == 1))
            {
                text += &format!("\x1b[3;{}H{character}", at + 5);
            }
            text + "\r\n"
        },
        &[GH],
    );
    list.add(
        "a letter is put in later",
        120,
        format!(
            "{}{}\x1b[{}D\x1b[@{}\r\n",
            &GH[..10],
            &GH[11..],
            GH.len() - 11,
            &GH[10..11]
        ),
        &[GH],
    );
    list.add(
        "a letter too much is taken out",
        120,
        format!(
            "{}x-{}\x1b[{}D\x1b[2P\r\n",
            &GH[..10],
            &GH[10..],
            GH.len() - 8
        ),
        &[GH],
    );
    list.add(
        "moved down with the rows",
        80,
        format!("\x1b[1;1H{ANT}\x1b[1;1H\x1b[3Lnew first line\x1b[10;1H"),
        &[ANT],
    )
    .keeps(&["new first line"]);
    list.add(
        "erased from below",
        60,
        format!(
            "{}\x1b[2K\x1b[1A\x1b[2K\x1b[1A\x1b[2Kgone\r\n",
            boxed(ANT, 20).trim_end()
        ),
        &[ANT],
    )
    .keeps(&["gone"]);
    list.add(
        "left behind on the other screen",
        80,
        format!("\x1b[?1049h\x1b[H{ANT}\x1b[?1049lback\r\n"),
        &[ANT],
    )
    .keeps(&["back"]);
    list.add(
        "scrolls in a region",
        60,
        format!(
            "\x1b[2;5r\x1b[5;1H{}{}",
            boxed(ANT, 20).trim_end(),
            "\r\nmore".repeat(5)
        ),
        &[ANT],
    )
    .rows(6);
    list.add(
        "a tab stop away",
        80,
        format!("name\tvalue\r\nkey\t{GH}\r\n"),
        &[GH],
    )
    .keeps(&["value"]);
}

/// Letter by letter, and drawn again each time.
fn grown(list: &mut List) {
    let letters =
        |text: &str| -> Vec<Vec<u8>> { text.chars().map(|c| c.to_string().into_bytes()).collect() };
    let with = |before: &str, mut writes: Vec<Vec<u8>>, after: &str| {
        writes.insert(0, before.as_bytes().to_vec());
        writes.push(after.as_bytes().to_vec());
        writes
    };
    list.typed(
        "typed at a prompt",
        120,
        with("$ export GITHUB_TOKEN=", letters(GH), "\r\n$ "),
        &[GH],
    );
    list.typed(
        "typed without a label",
        120,
        with("paste key: ", letters(ANT), "\r\nthanks\r\n"),
        &[ANT],
    )
    .keeps(&["paste key: ", "thanks"]);
    list.typed(
        "typed password",
        120,
        with("$ export DB_PASSWORD=", letters("hunter2hunter2"), "\r\n"),
        &["hunter2hunter2"],
    );
    list.typed(
        "typed short password",
        80,
        with("password: ", letters("hunter2"), "\r\nok\r\n"),
        &["hunter2"],
    )
    .keeps(&["ok"]);
    let redrawn = |before: &str, value: &str, start: &str| -> Vec<Vec<u8>> {
        (1..=value.len())
            .map(|end| format!("{start}{before}{}", &value[..end]).into_bytes())
            .collect()
    };
    list.typed(
        "prompt drawn again for each letter",
        120,
        with("", redrawn("$ export TOKEN=", GH, "\r\x1b[K"), "\r\n"),
        &[GH],
    );
    list.typed(
        "password drawn again for each letter",
        120,
        with(
            "",
            redrawn("$ export DB_PASSWORD=", "hunter2hunter2", "\r"),
            "\r\n",
        ),
        &["hunter2hunter2"],
    );
    list.typed(
        "a program draws its box again for each letter",
        70,
        {
            (1..=ANT.len())
                .map(|end| {
                    let inside = boxed(&format!("> {}", &ANT[..end]), 30);
                    let rows = inside.matches('\n').count();
                    format!(
                        "{inside}status line\x1b[2K\r{}",
                        "\x1b[1A\x1b[2K".repeat(rows)
                    )
                    .into_bytes()
                })
                .chain([b"\r\nsent\r\n".to_vec()])
                .collect()
        },
        &[ANT],
    )
    .keeps(&["sent"]);
    list.typed(
        "a narrow field shows the end",
        40,
        {
            (1..=ANT.len())
                .map(|end| format!("\r\x1b[K> {}", &ANT[end.saturating_sub(20)..end]).into_bytes())
                .chain([format!("\r\x1b[K{ANT}\r\n").into_bytes()])
                .collect()
        },
        &[ANT],
    )
    .at_once();
    list.typed(
        "streamed in pieces",
        120,
        ANT.as_bytes().chunks(7).map(<[u8]>::to_vec).collect(),
        &[ANT],
    );
    list.typed(
        "taken back letter by letter",
        120,
        with("password: hunter2", vec![b"\x08 \x08".to_vec(); 7], "\r\n"),
        &["hunter2"],
    );
}

/// Known by the words before them.
fn labelled(list: &mut List) {
    for (text, secret) in [
        (
            "Password: correct horse battery staple",
            "correct horse battery staple",
        ),
        (
            "DB_PASSWORD=Tr0ub4dor&3;xyzzyPlugh",
            "Tr0ub4dor&3;xyzzyPlugh",
        ),
        (
            "REDIS=redis://:s3cr3tpassw0rd@cache:6379/0",
            "s3cr3tpassw0rd",
        ),
        ("postgres://app:s3cr3tpassw0rd@db:5432/x", "s3cr3tpassw0rd"),
        (
            "postgres://app:s3cr3t/p@ssw0rd@db:5432/x",
            "s3cr3t/p@ssw0rd",
        ),
        (
            "> Authorization: Basic YWxpY2U6d29uZGVybGFuZDk5",
            "YWxpY2U6d29uZGVybGFuZDk5",
        ),
        (
            "> Cookie: session=9f8e7d6c5b4a39281706f5e4",
            "9f8e7d6c5b4a39281706f5e4",
        ),
        (
            "$ tool login --user bob --password hunter2hunter2",
            "hunter2hunter2",
        ),
        (
            "$ curl -u bob:hunter2hunter2 https://x.test",
            "hunter2hunter2",
        ),
        (
            "ENCRYPTION_KEY=9sKd8Jf7Hg6Lq5Wz4Xc3",
            "9sKd8Jf7Hg6Lq5Wz4Xc3",
        ),
        (
            "\x1b[36mpassword\x1b[0m\x1b[2m:\x1b[0m \x1b[33mhunter2hunter2\x1b[0m",
            "hunter2hunter2",
        ),
        ("パスワード: hunter2hunter2", "hunter2hunter2"),
        ("新しいパスワードは「hunter2hunter2」です", "hunter2hunter2"),
        ("APIキー＝9sKd8Jf7Hg6Lq5Wz4Xc3", "9sKd8Jf7Hg6Lq5Wz4Xc3"),
        ("password：hunter2hunter2", "hunter2hunter2"),
        ("認証コード: 493817", "493817"),
        ("! First copy your one-time code: 7F3K-9QXZ", "7F3K-9QXZ"),
        (
            "otpauth://totp/x:bob?secret=JBSWY3DPEHPK3PXP&issuer=x",
            "JBSWY3DPEHPK3PXP",
        ),
        (
            "$ openssl rand -base64 32\r\nq7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE=",
            "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0Sg/Ua+TeQiWoE=",
        ),
    ] {
        list.add(
            text.split(['=', ':']).next().unwrap_or(text),
            100,
            format!("{text}\r\n$ next\r\n"),
            &[secret],
        )
        .keeps(&["$ next"]);
    }
}

fn keys(list: &mut List) {
    let secrets: Vec<&str> = PEM.to_vec();
    list.add(
        "key block",
        80,
        format!("$ cat id\r\n{}$ ls\r\nREADME src\r\n", pem()),
        &secrets,
    )
    .keeps(&["$ cat id", "$ ls", "README src"]);
    list.add(
        "key block without its end",
        80,
        format!(
            "$ head -4 id\r\n-----BEGIN OPENSSH PRIVATE KEY-----\r\n{}\r\n$ ls -la\r\n",
            PEM[..3].join("\r\n")
        ),
        &PEM[..3],
    )
    .keeps(&["$ ls -la"]);
    list.add(
        "key block without its begin",
        80,
        format!(
            "$ tail id\r\n{}\r\n-----END OPENSSH PRIVATE KEY-----\r\n",
            PEM[1..].join("\r\n")
        ),
        &PEM[1..],
    )
    .at_once();
    list.add(
        "key block in a narrow terminal",
        40,
        format!("{}$ ls -la\r\n", pem()),
        &secrets,
    )
    .keeps(&["$ ls -la"]);
    list.add(
        "key block in a box with numbers",
        100,
        {
            pem()
                .lines()
                .enumerate()
                .map(|(at, line)| format!("│ {:>3} {line:<72} │\r\n", at + 1))
                .collect::<String>()
        },
        &secrets,
    );
    list.add(
        "key block as a difference",
        100,
        pem()
            .lines()
            .map(|line| format!("\x1b[32m+{line}\x1b[0m\r\n"))
            .collect::<String>(),
        &secrets,
    );
    list.add(
        "key block in a string",
        60,
        format!(
            "{{\"private_key\": \"{}\"}}\r\n",
            pem().replace("\r\n", "\\n")
        ),
        &secrets,
    );
    list.add(
        "key block, begin scrolled off",
        80,
        format!(
            "\x1b[?1049h\x1b[H{}\x1b[6;1H\x1b[7m:\x1b[m\r\n\x1b[K{}\r\n\x1b[7m:\x1b[m\x1b[?1049l",
            pem().lines().take(5).collect::<Vec<_>>().join("\r\n"),
            "-----END OPENSSH PRIVATE KEY-----"
        ),
        &secrets,
    )
    .rows(6);
    list.add(
        "one line of a key seen before",
        90,
        format!(
            "{}\x1b[2J\x1b[Hold:{}\r\nand {}\r\n",
            pem(),
            &PEM[1][20..60],
            &PEM[2][5..30]
        ),
        &secrets,
    )
    .keeps(&["and "]);
}

/// What the grid does not show.
fn unseen(list: &mut List) {
    list.add("title", 80, format!("\x1b]0;deploy {GH}\x07ok\r\n"), &[GH])
        .keeps(&["deploy ", "ok"]);
    list.add(
        "link",
        80,
        format!("\x1b]8;;https://x.test/?access_token={GH}\x1b\\link\x1b]8;;\x1b\\ more\r\n"),
        &[GH],
    )
    .keeps(&["https://x.test/", "link", " more"]);
    list.add(
        "status",
        80,
        format!("\x1b]7501;{{\"state\":\"working\",\"msg\":\"using {ANT}\"}}\x07"),
        &[ANT],
    )
    .keeps(&["working"]);
    list.add(
        "directory",
        80,
        format!("\x1b]7;file://host/tmp/{GH}/x\x07"),
        &[GH],
    )
    .keeps(&["file://host/tmp/"]);
    list.add(
        "clipboard",
        80,
        format!("\x1b]52;c;{}\x07copied\r\n", base64(GH.as_bytes())),
        &[GH],
    )
    .keeps(&["copied"]);
    list.add(
        "clipboard through tmux",
        80,
        format!(
            "\x1bPtmux;\x1b\x1b]52;c;{}\x07\x1b\\copied\r\n",
            base64(ANT.as_bytes())
        ),
        &[ANT],
    )
    .keeps(&["copied"]);
    list.add(
        "picture of kitty",
        80,
        format!("\x1b_Ga=T,f=100;{}\x1b\\after\r\n", base64(ANT.as_bytes())),
        &[ANT],
    )
    .keeps(&["a=T,f=100", "after"]);
    list.add(
        "private message",
        80,
        format!("\x1b^{GH}\x1b\\after\r\n"),
        &[GH],
    )
    .keeps(&["after"]);
    list.add(
        "title that grows",
        80,
        (1..=GH.len())
            .map(|end| format!("\x1b]2;login {}\x07", &GH[..end]))
            .collect::<String>(),
        &[GH],
    );
}

pub(super) fn base64(bytes: &[u8]) -> String {
    use ::base64::Engine;
    ::base64::engine::general_purpose::STANDARD.encode(bytes)
}
