# Codex: a second client of its app server

Since 0.158 Codex's terminal program talks to a shared app server, which it
starts by itself. That server sends every open request to every client that has
joined the thread and takes the first answer. `yebisu-bell` is one more client
(`crates/yebisu-bell/src/source/codex.rs`).

## What it does

1. It connects to `$CODEX_HOME/app-server-control/app-server-control.sock`
   (default `~/.codex`) when a server is there, and again whenever a new one is.
   It never starts one. `$CODEX_HOME` must be in the service's environment when
   the owner uses another folder.
2. The server tells every client when a thread begins to wait. Only then it joins
   that thread, without any setting that would change it. It leaves the thread as
   soon as nobody is asked any more.
3. Approvals of commands and file changes, and questions with options or free
   text, become questions for the devices. Every other request is left without a
   word: any reply, an error too, would close the prompt at the terminal.
4. An answer is written once, with the request's own number, to the connection
   that brought the request. Numbers count up for as long as a server runs. A new
   server is a new connection, and everything still open is asked again.

`allow` is always Codex's plain `accept` and `deny` its `decline`, after which
the turn goes on. Nothing offers "for this session" or a new rule.

## When a question can no longer be answered from a device

- The server says that the request was answered: `answered_at_terminal`.
- The server, the connection or the thread is gone: `withdrawn`.
- No terminal shows it any more: `withdrawn`. The server would still run an
  allowed command with nobody watching (measured), and it does not say who shows
  a thread. So the program looks which Codex programs with a terminal run in the
  thread's folder, or everywhere when none does. If one of them ends, the
  question ends for the devices. With two Codex terminals in one folder, closing
  either one withdraws the questions of both; the other prompt stays open.

This is looked up every five seconds and once more right before an answer leaves.

## Proof of `applied`

| Answer | `applied` | `lost` | otherwise |
|---|---|---|---|
| allow | the call ended as `completed` or `failed`, or no refusal followed within 300 ms after the server said "answered" | it ended as `declined` | `unknown` |
| deny | the call ended as `declined` | it ran | `unknown` |
| own words, options | the thread's file has the call's result with exactly these answers | it has other ones, or "aborted" | `unknown` |
| network access, input for a running program | cannot be seen | | `unknown` |

If somebody at the terminal says the same in the same moment, the answer counts
as `applied`: the agent did what the device said.

## What it does not see

- Codex with `--no-daemon`, most uses of `--profile` and `-c`, and versions
  before 0.158 have no shared server.
- "Implement this plan?" is drawn by the terminal program alone.
- MCP forms and requests for permissions are known to the server but not to this
  program.

For all of them the Herdr source still says that an agent waits, without an
answer.

## Side effect

A client has to give a name, and the server adds the newest client's name to the
`User-Agent` of its requests to the model's provider. The provider can therefore
see `(yebisu-bell; VERSION)` there until another client connects. The first
client also names the server for its whole life, so this program leaves a new
server alone for three seconds.

## Measured

With the real Codex 0.180.0 on Linux beside this source, a scripted model, no
account and no network, on 2026-12-25. These are test numbers.

- From Enter to the question at the origin, the model's turn included: 66 to
  207 ms, median 87 ms (20 questions).
- From the answer to the result at the model: 25 to 71 ms.
- The same question answered at the terminal and from a device with opposite
  answers, up to 30 ms apart or the device up to 400 ms late: 1,200 questions
  with this version of the source and 1,312 with two earlier ones. No answer
  reached another request, and every word the source gave (`applied`, `lost`, or
  closed at the terminal) agreed with what Codex had done. Of the 1,200, the
  device won 340, the terminal 860; 107 answers had been sent and lost.
- A question that a key answered within 3 ms was over before the thread could be
  joined. It is not told, and nothing is lost by that.
- Terminal killed with a question open: noticed at the next look; an answer sent
  50 ms after the kill was not passed on, and the command did not run.
- Server killed with a question open: ended after 7 to 9 ms. The next server's
  questions arrived and could be answered.
- With `thread_unload_delay_secs = 2` the server put the thread away after its
  terminal had left, with and without this program.
- In a pane of Herdr 0.9.5 with the whole program: one `wait` line per question,
  none from the Herdr source beside it.

Not measured: macOS, a real account or model, other versions of Codex, the
second question after a failed run in the sandbox, network approvals.
