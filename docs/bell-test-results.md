# yebisu-bell: results of the end-to-end test

**These are test numbers, not the score.** Real agents and a real Herdr asked made-up
questions on one Linux machine; Apple and the phone were stand-ins on the same machine.
The way through Apple's network, a real iPhone or watch, and the person are not in them.
The score is the owner's week of normal use ([bell.md](bell.md), "What proves it").

Written by `scripts/bell/e2e.py` on 2027-01-01. Do not edit it by hand; run it again:

```sh
cargo build --locked --release -p yebisu-bell
YEBISU_E2E_BELL=target/release/yebisu-bell YEBISU_E2E_HERDR=/path/to/herdr \
YEBISU_E2E_CLAUDE=/path/to/claude python3 scripts/bell/e2e.py \
  --questions 200 --rounds 20 --seed 1225 \
  --results docs/bell-test-results.md
```

| Program | Version |
| --- | --- |
| Claude Code | 2.1.358 (Claude Code) |
| Herdr | herdr 0.9.5 |
| yebisu-bell | yebisu-bell 0.1.1 |
| Linux | 6.18.44-fc-v5796 |
| Machine | 4 processors, load 1.1 over the last 5 minutes |
| Commit of the scripts | 877afb4 |

## Answers

| What | Count |
| --- | ---: |
| Questions asked by Claude Code | 436 |
| answered on the phone | 375 |
| answered at the terminal | 61 |
| **wrong: the agent got something else than was answered to this question** | **0** |
| the agent did not go on | 0 |
| phone answers that were not reported as applied (races apart) | 0 |
| late answers to a question that was over | 62 |
| late answers that were taken, or refused with a wrong reason | 0 |
| other checks that failed, of 89 | 0 |
| lines missing in the host record | 0 |
| pushes, and those that Apple would have refused | 860, 0 |
| pushes or cards that the phone could not use | 0 |
| credentials of this machine that reached the model's stand-in | 0 |

"Wrong" is judged by the tool result that the model receives and by the files that the
tool wrote or left alone, not by what yebisu-bell says about itself.

## Times

| Milliseconds | n | median | p95 | longest |
| --- | ---: | ---: | ---: | ---: |
| The model's question complete -> push at Apple's stand-in | 389 | 29 | 129 | 142 |
| Question drawn at the terminal -> push at Apple's stand-in | 221 | -71 | 31 | 113 |
| Answer leaves the phone -> its result is at the model | 294 | 40 | 61 | 87 |
| Answer in the host record -> its result is at the model | 295 | 40 | 60 | 84 |
| Answer leaves the phone -> the phone knows the outcome | 354 | 135 | 164 | 196 |
| Enter at the terminal -> the phone's notice is withdrawn | 20 | 59 | 64 | 67 |

- They run from the last byte of the model's message, from the last look at the screen
  that did not show the dialog yet, and from the first byte of the phone's request on an
  open connection. A look took 0.7 ms, at most 2.2 ms in 95 of 100 cases.
- A result is at the model after the tool has run, so the small command is included.
- A negative time means that the push was first. The first question after typing is left
  out there, because Claude Code holds its dialog back for half a second after a key.
- Races and questions that were held back on purpose are left out. So are the results of
  calls that asked at the same time: the model gets them together, after the last answer.

## What was asked

| Kind | Questions |
| --- | ---: |
| AskUserQuestion, one answer | 38 |
| AskUserQuestion, several answers | 35 |
| AskUserQuestion, three questions | 35 |
| Bash | 193 |
| Edit | 36 |
| Plan | 3 |
| Read | 60 |
| Write | 36 |

| Case | Questions | What happens |
| --- | ---: | --- |
| kinds | 20 | every kind of question, with every way to answer it |
| measured | 200 | ten different questions in one turn, answered 0.05 to 0.35 s after they were seen |
| identical | 40 | the same command again and again; while one is open, the phone also answers the one before |
| terminal first | 20 | Enter at the terminal, then a late answer from the phone |
| race | 40 | Enter and the phone within 40 ms |
| two panes | 40 | two agents ask the same at the same time and get opposite answers |
| three at once | 60 | three calls of one message ask at the same time and are answered in any order |
| stopped by SIGTERM | 3 | yebisu-bell stops while a question waits, and later starts again |
| stopped by SIGKILL | 3 | the same without a warning |
| restarted while a question waits | 1 | the phone hears again that the agent waits; the terminal answers |
| somebody at the terminal | 2 | `present_delay_seconds = 3`: pushed later, or not at all |
| without Herdr | 4 | Claude Code in a plain terminal |
| program deleted | 2 | the entries in Claude Code's settings point to a program that is gone |
| hooks uninstalled | 1 | after `yebisu-bell hooks uninstall` |

Races, terminal and phone within 40 ms:

- device won, phone told applied: 20
- terminal won, phone told lost: 20

What the phone was told about late answers:

- closed answered: 27
- closed answered_at_terminal: 31
- closed unknown_question: 3
- lost: 1

`lost` means that yebisu-bell had not heard of the terminal's answer yet, but then saw that
the agent took that one.

## Made-up schedules

`yebisu-bell-trial` was written from the documents alone. It plays Claude Code's hooks, the
devices, Apple and attackers against the same program, and breaks what can break: races,
restarts, lost and repeated pushes, wrong clocks, forged and replayed answers.

| Run | Schedules | right | faults | **wrong** | could not run | questions | answers |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| built-in, attacks included | 65 | 65 | 0 | 0 | 0 | 173 | 276 |
| random, sealed, commitment 15368267aaf61416 | 400 | 400 | 0 | 0 | 0 | 1855 | 1925 |
| random with a linked host, sealed, commitment 86d4d879edd20992 | 200 | 197 | 3 | 0 | 0 | 1240 | 970 |
| random with waits for an expiry, sealed, commitment 6866fae6654b61b9 | 60 | 60 | 0 | 0 | 0 | 281 | 272 |
