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
- No terminal surely shows it any more: `withdrawn`.

## Who shows a question

The server would run an allowed command with nobody watching (measured), and it
does not say who shows a thread. A thread can be opened from any folder, with
`-C`, by resuming it, or from within a Codex that already runs, so the folder of
a program proves nothing. This program concludes it from the Codex programs with
a terminal (`shown.rs`, `turns.rs`). A device can answer only while it is sure:

- The server tells every client when a terminal begins a thread, when anybody
  opens one again (it then repeats the thread's goal), and when a turn begins.
  The program that came just before the first two signs is the thread's terminal;
  if none came, it is one of those that run.
- A turn alone proves nothing: `codex queue --resume` begins one without any
  terminal. It counts only when the thread's terminal is still there, also over a
  restart of this program. An opening that no new program explains counts when the
  turn follows at least two seconds later: the queue takes 7 ms, a person has to
  write first.
- As long as **all** Codex terminals that were there at the beginning of such a
  turn are still there, one of them shows the question. From the question on, any
  of them leaving withdraws the open questions of all Codex threads. Before the
  question, a terminal that worked in another folder may leave.
- After that, a new terminal shows it surely when its command line names the
  thread (`codex resume ID`), or when the server tells the thread's goal once
  more, which 0.180.0 does whenever a client opens a thread. Herdr's integration
  for Codex, where installed, counts when it has named the thread for three
  seconds in which no Codex came or went.
- A question that is not surely shown is told about four seconds later as one for
  the terminal, if any Codex terminal is there, and once more, answerable, when a
  sure sign comes. The agent does wait, so silence would be wrong. Each time it
  says which question it repeats, also over a new connection, and whoever was
  alerted once gets the repetition without a sound.
- After a restart of this program or a new connection the server sends open
  requests again. `codex-seats.json` in the state directory says which programs
  were there when a turn asked and which show each thread (thread, turn, process
  numbers and start times, no word of the question). Without an entry, or when
  one of them has left, the question is one for the terminal. So the threads of
  terminals that ran before this program was installed can be answered from a
  device only after they were opened again.

The programs are looked up every five seconds and once more right before an
answer leaves. On Linux their arguments come from `/proc`, one by one. macOS only
has `ps`, where `codex "review this"` and `codex review this` look the same; such
a line counts as a terminal, because one too many ends a question early and one
too few would let a command run unseen.

What remains: a person who switches to the thread inside a Codex that was started
in another folder, closes it during the turn, and has another idle Codex in the
thread's folder. The same goes for a queue that begins a turn in a thread which a
person has left for another one without closing that Codex.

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
answer. It stays silent about a pane only when this program asks for that one:
the pane that names the thread, or the only Codex of the folder. Among several
Codex in one folder a question stands for one pane at most, and only for one that
began to wait within 2.5 s after it. So the same question can be told twice, and
a neighbour that shows something else in just that moment stays silent until the
question is over.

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
- With the later version of the source (2026-12-25): a terminal started with
  `-C`, or with its first message on the command line, was closed while another
  Codex sat in the thread's folder or elsewhere; the question ended within 5
  seconds, also over a restart of the source, and the command did not run. After
  `codex resume --last` the question was told again and could be answered. The
  same race as above, 300 times: 11 were over before the thread could be joined,
  and for the other 289 every word agreed with what Codex had done.
- The same race with commit c1c8f38 (2027-01-01), 400 times: 13 were over before
  the thread could be joined, and a late key for the question before ended one
  more before the device answered. In the other 386 the device won 130 and the
  terminal 256; 10 answers had been sent and lost. No answer reached another
  request, and every word agreed with what Codex had done. The commit before the
  last repairs gave the same in another 400.
- Terminal killed with a question open: noticed at the next look; an answer sent
  50 ms after the kill was not passed on, and the command did not run.
- A turn begun with `codex queue --resume` after its terminal was closed, beside
  an idle Codex in another folder (2027-01-01): told as one for the terminal, and
  the command did not run. Later turns, `codex resume --last`, `/new` and turns
  after a neighbour in the same folder had closed could be answered.
- Server killed with a question open: ended after 7 to 9 ms. The next server's
  questions arrived and could be answered.
- With `thread_unload_delay_secs = 2` the server put the thread away after its
  terminal had left, with and without this program.
- In a pane of Herdr 0.9.5 with the whole program: one `wait` line per question,
  none from the Herdr source beside it. The same with two Codex of one folder in
  two panes that asked five seconds apart (2027-01-01).

Not measured: macOS, a real account or model, other versions of Codex, the
second question after a failed run in the sandbox, network approvals.
