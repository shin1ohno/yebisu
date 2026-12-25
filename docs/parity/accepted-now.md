# What yebisu accepts now that it refused or failed before

For the review of the connect, machines, layout and terminal work that landed at 60a81159. Every commit was read for
this list. Host keys are as strict as before: only a trusted key passes, and a new, changed or refused key is still refused
(`review_12381026352_a_host_not_reached_is_not_called_untrusted`,
`issue_100_a_changed_key_names_the_way_out_and_stays_refused`).

| Commit | Accepted now | Test |
| --- | --- | --- |
| 09341592 | A tapped, kept space row whose host answers with another core id is dialed once more without that id. The pinned SSH key is still checked, and any other dial that names its core stays refused. | `issue_1528_*` |
| b62bf7b0, 7de138f6 | Herdr 2 installed only by mise is found and run. A shim comes last, and only if the host put it on PATH. | `issue_1628_*` |
| 5f42c343 | Hosts whose login shell is fish, csh or nushell: every script goes through one wrapper. | `issue_240_*`, `a_script_arrives_byte_for_byte` |
| 6a29920b | New space can create with the versions already known while the check still runs. | `issue_250_*` |
| dd2b4b54 | Herdr 2 is offered although the check for Herdr 1 failed. | none: iPad-only code |
| c2049d14 | A space list after a shell's greeting counts as whole, so a space missing from it is removed. | `issue_1286_a_greeting_*` |
| f5aa2433, 51d4c5ba | One refused shell or pane no longer ends the session. Closing a tab whose machine is away closes it here only, and says so. | `issue_967_*`, `issue_1883_*` |
| b48d3578 | After the redials are used up, a network that returns starts them again, only with Return: Automatic. | `issue_1349_*` |
| 083bc731 | Open on a forward of port 3389 opens an `rdp://` address on 127.0.0.1. Terminal links still take only http and https. | `review_9678141781_*` |
| b466a770 | "telnet address port" in the palette runs telnet on the host, unencrypted from there on; the row says so. Options are refused. | `review_8293375600_*` |
| 59d38290, 7585c558 | Terminals of machines that only a host's core reaches open through that host, and a tap asks connected hosts for machines. A suggestion only fills the form. | `issue_1702_*`, `issue_1761_*`, `issue_1380_*` |
| d1175817 | Programs started over EternalTerminal get the user's own umask, not 077. The log folder stays private. | `issue_1104_*` |
| f29c2a38 | Naming a space may run git from Homebrew, `~/.local/bin` or `/usr/local/bin`. | `issue_227_*` |

Also: the demo opens although the "never start Herdr 2" list is damaged (`a_damaged_list_leaves_the_demo_open`), and after
a failed scan a machine that a host suggested can offer "Reach it through" that host, after a tap (no test).

Limit: the real SSH calls are compiled for the iPad only. Host tests cover the rules and the scripts, not a real host.
