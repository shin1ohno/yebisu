//! A program in front of a real terminal.

use std::{
    io::{BufRead as _, BufReader},
    process::{Child, ChildStdout, Command, Stdio},
};

/// `sleep` in front of a terminal of its own, which `script` provides.
pub struct Front {
    script: Child,
    /// Kept open: `script` ends when nobody reads what it copies.
    _output: BufReader<ChildStdout>,
    pub pid: i32,
}

impl Front {
    pub fn start() -> Self {
        let line = "echo $$; exec sleep 600";
        let mut command = Command::new("script");
        if cfg!(target_os = "linux") {
            command.args(["-qfc", line, "/dev/null"]);
        } else {
            command.args(["-q", "/dev/null", "/bin/sh", "-c", line]);
        }
        let mut script = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut number = String::new();
        let mut output = BufReader::new(script.stdout.take().unwrap());
        output.read_line(&mut number).unwrap();
        let digits = number.trim_matches(|character: char| !character.is_ascii_digit());
        let pid = digits.parse().unwrap();
        // `exec` comes after the number.
        std::thread::sleep(std::time::Duration::from_millis(100));
        Self {
            script,
            _output: output,
            pid,
        }
    }

    pub fn signal(&self, name: &str) {
        let sent = Command::new("kill")
            .args([format!("-{name}"), self.pid.to_string()])
            .status();
        assert!(sent.unwrap().success());
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        // The terminal goes with it, and that ends the program.
        let _ = self.script.kill();
        let _ = self.script.wait();
    }
}
