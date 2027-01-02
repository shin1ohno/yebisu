# Changes the SSH client needs for F31 and F33

yebisu signs in with the pinned `herdr-ssh` (herdr-gpui 23a1c60) and must keep one SSH policy: a second client beside it
would need its own host-key checks. Both functions below need a change there. The pin is read-only for this job.

## F31: the approval link of Tailscale SSH

What works today: Tailscale SSH accepts any offered public key and decides by the tailnet's policy
(tailscale.com v1.90.0, `ssh/tailssh/tailssh.go`, `PublicKeyCallback`). With an `accept` rule yebisu connects with no key
set up. With a `check` rule the server sends the link in an SSH authentication banner and holds the login, up to 30
minutes. The pinned client drops the banner and gives up after 20 s.

1. `crates/herdr-ssh/src/handler.rs`: `Client` implements `russh::client::Handler::auth_banner(&mut self, banner: &str,
   session: &mut Session)`. It passes the banner, cut at 4 KiB, to `Controls::banner: Option<Arc<dyn Fn(&str) -> bool +
   Send + Sync>>`. It is called only after `check_server_key` accepted a pinned key, so an unknown host can show nothing.
2. `crates/herdr-ssh/src/exec/legs.rs`: when the callback returned true for a banner (the caller recognised a link),
   the setup deadline of that leg grows from `SETUP_DEADLINE` (20 s) to 10 minutes. Cancel still ends it at once.
3. `crates/sheprd-client/src/ssh/in_process.rs`: `probe_host_routed`, `exec_ssh_stream` and `run_ssh_command` take the
   callback, and so does `herdr_ssh::exec_via`.

yebisu then shows the link as text and a button in step 3 of the Add host sheet. Only `https://login.tailscale.com/`
is accepted: that exact scheme and host, no user part, no port, no control characters. Background work (discovery,
redial) passes no callback, so it never waits for an approval.

## F33: sign in once with a password

The pinned client offers `publickey` only (`crates/herdr-ssh/src/exec.rs`, `authenticate`). russh 0.65 has
`authenticate_password` and `authenticate_keyboard_interactive_start` / `_respond`.

1. `crates/herdr-ssh`: a new `install_key(route, target, password: Zeroizing<String>, pins, line, cancelled)`. It
   connects with the same `legs::connect` and pins (`Pins::None` is refused), tries `password`, then
   `keyboard-interactive` with one prompt that does not echo, runs one fixed command with the key line on its standard
   input, and ends the session. The password is never in an error, a log, or a `Debug` output.
2. `crates/sheprd-client/src/ssh/in_process.rs`: the same for a saved target, resolving its route and pins.

yebisu then offers "Sign in with a password once" in step 3, only after Trust key and only when the key was refused.

Until then the Add host sheet has "Copy setup command": one line that adds this iPad's key when pasted into a terminal
on the computer.
