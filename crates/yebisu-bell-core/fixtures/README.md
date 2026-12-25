# Requests of real agents

`claude/` holds hook inputs of Claude Code 2.1.358 and `codex/` messages of the
Codex 0.180.0 app server. Both were captured from the real programs in an
isolated machine without an account: a local stand-in played the model and asked
made-up questions. Identifiers and folders were replaced.

Written by hand from Claude Code's documentation, because the capture has no such
request: `Agent`, `Monitor`, `MultiEdit`, `NotebookEdit`, `PowerShell`,
`WebFetch`, `WebSearch`.

`shell/reached-rm.txt` holds 240 scripts, separated by lines of `%%`. They were
made at random from a grammar and run by bash 5.2 in an empty folder, with a
stand-in for `rm` as the only program in its path. Each one started it.

`shell/ran-fetched.txt` holds 200 scripts made the same way. Stand-ins for
`curl` and `rm` and the real `bash`, `sh`, `cat`, `tee`, `chmod`, `env`, `nice`
and `timeout` were in the path. In each one a shell ran what `curl` had given.
