# What yebisu accepts now that it refused or failed before

For the review of the work that landed at 60a81159 and 64b00ad0. For connect and look every commit was read for this
list; for machines, layout and terminal the subjects of all commits, and the commits that touch SSH, files, the clipboard
or links. Host keys are as strict as before: only a trusted key passes, and a new, changed or refused key is still refused
(`review_12381026352_a_host_not_reached_is_not_called_untrusted`,
`issue_100_a_changed_key_names_the_way_out_and_stays_refused`).

## Connect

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
| 59d38290, 7585c558 | Terminals of machines that only a host's core reaches open through that host, and a tap on one saved host looks there for machines. A suggestion only fills the form; a complete one also reads the host key, which the person still compares. | `issue_1702_*`, `issue_1761_*`, `issue_1380_*` |
| d1175817 | Programs started over EternalTerminal get the user's own umask, not 077. The log folder stays private. | `issue_1104_*` |
| f29c2a38 | Naming a space may run git from Homebrew, `~/.local/bin` or `/usr/local/bin`. | `issue_227_*` |

Also: the demo opens although the "never start Herdr 2" list is damaged (`a_damaged_list_leaves_the_demo_open`), and after
a failed scan a machine that a host suggested can offer "Reach it through" that host, after a tap (no test).

Limit: the real SSH calls are compiled for the iPad only. Host tests cover the rules and the scripts, not a real host.

## Machines

| Commit | Accepted now | Test |
| --- | --- | --- |
| 6d78cf6e, 68b055de | "Look on a saved host…" runs one fixed, read-only Python program on that host, after two taps. It sends the SSH config lines that say where a machine is, the Tailscale devices and Herdr's machines; no command of a config is run or sent. The answer can only name machines, and a row only fills the form: trusting a key stays a tap of its own. | `a_host_is_asked_only_after_two_taps_and_only_that_one`, `a_hostile_answer_makes_no_machine_and_no_odd_text`, `a_look_reads_a_config_as_a_paste_does` |
| 6d78cf6e | An SSH config is read from the clipboard, after a tap. | `a_pasted_config_fills_the_form`, `a_clipboard_without_a_config_says_so` |
| 14d30cf6, 68b055de | A command that adds this iPad's key on a computer can be copied. yebisu never runs it. | `the_setup_command_can_hold_nothing_but_the_key`, `the_setup_command_adds_the_key_and_keeps_every_other` |
| caed4ece, 3d6185ec | The demo opens without a host. It has no network, and every command over SSH refuses its name. | `the_demo_has_no_way_to_the_network_or_to_qa_code`, `a_command_over_ssh_is_refused_for_the_demo_before_the_client` |
| b0a75280, 8d80bdf2 | A terminal that a tool on the host labelled for a space and tab gets that tab: the app writes it into the shared layout by itself, once. The focus does not move. | `issue_1814_*`, `issue_1451_*` |

## Layout

| Commit | Accepted now | Test |
| --- | --- | --- |
| 2b7273b8 | A layout file on the iPad that is no JSON is set aside as `.damaged` and the host opens; before, every connection was refused. One of a newer build is still refused and kept. | `issue_2135_*` |
| 195a5db5 | Panes that another app adds, moves or resizes in a shared layout are followed at once, without moving the focus or ending Zoom. | `issue_1392_*`, `issue_1696_*` |
| d3094050 | A pane shows the name the host gives its terminal, on one line. | `issue_747_*` |

Nothing in this work opens, sends or reads more over SSH, the clipboard or a link.

## Terminal

| Commit | Accepted now | Test |
| --- | --- | --- |
| 16604425, 11045601 | A program that draws new pictures without end takes the place of the pictures unused for longest; before, new ones stayed away for a minute. The set still holds 128. | `issue_560_*` |

Nothing in this work opens, sends or reads more over SSH, files, the clipboard or a link.

## Look

There is no line to a mod runner yet: the only mod is a built-in fixture that a developer names at launch. So no host can
make yebisu draw a mod today, and the rows on mods are for the day it can.

| Commit | Accepted now | Test |
| --- | --- | --- |
| 95564f40, 53d954eb | Changes runs one fixed, read-only Python program on the host, after a tap; host text reaches it only as hex. git is told to run no filter, monitor, hook, text converter or outside diff of a repository and to fetch nothing. A filter it cannot be told to skip keeps the repository from being read. | `looking_runs_no_*`, `a_filter_that_cannot_be_switched_off_is_not_run`, `a_partial_clone_fetches_nothing`, `the_command_carries_host_text_only_as_hex` |
| 95564f40 | The same with hooks that newer gits take from the settings (`hook.*`): nothing here writes an index, so none should run. | none that shows it: git here is 2.43, without them |
| fac7fd94, e80a1a79 | Resume types one of four fixed commands and Return, after a tap on the row with that whole line under it, into the pane the row was drawn for, if nothing was typed or pasted on that line here and the cursor stands at what looks like an empty prompt, or at the prompt that followed a Ctrl-C from here. When the new shell is in another folder than the agent was, `cd --` and that folder come first: the host's word, typed only when it holds nothing but letters, digits, spaces and ` -_./\:@+,~`. | `issue_288_*`, `issue_1568_*` |
| fac7fd94 | Resume would still add to a line typed elsewhere that nothing on the screen tells from a prompt: typed after the newest frame, not echoed, or ending like a prompt (`echo $`) behind a prompt without a usual end. | none: not visible |
| 10fb6b2d | A theme's JSON is read from the clipboard, after a tap, and kept in a file of its own. | `issue_197_*`, `issue_1100_*` |
| a5cefaea | A mod's text can hold links, under the rule of a link in a terminal: Command opens one whose address was seen; otherwise, and after a long press or a secondary click, a card names the address and asks. A plain tap is the mod's. | `mod_links::tests::*`, `issue_1071_*`, `only_checked_web_addresses_are_links` |
| a5cefaea | A mod's text is copied by Command-C, or on selection if both the mod and the person's setting want it. The mod never gets the text or the clipboard. | `issue_1174_*` |
| a5cefaea | A sign stands for every control, turning, zero-width, blank and tag character in a mod's text, labels and placeholders, and in what is copied from it, by the rule of the Changes view; joined emoji and scripts stay. An address with one is no link. What is typed into a mod's field is drawn as it is. | `unseen_tests::*` |
| 909bd053 | A mod's text fields are drawn; what is typed never changes them. | none |
| 00db3d8c, c37bfaaa | A part of a mod's view that asks for keys gets them after a tap on it, until another part or the terminal is tapped. | `r7_keys_go_to_the_last_tapped_key_node_only`, `issue_2121_*` |
| 00db3d8c, 2a549321 | A mod's pictures: only bytes the runner sends, never a file or an address. Kind, size and count are checked first. An SVG that takes too much memory or time is drawn smaller or refused (866d5f38). | `issue_1767_*`, `issue_1180_*`, `an_svg_is_drawn_no_larger_than_*`, `what_an_svg_gives_to_every_shape_counts_for_every_shape` |
| 557c216d, 72e2732c | A mod opens up to eight windows over the terminal, never over a sheet, a question or a notice of the app. The person closes each, and it stays closed. The title is one plain line (6e801393). | `issue_849_*`, `a_windows_title_is_one_plain_line` |
| 557c216d | A window's bar has its mod's name first, then the mod's own title in the room that is left. | `a_window_names_its_mod_*`, `a_title_that_is_the_mods_name_is_said_once` |
| ef0d8c7b, c37bfaaa | A mod's own default keys work, below the host's bindings, and it learns which space, tab and pane the person is on when they tap or press a key in it. | `issue_1806_*`, `issue_1652_*` |

On disk: a marker while a mod loads (its digest and how often it ended the app), a record of the terminals that run an
agent (the core's id, the terminal's address, the agent's name, process number and folder; the last is the host's word), the imported
theme and the setting for the typing pulse. The places of a mod's windows are not kept.
