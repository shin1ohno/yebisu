//! Fixed scripts that run on a host over the connection's own SSH route:
//! what a request holds reaches them as data, never as shell text, and what
//! they answer is checked before it is used. Worktrees (`worktree.rs`), the
//! folders of New space and the programs of the + menu use them.
use super::herdr2_frame::session::one_line;
use crate::app::Smoke;
use gpui::Context;
use std::{sync::Arc, time::Duration};

/// The most of an answer that is read.
const MOST_BYTES: u64 = 65_536;

/// Runs a command on a host and gives its output.
pub(crate) type Run = Arc<dyn Fn(&str, &str) -> Result<Vec<u8>, String> + Send + Sync>;

/// A script to run: what the person calls it, its text, how long it may
/// take, and what is said when it fails without a word.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Script {
    pub(crate) name: &'static str,
    pub(crate) text: &'static str,
    pub(crate) limit: Duration,
    pub(crate) failed: &'static str,
}

impl Script {
    /// What runs it when no test does.
    pub(crate) fn run(self) -> Run {
        ssh(self)
    }

    /// The ssh command. The script finds `request` hex-encoded in REQUEST,
    /// its fields NUL-separated.
    pub(crate) fn command(&self, request: &[&str]) -> String {
        let hex = request.join("\0").into_bytes().into_iter();
        let hex = hex.map(|byte| format!("{byte:02x}")).collect::<String>();
        let Self { name, text, .. } = self;
        format!(
            "if ! command -v python3 >/dev/null 2>&1; then\n    printf 'error\\000{name} needs python3 on this host\\000'\n    exit 0\nfi\nexec python3 -I - <<'YEBISU_SCRIPT'\nREQUEST = \"{hex}\"\n{text}\nYEBISU_SCRIPT\n"
        )
    }

    /// The fields after `ok`, or why there are none; a cut or foreign answer
    /// is a refusal.
    pub(crate) fn answer(&self, output: &[u8]) -> Result<Vec<String>, String> {
        let fields = output.strip_suffix(b"\0").map(|output| {
            let fields = output.split(|byte| *byte == 0);
            let fields = fields.map(|field| String::from_utf8_lossy(field).into_owned());
            fields.collect::<Vec<_>>()
        });
        match fields.as_deref() {
            Some([ok, fields @ ..]) if ok == "ok" => Ok(fields.to_vec()),
            Some([error, why]) if error == "error" => Err(one_line(why)),
            _ => Err(self.failed.to_owned()),
        }
    }
}

/// Whether `text` holds a character that would not show, or would show the
/// rest in another order: what the person is asked about must read whole.
pub(crate) fn hides(text: &str) -> bool {
    text.contains(|c: char| {
        c.is_control()
            || matches!(c, '\u{fffd}' | '\u{ad}' | '\u{061c}' | '\u{3164}' | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    })
}

/// Over the one way a script reaches a host (`core/remote.rs`): any login
/// shell can start it, and the demo's host is refused.
fn ssh(script: Script) -> Run {
    Arc::new(move |host, command| {
        let done =
            crate::core::remote::run_ssh_command(host, command, script.limit, MOST_BYTES, || false);
        let (exit, output) = done.map_err(|error| error.to_string())?;
        if exit.success() {
            Ok(output)
        } else {
            Err(script.failed.into())
        }
    })
}

impl Smoke {
    /// Runs `script` on `host` off the UI thread, then `done` with what it
    /// answered.
    pub(crate) fn on_host(
        &self,
        host: &str,
        script: Script,
        request: &[&str],
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Result<Vec<String>, String>, &mut Context<Self>) + 'static,
    ) {
        let run = self.shell.worktree.run.clone();
        let run = run.unwrap_or_else(|| script.run());
        let (host, command) = (host.to_owned(), script.command(request));
        let work = cx
            .background_executor()
            .spawn(async move { run(&host, &command).and_then(|output| script.answer(&output)) });
        cx.spawn(async move |weak, cx| {
            let answer = work.await;
            let _ = weak.update(cx, |this, cx| {
                done(this, answer, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
