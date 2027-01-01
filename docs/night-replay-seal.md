# yebisu-seal: is the recorder as good as promised?

yebisu-seal examines the [night recorder](night-replay.md). It shares no code with it, collects its own truth, and
prints numbers only: never a phrase, a question, an answer, a name or a path. It needs Python 3.9 and nothing else.

## Before you start

1. The recorder is installed and running on this host, and herdr-core is up.
2. Use a terminal that is **not** recorded: Terminal.app or a plain SSH session. In a herdr terminal yebisu-seal refuses to
   run, because the recording would show what you type.
3. Install a copy of the examiner from a commit that you have reviewed. It refuses to judge from the project's own working
   copy, because the agents that it examines can change that one.

```sh
mkdir -m 700 ~/.yebisu-seal
git -C ~/ManagedProjects/yebisu archive <commit> scripts/recall-seal | tar -x --strip-components 2 -C ~/.yebisu-seal
chmod -R a-w ~/.yebisu-seal
alias seal='python3 -I ~/.yebisu-seal --recorder yebisu-recorder'
seal version
```

`seal version` prints a number made from the examiner's own files. Every score prints it too. Another number means another
examiner, and then a new period begins: rules that changed do not judge what was collected before.

**The directory and the words.** Every command asks for two things: a directory for the examiner, and words that open it.
Type them; do not put them into an environment variable, a command line or your shell's profile, where every program of
your account can read them. Take 12 characters or more. Without the words nothing in the directory can be read, by you
neither. A disk other than the recorder's is best: when you fill that one on purpose, the examiner should keep writing.

## The three commands

| | Run | When |
| --- | --- | --- |
| 1 | `seal watch` | Once; leave it running for seven days or longer. After a reboot run it again, it continues. |
| 2 | `seal ask --ledger <path>` | In the morning, before you look at anything else. It takes one minute. |
| 3 | `seal score --measure --off '...' --on '...'` | After seven days, and whenever you like. |

**`watch`** first sets 7 of the next 14 nights aside at random. Then it captures a random quarter of the terminals itself,
looks at a screen about every 20 seconds, and runs programs of its own in each core: three that number their lines, one
of which also prints made-up secrets, and every 15 minutes one that is over at once. While it runs, make things fail,
each at least once: restart herdr-core, reboot, fill the recorder's disk, break the recorder's connection. It notices all
but the last by itself; note that one within ten minutes with `seal failure reconnect`. An outage of the recorder that
falls between two of its readings, one a minute, shows by the other process. Do not `forget` a terminal
in this time: one that the recorder no longer knows counts as never recorded.

**`ask`** takes a night that was set aside and is over, shows the report with 5 questions, and gives you 60 seconds for all
of them. The answers come from git, GitHub and its checks, exit codes, the states that programs told the core, the
outages that `watch` saw, and your task ledger, never from the recording. An agent that stops with a question tells the
core that it is done, so `watch` reads its last words when it stops: a question at their end means that it waits for you.
Where only a person could tell, nobody is asked who or how many wait. What is not answered in time is wrong. From the
moment the clock runs the night counts, also when you stop. `--elsewhere` leaves the report to the iPad.

Without a ledger leave `--ledger` out, or write a list before you see the report, and give that. It is a text file whose
name ends in `.txt`, with one task in a line: `waits: choose the colours`. The other words are `failed`, `finished` and
`working`.

**`score --measure`** searches the phrases, compares the captures, measures a program with the recorder and without, and
prints the table. `score` alone prints the table again; `score --json` is for programs. Without the recorder means that it
does not run. The commands for that are

| | `--off` | `--on` |
| --- | --- | --- |
| Linux | `'systemctl --user stop yebisu-recorder'` | `'systemctl --user start yebisu-recorder'` |
| macOS | `"launchctl bootout gui/$(id -u)/com.shin1ohno.yebisu-recorder"` | `"launchctl bootstrap gui/$(id -u) $HOME/Library/LaunchAgents/com.shin1ohno.yebisu-recorder.plist"` |

Nothing is recorded for a few seconds, about 26 times. Leave both out and the recorder is only paused. That can show that it
slows programs down, but not that it does not.

If you told the recorder to leave terminals out, or paused some, say so here as well: `--left-out 'secret-*'`, once for each
name, directory, label or session. Otherwise they count as missing, and a pause as a gap without a cause.

**`review`**, only when the score shows phrases that were masked without a secret: it shows you each of them and asks
whether it is one.

## What a pass needs

- **pass**: the whole 95% interval meets the goal. **fail**: the whole interval misses it. Otherwise **not enough data**,
  with what is lacking. "None" and "every" goals fail with a single case.
- You may look every day. The intervals of the two shares below hold for all looks together, which costs a larger sample.

| Goal | Sample |
| --- | --- |
| 99.9% of the phrases found | 4,875 without one miss, 7,923 with one. At most 12 count from one terminal on one day, because they are found or lost together. So 20 terminals need three weeks, and 60 terminals one. |
| 95% of the answers right | 96 without a mistake, 156 with one: 20 mornings with 5 questions. At least 15 of them about failures, and 15 about what waits or is not finished. After 14 days, `seal choose` sets more nights aside. |
| No unreported gap in seven days | 168 hours in which the recorder ran, and 620 hours of output compared, counted for each terminal. Four busy captures reach that in a week; `watch --share 1` captures every terminal. |
| None, or every | 10 MB of output from 5 terminals, 1,000 screens, 1,000 search results, 100 short programs, 100 report lines, 50 made-up secrets, 20 measured runs. |

- Signs that the search leaves out, such as a bullet that blinks, are left out of a phrase as well.
- A phrase that was masked is a miss, unless the examiner or you see a secret there.
- The drawing with which the core begins a stream, and the history in it, was printed earlier: it is no output, and
  no output is late because of it. It can bring back what was lost in an interruption. Of a program that only prints,
  every line in it must be one that was printed, as often as it was and in the same order.
- Output that repeats itself, such as an animation, is compared where the clock says. A frame that is lost in a gap is
  not looked for seconds later. Of lines that are all the same nobody can say which one is missing.
- A terminal that the recorder only looks at, because joining it would change its size, is in a gap all that time. The
  restart that led to it does not excuse that: after a minute it counts as time in which nothing failed.
- A declared gap accounts only for output that came in it. When nothing had failed, at most 0.1% of the time and of the
  output may lie in declared gaps, and one gap in which nothing failed and nothing was printed forbids a pass.
- A failure counts as tried when output of three terminals was found shortly before and after it.
- No screen shows an exit code or a program's status, so a report line about one is held against what the core says. Where
  only the recorder saw it, such as a silence, the line is counted, and more than a quarter of such lines forbid a pass.
- A program failed when it ended by itself with an exit code other than 0. One that was killed did not choose its code, and
  a shell only passes on that of the last command.
- A capture, a phrase and a night count once. When the recorder's program or the examiner's changes, a new period starts:
  only recordings of the new one count, and the table says how many earlier periods there were.
- With `watch --generated` everything is marked as a test and the table judges nothing.

**What the table cannot tell.** A fault that takes whole terminals, but fewer than one in a hundred, can stay unseen in the
phrases; the list of terminals and the short programs are there to catch it. Screens and phrases are samples. No
report can be asked about what neither git, GitHub, the core nor you know.

## What is kept where

| Place | Content |
| --- | --- |
| Your directory (mode 0700, sealed) | `watch/`: captures (at most 8 GB), screens, readings. `questions/`. `results/`: the numbers, and the missed phrases. |
| herdr-core | Three terminals labelled `yebisu-seal=probe` while `watch` runs, short ones labelled `yebisu-seal=short`, and `yebisu-seal=load` while it measures. |
| `seal-*` in the temporary directory | Exports of single terminals during `score --measure`, removed right after. |

The captures hold what your terminals showed, **unmasked**. That is what makes them a check. They are sealed with your
words, and so is everything else in the directory. File names, sizes and times can still be seen.

**How far the seal goes.** The agents run under your account. They cannot read the directory, and a row that they
write into it is not believed and is counted in the table. But a program of the same account can delete files, can change
the installed copy, and with a debugger can read the memory of a running `watch`. Compare the number that the score
prints with `seal version` of a fresh copy of the same commit. Only another account, or another host, keeps out somebody
who means to cheat.

Searching passes each phrase to the recorder as an argument, so other programs of your account could see it in `ps`.

## Ending it

Press Ctrl-C in `watch`, or `kill` it. It ends its own programs and closes its files. When you have the numbers you need,
delete the directory that you chose, and `~/.yebisu-seal`.

Nothing else stays behind. The examiner's own terminals remain in the recorder like any other;
`yebisu-recorder forget <terminal>` removes them.
