//! The real reader, run by /bin/sh against fixture directories.
use super::{
    Error,
    read::{FILTER, READER, answer, command},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Host(PathBuf);

impl Host {
    fn new(name: &str) -> Self {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("ghostty-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
        Self(root)
    }

    fn write(&self, path: &str, text: &str) -> &Self {
        let path = self.0.join(path);
        path.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&path, text))
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        self
    }

    fn config(&self, text: &str) -> &Self {
        self.write(".config/ghostty/config", text)
    }

    fn run_with(&self, set: impl FnOnce(&mut Command)) -> Output {
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", &command()])
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("GHOSTTY_RESOURCES_DIR");
        set(&mut shell);
        shell.output().unwrap_or_else(|error| panic!("{error}"))
    }

    /// The colour lines the reader printed, between its frame.
    fn lines(&self) -> Vec<String> {
        body(&self.run_with(|_| {}))
    }

    fn status(&self) -> Option<i32> {
        let output = self.run_with(|_| {});
        assert!(output.stdout.is_empty(), "{output:?}");
        output.status.code()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn body(output: &Output) -> Vec<String> {
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<_> = text.lines().map(str::to_owned).collect();
    match lines.as_slice() {
        [first, middle @ .., last] if first == "ghostty-colours 1" && last == "end" => {
            middle.to_vec()
        }
        _ => panic!("frame: {text}"),
    }
}

#[test]
fn the_command_is_fixed_text_that_every_login_shell_passes_on() -> io::Result<()> {
    for text in [READER, FILTER] {
        assert!(!text.contains('\''), "ends the quoted argument");
    }
    let command = crate::remote_sh::command(&command());
    assert!(command.len() < 16 * 1024);
    assert!(command.bytes().all(|byte| matches!(byte, b' '..=b'~')));
    assert!(!command.contains("\\\\"), "fish joins a double backslash");
    assert!(!command.contains('!'), "csh recalls an earlier command");
    let host = Host::new("login-shells");
    host.config("theme = A\nforeground = \"red\"\npalette = 1=#fff\n")
        .write(".config/ghostty/themes/A", "background = blue\r\n");
    let mut ran = 0;
    for shell in ["sh", "bash", "zsh", "fish", "tcsh", "csh", "mksh"] {
        let output = match Command::new(shell)
            .args(["-c", &command])
            .current_dir(&host.0)
            .env("HOME", &host.0)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("GHOSTTY_RESOURCES_DIR")
            .output()
        {
            Ok(output) => output,
            // Not on this machine.
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        assert_eq!(
            body(&output),
            ["background = blue", "foreground = red", "palette = 1=#fff"],
            "{shell}"
        );
        ran += 1;
    }
    assert!(ran > 0, "no shell ran it");
    Ok(())
}

#[test]
fn only_colour_lines_leave_the_host() {
    let host = Host::new("colours-only");
    host.config(
        "# background = #000000\n\
         command = /usr/bin/secret --token=abc\n\
         \tbackground=#112233  \r\n\
         env = API_KEY=hunter2\n\
         title = secret\n\
         foreground = \"ffffff\"\n\
         palette = 3=#010203\n\
         palette = 300 = nonsense!\n\
         cursor-color = $(touch pwned)\n\
         selection-foreground = cell-foreground\n\
         keybind = ctrl+a=text:background\n",
    );
    assert_eq!(
        host.lines(),
        [
            "background = #112233",
            "foreground = ffffff",
            "palette = 3=#010203",
            "selection-foreground = "
        ]
    );
    assert!(!host.0.join("pwned").exists());
}

#[test]
fn a_host_without_a_config_says_so_and_xdg_must_be_absolute() {
    let host = Host::new("missing");
    assert_eq!(host.status(), Some(44));
    host.write("alternate dir/ghostty/config.ghostty", "background = red\n");
    let alternate = host.0.join("alternate dir");
    let output = host.run_with(|shell| {
        shell.env("XDG_CONFIG_HOME", &alternate);
    });
    assert_eq!(body(&output), ["background = red"]);
    let output = host.run_with(|shell| {
        shell.env("XDG_CONFIG_HOME", "alternate dir");
    });
    assert_eq!(output.status.code(), Some(44));
}

#[test]
fn old_new_and_mac_config_names_are_read_in_ghosttys_order() {
    let host = Host::new("names");
    let mac = "Library/Application Support/com.mitchellh.ghostty";
    host.write(&format!("{mac}/config.ghostty"), "background = 444444\n")
        .write(&format!("{mac}/config"), "background = 333333\n")
        .write(".config/ghostty/config.ghostty", "background = 222222\n")
        .config("background = 111111\n");
    assert_eq!(
        host.lines(),
        ["111111", "222222", "333333", "444444"].map(|colour| format!("background = {colour}"))
    );
}

#[test]
fn includes_follow_their_file_and_win_and_a_cycle_ends() {
    let host = Host::new("includes");
    host.config(
        "config-file = more/a b.conf\nconfig-file = ?absent.conf\nconfig-file = ?\"~/own.conf\"\nbackground = 111111\n",
    )
    .write(
        ".config/ghostty/more/a b.conf",
        "background = 222222\nconfig-file = ../config\nconfig-file = ../more/a b.conf\nconfig-file = deep.conf\n",
    )
    .write(".config/ghostty/more/deep.conf", "background = 444444\n")
    .write("own.conf", "background = 333333\n");
    assert_eq!(
        host.lines(),
        ["111111", "222222", "333333", "444444"].map(|colour| format!("background = {colour}"))
    );
}

#[test]
fn a_pattern_in_a_config_is_a_file_name_not_a_pattern() {
    let host = Host::new("patterns");
    // The shell starts in the home directory: the first file would match the
    // reader's own "i *.conf" line, the second is what it would then include.
    host.config("background = red\nconfig-file = *.conf\n")
        .write("i other.conf", "")
        .write(".config/ghostty/other.conf", "background = blue\n");
    assert_eq!(host.lines(), ["background = red"]);
}

#[test]
fn a_theme_comes_first_and_the_configs_own_colours_win() {
    let host = Host::new("theme");
    host.config("background = 111111\ntheme = light:Day,dark:My Night (1)\n")
        .write(
            ".config/ghostty/themes/My Night (1)",
            "background = 222222\npalette = 1=#ff0000\ntheme = Day\nconfig-file = /etc/passwd\n",
        )
        .write(".config/ghostty/themes/Day", "background = ffffff\n");
    assert_eq!(
        host.lines(),
        [
            "background = 222222",
            "palette = 1=#ff0000",
            "background = 111111"
        ]
    );
    // The user's directory first, then the resources directory.
    host.config("theme = \"Nord\"\n")
        .write("resources/themes/Nord", "background = 2e3440\n");
    let resources = host.0.join("resources");
    let output = host.run_with(|shell| {
        shell.env("GHOSTTY_RESOURCES_DIR", &resources);
    });
    assert_eq!(body(&output), ["background = 2e3440"]);
    host.config("theme = Nord\ntheme =\nforeground = red\n");
    assert_eq!(host.lines(), ["foreground = red"]);
}

#[test]
fn a_theme_name_is_data_and_never_a_path_or_a_command() {
    let host = Host::new("theme-names");
    host.write("outside", "background = 123456\n")
        .write(".config/ghostty/themes/sub/inner", "background = 123456\n")
        .write(".config/ghostty/themes/Real", "background = 123456\n");
    let absolute = host.0.join("outside");
    for name in [
        "../../../outside",
        "sub/inner",
        "..",
        ".",
        "*",
        "Rea?",
        "$(touch pwned)",
        "`touch pwned`",
        "; touch pwned",
        "-rf",
        "light:Real",
        &absolute.display().to_string(),
        &"x".repeat(200),
    ] {
        host.config(&format!("theme = {name}\nforeground = red\n"));
        assert_eq!(host.status(), Some(47), "{name}");
    }
    assert!(!host.0.join("pwned").exists());
    assert!(!host.0.join(".config/ghostty/themes/pwned").exists());
}

#[test]
fn size_file_count_and_depth_are_bounded() {
    let host = Host::new("bounds");
    host.config(&"# padding\n".repeat(7000));
    assert_eq!(host.status(), Some(45));
    let many: String = (0..40).map(|n| format!("config-file = f{n}\n")).collect();
    host.config(&many);
    for n in 0..40 {
        host.write(&format!(".config/ghostty/f{n}"), "background = red\n");
    }
    assert_eq!(host.status(), Some(48));
    host.config("config-file = d0\n");
    for n in 0..12 {
        host.write(
            &format!(".config/ghostty/d{n}"),
            &format!("config-file = d{}\n", n + 1),
        );
    }
    assert_eq!(host.status(), Some(48));
    // A loop of names that never exist ends too.
    let absent: String = (0..200)
        .map(|n| format!("config-file = ?no{n}\n"))
        .collect();
    host.config(&absent);
    assert_eq!(host.status(), Some(48));
}

#[test]
fn only_regular_files_are_opened() -> io::Result<()> {
    let host = Host::new("special");
    fs::create_dir_all(host.0.join(".config/ghostty"))?;
    let made = Command::new("mkfifo")
        .arg(host.0.join(".config/ghostty/config"))
        .status()?;
    assert!(made.success());
    assert_eq!(host.status(), Some(44));
    fs::remove_file(host.0.join(".config/ghostty/config"))?;
    // Dotfile managers link the config.
    host.write("dotfiles/ghostty", "background = red\n");
    std::os::unix::fs::symlink(
        host.0.join("dotfiles/ghostty"),
        host.0.join(".config/ghostty/config"),
    )?;
    assert_eq!(host.lines(), ["background = red"]);
    Ok(())
}

#[test]
fn nothing_is_written_on_the_host() {
    fn files(directory: &Path, found: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(directory).unwrap_or_else(|error| panic!("{error}")) {
            let path = entry.unwrap_or_else(|error| panic!("{error}")).path();
            if path.is_dir() {
                files(&path, found);
            }
            found.push(path);
        }
        found.sort();
    }
    let host = Host::new("read-only");
    host.config("theme = A\nbackground = red\nconfig-file = b\n")
        .write(".config/ghostty/themes/A", "foreground = red\n")
        .write(".config/ghostty/b", "cursor-color = red\n");
    let (mut before, mut after) = (Vec::new(), Vec::new());
    files(&host.0, &mut before);
    assert_eq!(host.lines().len(), 3);
    files(&host.0, &mut after);
    assert_eq!(before, after);
}

#[test]
fn each_exit_has_its_own_short_reason() {
    for (status, error) in [
        (44, Error::Missing),
        (45, Error::TooLarge),
        (46, Error::Denied),
        (47, Error::ThemeMissing),
        (48, Error::TooLarge),
        (49, Error::Failed),
        (127, Error::Failed),
    ] {
        assert_eq!(answer(Some(status), b""), Err(error));
        assert!(error.message("studio").contains("studio"));
        assert!(!error.message("studio").contains('{'));
    }
    assert_eq!(answer(None, b""), Err(Error::Failed));
    assert_eq!(answer(Some(0), b""), Err(Error::Malformed));
    assert_eq!(
        Error::Missing.message("studio"),
        "No Ghostty colours found on studio."
    );
}
