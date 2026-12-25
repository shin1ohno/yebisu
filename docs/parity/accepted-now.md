# What yebisu accepts now that it refused or failed before

For the review of the work that landed at 60a81159 and 64b00ad0, and in "Connect, second part", "Machines, second part"
and "Spaces" at 95d6c329, ed1516b1 and 465fddcf. For connect and look every commit was read for this list; for machines,
layout and terminal the subjects of all commits, and the commits that touch SSH, files, the clipboard or links; for the
second parts and spaces the message of every commit, and the code behind each row. Host keys are as strict as before:
only a trusted key passes, and a new, changed or refused key is still refused
(`review_12381026352_a_host_not_reached_is_not_called_untrusted`,
`issue_100_a_changed_key_names_the_way_out_and_stays_refused`).

## Connect

| Commit | Accepted now | Test |
| --- | --- | --- |
| 09341592 | A tapped, kept space row whose host answers with another core id is dialed once more without that id. The pinned SSH key is still checked, and any other dial that names its core stays refused. | `issue_1528_*` |
| b62bf7b0, 7de138f6 | Herdr 2 installed only by mise is found and run. A shim comes last, and only if the host put it on PATH. | `issue_1628_*` |
| 5f42c343 | Hosts whose login shell is fish, csh or nushell: every script goes through one wrapper. | `issue_240_*`, `a_script_arrives_byte_for_byte` |
| 6a29920b | New space can create with the versions already known while the check still runs. | `issue_250_*` |
| dd2b4b54 | Herdr 2 is offered although the check for Herdr 1 failed. | `a_failed_check_for_herdr_1_does_not_hide_herdr_2` |
| c2049d14 | A space list after a shell's greeting counts as whole, so a space missing from it is removed. | `issue_1286_a_greeting_*` |
| f5aa2433, 51d4c5ba | One refused shell or pane no longer ends the session. Closing a tab whose machine is away closes it here only, and says so. | `issue_967_*`, `issue_1883_*` |
| b48d3578 | After the redials are used up, a network that returns starts them again, only with Return: Automatic. | `issue_1349_*` |
| 083bc731 | Open on a forward of port 3389 opens an `rdp://` address on 127.0.0.1. Terminal links still take only http and https. | `review_9678141781_*` |
| b466a770 | "telnet address port" in the palette runs telnet on the host, unencrypted from there on; the row says so. Options are refused. | `review_8293375600_*` |
| 59d38290, 7585c558 | Terminals of machines that only a host's core reaches open through that host, and a tap on one saved host looks there for machines. A suggestion only fills the form; a complete one also reads the host key, which the person still compares. | `issue_1702_*`, `issue_1761_*`, `issue_1380_*` |
| d1175817 | Programs started over EternalTerminal get the user's own umask, not 077. The log folder stays private. | `issue_1104_*` |
| f29c2a38 | Naming a space may run git from Homebrew, `~/.local/bin` or `/usr/local/bin`. | `issue_227_*` |

Also: the demo opens although the "never start Herdr 2" list is damaged (`a_damaged_list_leaves_the_demo_open`), and after
a failed scan a machine that a host suggested can offer "Reach it through" that host, after a tap
(`the_way_through_a_computer_*`).

Limit: the real SSH calls are compiled for the iPad only. Host tests cover the rules and the scripts, not a real host.

## Machines

| Commit | Accepted now | Test |
| --- | --- | --- |
| 6d78cf6e, 68b055de | "Look on a saved host…" runs one fixed, read-only Python program on that host, after two taps. It sends the SSH config lines that say where a machine is, the Tailscale devices and Herdr's machines; no command of a config is run or sent. The answer can only name machines, and a row only fills the form: trusting a key stays a tap of its own. | `a_host_is_asked_only_after_two_taps_and_only_that_one`, `a_hostile_answer_makes_no_machine_and_no_odd_text`, `a_look_reads_a_config_as_a_paste_does` |
| 6d78cf6e | An SSH config is read from the clipboard, after a tap. | `a_pasted_config_fills_the_form`, `a_clipboard_without_a_config_says_so` |
| 14d30cf6, 68b055de | A command that adds this iPad's key on a computer can be copied. yebisu never runs it. | `the_setup_command_can_hold_nothing_but_the_key`, `the_setup_command_adds_the_key_and_keeps_every_other` |
| caed4ece, 3d6185ec | The demo opens without a host. It has no network, and every command over SSH refuses its name. | `the_demo_has_no_way_to_the_network_or_to_qa_code`, `a_command_over_ssh_is_refused_for_the_demo_before_the_client` |
| b0a75280, 8d80bdf2 | A terminal that a tool on the host labelled for a space and tab gets that tab: the app writes it into the shared layout by itself, once. The focus does not move. | `issue_1814_*`, `issue_1451_*` |

## Connect, second part

| Commit | Accepted now | Test |
| --- | --- | --- |
| 61a70fe3, ae8cf0c7, eda1e131 | A host list is read from the clipboard, after a tap: at most 64 KB and 32 saved hosts, read as strictly as the saved-hosts file. It holds addresses, names, jumps and a HostKeyAlias, and only adds hosts. None comes trusted, one that would share the key of another address is left out, and the first Open leads to Scan. Copy list writes the same to the clipboard, never a key. | `review_10988304163_*` |
| 2a3ff9b3, 1975c4a9, 88710779, df44a896 | On Herdr 2 a Paste sends copied files, ten at most and 2 MiB each, to the host under their own cleaned names, and pastes the paths the host answers with, once and without Return. A path with a control character is refused. | `review_9918424168_*`, `issue_629_*`, `issue_1823_*`, `issue_810_*` |
| 104e1c2f, 81a6e892 | Opening the Hosts list asks each saved host without a connection for its host key, four at a time: nothing is signed in to, saved or trusted. A host behind a jump is asked only while the jump is connected, and a list that opens by itself asks only if the launch may connect. | `review_12581314086_*` |
| c46ee388 | After a connection failed, the name is looked up and the port tried once more without SSH, to name the step. A host behind a jump is not. | `issue_1092_*`, `issue_1405_*` |
| 883b5890, 4665e9d3, 53eefd98 | The connection, the checks and the stop of Herdr 2 ask the login shell of the account for its PATH and the places of Herdr's files, so its profile runs, for 2 s at most. Its words are never evaluated, and no variable of an agent goes to a core. | `issue_873_*`, `issue_720_*`, `issue_1065_*`, `issue_490_*`, `issue_514_*`, `issue_2076_a_socket_*` |
| 460b91b0 | A tap that asks connected hosts for machines also reads their SSH config there, with the limits of "Look on a saved host…". A row only fills the form. | `issue_586_*`, `review_12696203021_*`, `review_14697612924_*` |
| 28040776 | A space's folder on the host may be a link. A broken link or a loop is no folder. | `issue_282_a_folder_behind_*` |
| a9eb15e5 | A tap in Edit host replaces a damaged "never start Herdr 2" list; every other saved host is on in the new one, and the damaged file is kept aside. | `issue_2076_a_tap_repairs_*`, `issue_2076_a_damaged_list_*` |

On disk: a mark while a launch is not yet stable, which makes the next launch open nothing by itself (3e4b7e25, 034f7212:
`issue_1683_*`, `issue_2123_*`), and the spaces a person hid on this iPad (bbd2ccba: `issue_497_*`).

## Machines, second part

| Commit | Accepted now | Test |
| --- | --- | --- |
| cd844ee9, 0a6b11f8 | Find on Herdr 2 reads the last 10,000 rows of a terminal, once something is typed into its bar. Concealed text is not searched. | `issue_89_*` |
| 95c0140a, 0a6b11f8 | All in the find bar reads the last 2,000 rows of every terminal, 64 at most for a host, of the connected Herdr 2 hosts, and shows one row of each. Nothing else of them is kept, and hosts without a connection are only named. | `issue_1633_*` |
| 30cf8a52 | Copy Link and Copy Path write what the link card shows to the clipboard, also an address yebisu does not open (`ssh://`). In the same commit an address with a user name, a password or characters nobody sees was refused for the first time. | `issue_1362_*`, `issue_426_*`, `an_address_with_credentials_or_unseen_characters_never_opens` |
| 2704f802 | The Command Palette lists the web links on the screen, and Return opens the chosen one. | `issue_590_*` |
| e5685047 | The address of a live terminal of the same host, printed in a pane, moves the view there, after a tap on the card. | `issue_15_*` |
| 9f1c0810, 8455673b, 3ceda8a8 | The code that reads `yebisu://open` links is in the app, but the scheme is not registered, so the system hands it none. It could only show a terminal that exists on a connected, saved host. | `issue_1826_*`; not registered: `scripts/ios/test_bundle.py` |

On disk: the named groups of spaces, by host (74db7bb5: `issue_1136_*`).

## Spaces

| Commit | Accepted now | Test |
| --- | --- | --- |
| 1ef8b967 | A tapped web address on the host itself (`localhost`, 127.0.0.1) opens on 127.0.0.1 through the port forward of the host whose terminal showed it. No text starts a forward: without one the Forward port sheet asks. | `issue_1307_*`, `issue_1192_*`, `issue_441_*` |
| 1ef8b967 | The same address written another way (`127.1`, `0x7f.1`, `[::ffff:127.0.0.1]`, and with `%6c` or full-width letters) opened the iPad's own 127.0.0.1, where the forwards of other hosts listen. Fixed with this page; the host is read by the `url` crate, as a browser reads it. | `an_address_a_browser_reads_as_the_machine_itself_is_loopback_too` |
| 1ef8b967 | The same address in a terminal of another machine, which only the host's core reaches, opened the port of the host. Fixed: it opens nothing, and the status line names the machine. | `issue_1192_an_address_of_another_machines_terminal_opens_no_port_of_the_host` |
| a5cefaea, 1ef8b967 | The same for a link in a mod's text. | `issue_1307_a_mods_localhost_link_*` |
| a5cefaea | A link in a mod's text with a user name or password in its address opened, which a link in the terminal does not. Fixed with this page. | `a_mods_link_with_a_user_name_or_password_opens_nothing` |
| e811f664, 16a0516f, 4a99b5f5 | A program on Herdr 2 reads the iPad's clipboard (OSC 52), only with a setting that is off by default, and only from a pane in sight, with nothing over it, in an app in use. Text over the limit gets no answer, and answers are 250 ms apart. | `issue_373_*` |
| 62c5b9d7, a30f309b | A right click on a pane with Herdr 1's setting for it copies that pane's selection to the clipboard, or goes to a program that reads the mouse. Shift keeps the menu. | `issue_2064_*` |
| ff2e55f4 | Paste from a menu goes to the pane the menu was opened on, once that pane has the focus. If it does not get it in 5 s, nothing is pasted and a notice says so. | `issue_6_*`, `a_menu_paste_*` |
| 790049b0, 609d9914, 6d498c9d | Option and a click send arrow keys to the program, one for each character on the way. Up and Down go only to a full-screen program: the alternate screen, as Herdr 1 says and as yebisu's own reader sees it on Herdr 2 (with Pictures: Off nobody knows, so none). In a shell another row gets nothing, or Left and Right if Herdr 2 marks it as the same wrapped line. | `issue_465_*`, `a_shell_gets_no_up_or_down_*`, `herdr2_tells_a_shell_*` |
| b9535e16 | An address goes on over Japanese and Chinese letters in its path or query. | `issue_1480_*` |
| 2300e88b | A path that its program broke over two rows is named whole. It opens nothing, and is copied only where the frame shows its end. | `issue_1898_*` |
| 0f44f8e5 | The host's own bindings for agents and spaces are read from its config, and a pane that runs Vim gets the pane keys, if the person turned that on. | `issue_891_*`, `issue_679_*`, `issue_745_*` |
| 02b621af, e01c0798 | Control-Shift-C and Control-Insert copy a selection, before a mod can take the key. | `issue_1502_*` |
| 7f494c95 | Quote puts the selected rows into the message draft, without the characters nobody sees. The clipboard and the terminal get nothing. | `issue_1110_*`, `issue_691_*` |

On disk: the fingerprint of the public key this iPad had last, and the saved hosts that have not signed in with it yet
(1a57bd9a, b1562a28: `review_8954263055_*`). It is only a notice. "Erase keys and hosts" takes this file, the hosts,
their trusted keys and the SSH key (87540edc, e9f04b6f: `issue_269_*`).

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
| fac7fd94, e80a1a79 | Resume types one of four fixed commands and Return, after a tap on the row with that whole line under it, into the pane the row was drawn for, if nothing was typed or pasted on that line here and the cursor stands at what looks like an empty prompt, or at the prompt that followed a Ctrl-C from here. When the new shell is in another folder than the agent was, nothing is typed and the folder is named. | `issue_288_*`, `issue_1568_*` |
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
