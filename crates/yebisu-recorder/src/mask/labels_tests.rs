//! What the words around a value give away, and what they do not. All secrets
//! are made up.

use crate::mask::{rules::Rules, tests::rules};

const RANDOM: &str = "Tr7mQ9xLw3Kd8Vz2Np5R";
const PASSWORD: &str = "hunter2hunter2";

fn values(rules: &Rules, line: &str) -> Vec<String> {
    let spans = rules.spans_of(line).into_iter();
    spans.map(|span| line[span.range].to_owned()).collect()
}

/// In each line `@` is a random value and `~` a password; both have to go, and
/// all of the rest has to stay.
fn check(lines: &[&str]) {
    let rules = rules();
    for line in lines {
        let value = if line.contains('@') { RANDOM } else { PASSWORD };
        let text = line.replace(['@', '~'], value);
        assert_eq!(values(&rules, &text), [value], "{text}");
    }
}

#[test]
fn labels_with_blanks_and_short_ones() {
    check(&[
        "API key: @",
        "Secret Key: @",
        "Auth key: @",
        "Account key = '@'",
        "AWS Secret Access Key [None]: @",
        "your API key is @",
        "PresharedKey = @",
        "AccountName=acme;AccountKey=@;EndpointSuffix=x",
        "signing_key=@",
        r#"{"client-key": "@"}"#,
        "db_pass=~",
        "pw: ~",
        "pass: ~",
        "pwd: ~",
        "PW：~",
        "Server=db;Pwd=~",
        "dbPass: '~'",
        "the password is ~",
        "The new password was \"~\"",
        "password for bob: ~",
        "    password    ~",
        "machine api.test login bob password ~",
        "db.internal:5432:app:bob:~",
        r#"{"user":"bob","password":"~"}"#,
        "'db-passwd' => 'x', 'passwd': '~'",
    ]);
}

#[test]
fn short_passwords_and_those_with_blanks() {
    let rules = rules();
    for (line, value) in [
        ("passwd: hunter2", "hunter2"),
        (r#"{"password":"hunter2"}"#, "hunter2"),
        (
            r#"{"password": "correct horse battery"}"#,
            "correct horse battery",
        ),
        (
            "tool --password \"correct horse battery\"",
            "correct horse battery",
        ),
        ("curl -u 'bob:pa ss wo rd 9' https://x", "pa ss wo rd 9"),
        ("PIN: 4711", "4711"),
    ] {
        assert_eq!(values(&rules, line), [value], "{line}");
    }
}

#[test]
fn variables_that_other_shells_set() {
    check(&[
        "set -gx MY_SIGNING_KEY @",
        "set -x DB_PASSWORD ~",
        "setenv API_TOKEN @",
        "ENV DB_PASSWORD ~",
        "$env:MY_KEY = '@'",
        "declare -x MY_KEY=\"@\"",
    ]);
}

#[test]
fn passwords_as_arguments() {
    check(&[
        "sshpass -p ~ ssh bob@h",
        "sshpass -p '~' ssh h",
        "docker login -u bob -p ~ reg.io",
        "redis-cli -h x -a ~ ping",
        "mongosh --host x -u bob -p ~",
        "7z a -p~ x.7z d",
        "openssl rsa -passin pass:~ -in k",
        "kubectl create secret generic x --from-literal=db=~",
        "echo ~ | sudo -S ls",
        "echo '~' | docker login --password-stdin",
        "mysql -uroot -p~ db",
        "htpasswd -bc file bob ~",
        "smbclient -U bob%~ //h/x",
        "ldapsearch -x -w ~ -b dc=x",
        "wget --http-password=~ https://x",
        "curl --user bob:~ https://x",
        "app --db-password ~ --port 80",
    ]);
}

#[test]
fn hashes_keys_and_phrases_with_a_form_of_their_own() {
    let rules = rules();
    let hash = "$6$Zx8Qw7Er$q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgUaTeQiWoEq7Zt3Lw9Xk2V";
    assert_eq!(values(&rules, &format!("bob:{hash}:19000:0")), [hash]);
    let words = "ripple scissors kick mammal hire column oak again sun offer wealth tomorrow";
    assert_eq!(values(&rules, &format!("Seed phrase: {words}")), [words]);
    let login = "Ym9iOmh1bnRlcjJodW50ZXIyeHl6"; // bob:hunter2hunter2xyz
    assert_eq!(values(&rules, &format!(r#""auth": "{login}""#)), [login]);
    let number = "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgUaTeQiWoEx8A";
    assert_eq!(
        values(&rules, &format!(r#"{{"kty":"EC","d":"{number}"}}"#)),
        [number]
    );
    let pair = [
        ["AKIA", "Q3EGZ7XW2M5N8KTP"].concat(),
        ["q7Zt3Lw9Xk2Vb8Nm", "4Rf6Hj1Yc5Pd0SgUaTeQiWoE"].concat(),
    ];
    assert_eq!(values(&rules, &pair.join(",")), pair);
    // The end of a time is no part of a word.
    assert_eq!(
        values(&rules, &format!("12:03:34{}", pair[0])),
        [pair[0].clone()]
    );
    for link in ["reset?t=", "invite/", "login/confirm?code="] {
        let link = format!("https://x.test/{link}{RANDOM}");
        assert_eq!(values(&rules, &link), [RANDOM], "{link}");
    }
}

#[test]
fn sentences_in_japanese() {
    check(&[
        "パスワードを~に変更しました",
        "パスワード ~ でログイン",
        "パスワード（~）",
        "パスワード→~",
        "パスワードは以下の通り：~",
        "仮パスワードです：~",
        "APIキーは次の値です: @",
        "トークン（@）を設定",
        "秘密鍵のパス：~",
        "ログイン情報 bob / ~",
        "ハスワート: ~",
    ]);
    let rules = rules();
    let phrase = "桜の花びら舞う夜に2026";
    assert_eq!(values(&rules, &format!("パスワード: {phrase}")), [phrase]);
    assert_eq!(
        values(&rules, &format!("合言葉：「{phrase}」です")),
        [phrase]
    );
}

#[test]
fn other_languages() {
    check(&[
        "Passwort: ~",
        "Kennwort: ~",
        "Mot de passe : ~",
        "contraseña: ~",
        "пароль: ~",
        "密码: ~",
        "비밀번호: ~",
    ]);
}

#[test]
fn words_about_secrets_are_none() {
    let rules = rules();
    for line in [
        "password is required",
        "No password was requested.",
        "The password is stored in the keychain",
        r#"<input type="password" name="password">"#,
        r#"{"password": "string", "pass": "$PASS"}"#,
        r#"label = {"pass": "Password"}"#,
        "pass: 120ms, fail: 3",
        "pwd: /home/user/x1",
        "let mut pass = 0_usize;",
        "let pw = get_pw_entry(&mut buf);",
        "pub pw_passwd: *mut c_char,",
        "sha2_pass: Output<Sha512>,",
        "press any key: F12",
        "access key: Ctrl+C",
        "signing_key: SigningKey,",
        "Private key: ~/.ssh/id_ed25519",
        "Private key: id_ed25519",
        "session key: 12",
        "--pass-through value",
        "docker login -u bob --password-stdin",
        "docker run -p 8080:80 nginx",
        "redis-cli -a $PASS",
        "echo done | sudo tee x",
        "set -x ls",
        "src/main.rs:12:5:warning:unused1",
        "https://x.test/login?next=/home",
        "the key: value pairs",
        "tokens: 1,204",
        "$1$2 and $5 or $6",
        "パスワード: 8文字以上の英数字",
        "パスワード: 未設定です",
        "パスワードを忘れた場合",
        "トークン数: 12345",
        "トークン（約 12k）",
        "合言葉: なし（要設定）",
        "Passwort: erforderlich",
    ] {
        assert_eq!(values(&rules, line), Vec::<String>::new(), "{line}");
    }
}

#[test]
fn a_value_ends_at_the_border_of_a_pane() {
    let rules = rules();
    let line = format!("curl -H \"x-api-key: {RANDOM}│other");
    assert_eq!(values(&rules, &line), [RANDOM]);
    assert_eq!(values(&rules, "password: hunter2 │ next pane"), ["hunter2"]);
    // An ASCII bar can be part of a password.
    assert_eq!(values(&rules, "DB_PASSWORD=hunt|er2"), ["hunt|er2"]);
}

#[test]
fn a_typed_value_is_known_by_the_same_words() {
    let rules = rules();
    for line in [
        "AWS Secret Access Key [None]: wJa",
        "API key: Tr7",
        "pass: hunt",
        "db_pwd=hunt",
        "$ set -gx API_TOKEN Tr7",
        "$ tool --password hunt",
        "Kennwort: hunt",
        "パスワードは「hunt",
        "password for x [none]: hunt",
    ] {
        let open = rules.unfinished(line, true);
        assert!(open.is_some_and(|(_, is_secret)| is_secret), "{line}");
        assert_eq!(rules.unfinished(line, false), None, "{line}");
    }
    for line in ["pwd: /home", "pass: 12", "$ make test"] {
        assert_eq!(rules.unfinished(line, true), None, "{line}");
    }
}
