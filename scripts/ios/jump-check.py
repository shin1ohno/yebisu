#!/usr/bin/env python3
"""L5 on the Simulator: a forward to T through the jump host J, both private sshds on this Mac.

  just ios-jump                  # python3 scripts/guarded.py python3 scripts/ios/jump-check.py
  jump-check.py [--port 8000] [--keep]

Modelled on forward-check.py (issue 140), whose sshd, key-line and run helpers it uses.

1. Two private sshds on 127.0.0.1, J and T, each with a fresh ed25519 host key (distinct, so no
   route shares a key, F-5), and `python3 -m http.server` on 127.0.0.1:PORT serving a marker.
2. The app, bundled and installed on the Simulator $HERDR_IOS_SIMULATOR names, gets J and T as
   saved hosts (T selected, named `forward-qa` for SmokeQA's row id) and both keys pinned.
3. XCUITest SmokeQA/testForwardKeyLine prints the app's key line. T's authorized_keys gets it
   without `restrict` (forward-check.py). With T saved routed, SmokeQA/testJumpLine prints the
   line the Edit host sheet shows for J (`qa.hosts.jump-line.0`, L5 d); it must equal the line a
   Python port of `next_hops` and `ClientKey::jump_line` builds (checked first against FT-14's
   strings), and J's authorized_keys gets the app's line.
4. SmokeQA/testForwardPort runs once per phase, the app terminated before each phase's files are
   written and before any file is read:
   - direct: T saved without options, the connect-time baseline;
   - routed (L5 a): T saved with `jumps: [J]`;
   - alias (L5 c): T with `jumps: [J]` and a HostKeyAlias, its key pinned only under the alias,
     and still only there after the run;
   - nc (L5 b): J's line is the plain `restrict` key line; the forward must fail and J's sshd.log
     must show the refused `direct-tcpip`.
   The routed connect time may exceed the direct one by at most 1 s (plan-3 §5.3 M1 Perf).
5. B1 (L5 e): T saved direct and pinned under its own name; SmokeQA/testJumpAliasDelete moves it
   to an unused HostKeyAlias with Trust, deletes it and adds it again: the new scan must ask for
   Trust (`qa.state` step=trust), and no pin of T's key may be left in known_hosts.
6. The run's logs and summary.json stay in target/ios-jump/RUN.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import time

FORWARD_SPEC = importlib.util.spec_from_file_location("forward_check", Path(__file__).with_name("forward-check.py"))
forward = importlib.util.module_from_spec(FORWARD_SPEC)
FORWARD_SPEC.loader.exec_module(forward)

JUMP_LINE_LIMIT = 8191
ALIAS = "jump-qa-t.invalid"
# L5 (e)'s alias: a name no saved host uses.
E_ALIAS = "jump-qa-e.invalid"
# testJumpLine's line and testJumpAliasDelete's last step (SmokeQA+SshOptions.swift).
APP_LINE = re.compile(r"^JUMP-LINE (restrict,\S.*?)\s*$", re.M)
E_STEP = re.compile(r"^JUMP-E step=([a-z-]+)\s*$", re.M)
# The app's key fields: the algorithm and the base64 blob, without the comment.
KEY_FIELDS = re.compile(r"^(ecdsa-sha2-nistp256 [A-Za-z0-9+/]+=*)(?: (.*))?$")
CONNECTED = re.compile(r"QAAX wait ok 'the wire peer is connected' after ([0-9.]+) s")
# sshd's log line for a direct-tcpip it refused [推測: OpenSSH serverloop.c and channels.c].
REFUSED = re.compile(r"refused local port forward|but the request was denied")
PROHIBITED = "does not allow forwarding for this iPad"
PHASES = ("direct", "routed", "alias", "nc")


class JumpLineTooLong(ValueError):
    def __init__(self, length):
        super().__init__("the jump host line would be %d bytes long; the limit is 8191" % length)
        self.length = length


def parse_args(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--port", type=int, default=8000, help="the host port to forward (1 to 65535)")
    parser.add_argument("--keep", action="store_true", help="leave the sshds and http.server running")
    args = parser.parse_args(argv)
    if not 1 <= args.port <= 65535:
        parser.error("--port must be 1 to 65535")
    return args


# --- The Python port of the routing rules (yebisu hosts/routes.rs, hosts/jump_lines.rs) and of
# --- herdr-ssh's PermitOpen and ClientKey::jump_line (permit.rs, client_key.rs).

def parse_target(text):
    """`user@host[:port]` or `user@[v6][:port]` as herdr_ssh::Target::parse reads a saved target:
    (user, lower-case host without a trailing dot, port)."""
    user, at, rest = text.partition("@")
    if not at or not user or not rest or "," in text or text.startswith("ssh://"):
        raise ValueError("not a target: %r" % text)
    if rest.startswith("["):
        host, close, tail = rest[1:].partition("]")
        if not close or not host or ":" not in host:
            raise ValueError("not a target: %r" % text)
        port = tail[1:] if tail.startswith(":") else ("22" if not tail else None)
    else:
        host, colon, port = rest.partition(":")
        port = port if colon else "22"
        if ":" in port:
            raise ValueError("not a target: %r" % text)
    if port is None or not port.isdigit() or not 1 <= int(port) <= 65535:
        raise ValueError("not a target: %r" % text)
    host = host.lower()
    if host.endswith("."):
        host = host[:-1]
    if not host or any(c.isspace() for c in host):
        raise ValueError("not a target: %r" % text)
    return user, host, int(port)


def permit_open(target):
    """PermitOpen::to: the host and port a direct-tcpip names, IPv6 bracketed."""
    _, host, port = parse_target(target)
    return permit_open_host(host, port)


def chain(hosts, target):
    """routes::chain: the jumps before `target`, first contacted first, following only the first
    jump's own route; ValueError on a cycle or an unsaved jump."""
    followed, segments, current = [], [], target
    while True:
        if current in followed:
            raise ValueError("%s: cycle" % target)
        followed.append(current)
        hops = hosts.get("ssh_options", {}).get(current, {}).get("jumps", [])
        unknown = [jump for jump in hops if jump not in hosts["targets"]]
        if unknown:
            raise ValueError("%s: %s is not saved" % (target, unknown[0]))
        if not hops:
            break
        segments.append(hops)
        current = hops[0]
    return [hop for hops in reversed(segments) for hop in hops]


def next_hops(hosts):
    """jump_lines::next_hops: each jump's sorted permitopen values over every saved route."""
    sets = {}
    for host in hosts["targets"]:
        try:
            hops = chain(hosts, host)
        except ValueError:
            continue
        for index, jump in enumerate(hops):
            following = hops[index + 1] if index + 1 < len(hops) else host
            sets.setdefault(jump, set()).add(permit_open(following))
    return {jump: sorted(values) for jump, values in sorted(sets.items()) if values}


def comment_field(comment):
    """The comment as client_key.rs writes it: every non-graphic ASCII character becomes '-'."""
    return "".join(c if "!" <= c <= "~" else "-" for c in comment)


def jump_line(key_fields, comment, permits):
    """ClientKey::jump_line: `restrict,port-forwarding,permitopen="…",… <key> <comment>`."""
    if not permits:
        raise ValueError("an empty set is no set: the key would forward anywhere")
    line = "restrict,port-forwarding" + "".join(',permitopen="%s"' % permit for permit in sorted(set(permits)))
    line += " " + key_fields
    if comment:
        line += " " + comment_field(comment)
    if len(line.encode()) > JUMP_LINE_LIMIT:
        raise JumpLineTooLong(len(line.encode()))
    return line


def split_key_line(app_line):
    """The app's key line (`restrict` dropped, forward-check.py) as (key fields, comment)."""
    match = KEY_FIELDS.match(forward.authorized_line(app_line))
    if not match:
        raise ValueError("not the app's public key line")
    return match.group(1), match.group(2) or ""


FT14_FIELDS = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTY="


def ft14_rows():
    """FT-14's expected strings (herdr-ssh src/permit/tests.rs) as (what, got, want)."""
    line = lambda permits, comment="ipad": jump_line(FT14_FIELDS, comment, permits)
    head = "restrict,port-forwarding,"
    return [
        ("one entry", line([permit_open("a@10.0.0.2:2222")]),
         head + 'permitopen="10.0.0.2:2222" ' + FT14_FIELDS + " ipad"),
        ("two entries, sorted", line([permit_open("b@zeta.local"), permit_open("a@Alpha.Local:2200")]),
         head + 'permitopen="alpha.local:2200",permitopen="zeta.local:22" ' + FT14_FIELDS + " ipad"),
        ("IPv6", line([permit_open("a@[::1]:22")], ""), head + 'permitopen="[::1]:22" ' + FT14_FIELDS),
        ("IPv6 lower-cased", permit_open("a@[FE80::1]:2200"), "[fe80::1]:2200"),
        ("localhost:*", line(["localhost:*", "box:22"], "").split(" ")[0],
         head + 'permitopen="box:22",permitopen="localhost:*"'),
        ("comment", line([permit_open("a@box")], 'my iPad\nrestrict évil\r"x"').rsplit(" ", 1)[1],
         'my-iPad-restrict--vil-"x"'),
        ("hand-built host", permit_open_host('box",command="x', 22), "box--command--x:22"),
    ]


def permit_open_host(host, port):
    """PermitOpen::to for a Target built field by field (the fork's hand-built row)."""
    host = "".join(c if (c.isascii() and c.isalnum()) or c in ".-:" else "-" for c in host)
    return ("[%s]:%d" % (host, port)) if ":" in host else ("%s:%d" % (host, port))


def check_ft14():
    """Refuses to run with a port that disagrees with any FT-14 string."""
    wrong = [what for what, got, want in ft14_rows() if got != want]
    if wrong:
        raise RuntimeError("the jump-line port disagrees with FT-14: %s" % ", ".join(wrong))


def app_jump_line(log):
    """The line testJumpLine printed from `qa.hosts.jump-line.0` (L5 d): the last one."""
    found = APP_LINE.findall(log)
    if not found:
        raise RuntimeError("testJumpLine printed no JUMP-LINE")
    return found[-1]


def line_verdict(app, port):
    """The app's line must be byte-for-byte the port's (FT-14-checked) line."""
    return {"app": app, "port": port, "match": app == port}


def alias_delete_verdict(code, log, pinned):
    """L5 (e): the test passed, its last scan asked for Trust, and no pin of T's key is left."""
    steps = E_STEP.findall(log)
    step = steps[-1] if steps else None
    return {"exit": code, "step": step, "target_pinned_under": pinned,
            "pass": code == 0 and step == "trust" and pinned == []}


# --- The run.

def hosts_json(jump, target, options):
    """J and T saved, T selected and named `forward-qa`; `options` are T's SSH options, if any."""
    document = {"version": 1, "targets": [jump, target], "selected": target,
                "names": {jump: "jump-qa", target: "forward-qa"}}
    if options:
        document["ssh_options"] = {target: options}
    return json.dumps(document)


def phase_options(phase, jump):
    if phase == "direct":
        return {}
    if phase == "alias":
        return {"jumps": [jump], "host_key_alias": ALIAS}
    return {"jumps": [jump]}


def pin_name(target):
    """The name a target's keys are pinned under: `host` on port 22, else `[host]:port`."""
    _, host, port = parse_target(target)
    return host if port == 22 else "[%s]:%d" % (host, port)


def known_hosts(entries):
    """known_hosts lines `<name> <type> <base64>` from (name, host public key line) pairs."""
    return "".join("%s %s %s\n" % ((name,) + tuple(public.split()[:2])) for name, public in entries)


def pinned_names(text, public):
    """The names under which `public` (a host's public key line) is pinned in `text`."""
    key = " ".join(public.split()[:2])
    return sorted({line.split(" ", 1)[0] for line in text.splitlines() if line.split(" ", 1)[1:] == [key]})


def connect_seconds(log):
    found = CONNECTED.findall(log)
    if not found:
        raise RuntimeError("the log has no connect time")
    return float(found[-1])


def perf_verdict(direct, routed):
    """The routed connect may take at most 1 s more than the direct one."""
    return {"direct_s": direct, "routed_s": routed, "added_s": round(routed - direct, 3),
            "pass": routed - direct <= 1.0}


def xcodebuild_phase(spec, device, root, out, test, phase, environment):
    """forward-check.py's xcodebuild_test with a result bundle and log per phase."""
    name = "%s-%s" % (test, phase)
    log = out / ("%s.log" % name)
    command = ["xcodebuild", "test", "-project", str(spec / "SmokeOracle.xcodeproj"), "-scheme", "SmokeOracle",
               "-destination", "id=" + device, "-derivedDataPath", str(root / "target/ios-jump/build"),
               "-resultBundlePath", str(out / ("%s.xcresult" % name)), "CODE_SIGNING_ALLOWED=NO",
               "-only-testing:SmokeOracle/SmokeQA/%s" % test]
    print("JUMP COMMAND", command, flush=True)
    with log.open("w") as stream:
        result = subprocess.run(command, text=True, stdout=stream, stderr=subprocess.STDOUT, env=environment)
    print("JUMP %s: exit %d (%s)" % (name, result.returncode, log), flush=True)
    return result.returncode, log.read_text(errors="replace")


def main(argv=None):
    args = parse_args(sys.argv[1:] if argv is None else argv)
    check_ft14()
    root = Path(__file__).resolve().parents[2]
    os.chdir(root)
    out = root / "target/ios-jump" / (time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(3))
    host_dir = out / "host"
    host_dir.mkdir(parents=True)
    marker = "yebisu-jump-qa-" + secrets.token_hex(6)
    (host_dir / "www").mkdir()
    (host_dir / "www/index.html").write_text("<!doctype html><title>%s</title><p>%s</p>\n" % (marker, marker))
    sshds = {}
    for name in ("jump", "target"):
        directory = host_dir / name
        directory.mkdir()
        forward.run("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", str(directory / "host_key"))
        port = forward.free_port()
        (directory / "authorized_keys").write_text("")
        (directory / "sshd_config").write_text(forward.sshd_config(
            port, directory / "host_key", directory / "sshd.pid", directory / "authorized_keys"))
        sshds[name] = (directory, port)
    children = []
    summary = {"port": args.port, "marker": marker, "out": str(out), "phases": {}}
    try:
        for name, (directory, port) in sshds.items():
            sshd = subprocess.Popen(["/usr/sbin/sshd", "-D", "-e", "-f", str(directory / "sshd_config")],
                                    stdout=(directory / "sshd.log").open("w"), stderr=subprocess.STDOUT)
            children.append(sshd)
            forward.wait_listening(port, sshd, "the %s sshd" % name)
        server = subprocess.Popen([sys.executable, "-I", "-m", "http.server", str(args.port), "--bind", "127.0.0.1",
                                   "--directory", str(host_dir / "www")],
                                  stdout=(host_dir / "http.log").open("w"), stderr=subprocess.STDOUT)
        children.append(server)
        forward.wait_listening(args.port, server, "http.server")
        user = os.environ.get("USER") or os.getlogin()
        jump = "%s@127.0.0.1:%d" % (user, sshds["jump"][1])
        target = "%s@127.0.0.1:%d" % (user, sshds["target"][1])
        public = {name: (directory / "host_key.pub").read_text() for name, (directory, _) in sshds.items()}
        app = forward.run("bash", "scripts/ios/bundle.sh", "--package", "yebisu", "--bin", "yebisu",
                          capture_output=True).stdout.strip().splitlines()[-1]
        forward.run("bash", "scripts/ios/sim.sh", "--wait", "3", "--terminate", "--out", str(out / "install"), app)
        device = subprocess.check_output(
            ["bash", "-c", 'source scripts/ios/lib.sh; ios_sim_resolve "$HERDR_IOS_SIMULATOR"'], text=True).split()[0]
        container = Path(subprocess.check_output(
            ["xcrun", "simctl", "get_app_container", device, forward.BUNDLE, "data"], text=True).strip())
        state = container / forward.STATE
        (state / "ssh").mkdir(parents=True, exist_ok=True)
        spec = root / "scripts/ios/smoke-qa"
        forward.run("xcodegen", "generate", "--spec", str(spec / "project.yml"), "--project", str(spec))
        environment = dict(os.environ, TEST_RUNNER_FORWARD_QA_TARGET=target,
                           TEST_RUNNER_FORWARD_QA_MARKER=marker, TEST_RUNNER_FORWARD_QA_PORT=str(args.port),
                           TEST_RUNNER_JUMP_QA_TARGET=target, TEST_RUNNER_JUMP_QA_ALIAS=E_ALIAS)

        def seed(phase):
            forward.terminate(device)
            options = phase_options(phase, jump)
            (state / "yebisu-hosts.json").write_text(hosts_json(jump, target, options))
            target_name = ALIAS if phase == "alias" else pin_name(target)
            (state / "ssh/known_hosts").write_text(
                known_hosts([(pin_name(jump), public["jump"]), (target_name, public["target"])]))
            return options

        seed("direct")
        code, keys = xcodebuild_phase(spec, device, root, out, "testForwardKeyLine", "key", environment)
        if code != 0:
            raise RuntimeError("testForwardKeyLine failed")
        app_line = forward.key_line_from_log(keys)
        fields, comment = split_key_line(app_line)
        routed = {"targets": [jump, target], "ssh_options": {target: phase_options("routed", jump)}}
        port_line = jump_line(fields, comment, next_hops(routed)[jump])
        seed("routed")
        code, shown = xcodebuild_phase(spec, device, root, out, "testJumpLine", "line", environment)
        forward.terminate(device)
        if code != 0:
            raise RuntimeError("testJumpLine failed")
        verdict = line_verdict(app_jump_line(shown), port_line)
        summary["jump_line"] = verdict
        if not verdict["match"]:
            raise RuntimeError("the app's jump line differs from the FT-14-checked port's line")
        line = verdict["app"]
        (sshds["target"][0] / "authorized_keys").write_text(forward.authorized_line(app_line) + "\n")
        for phase in PHASES:
            if phase == "nc":
                (sshds["jump"][0] / "authorized_keys").write_text(app_line.strip() + "\n")
            else:
                (sshds["jump"][0] / "authorized_keys").write_text(line + "\n")
            jump_log = sshds["jump"][0] / "sshd.log"
            refused_before = len(REFUSED.findall(jump_log.read_text(errors="replace")))
            seed(phase)
            code, log = xcodebuild_phase(spec, device, root, out, "testForwardPort", phase, environment)
            forward.terminate(device)
            record = {"exit": code}
            if phase == "nc":
                refused = len(REFUSED.findall(jump_log.read_text(errors="replace"))) > refused_before
                record.update(refused_direct_tcpip=refused, prohibited_text_shown=PROHIBITED in log)
                if code == 0 or not refused:
                    raise RuntimeError("nc: the plain restrict line did not stop the forward at J")
            else:
                if code != 0:
                    raise RuntimeError("%s: testForwardPort failed (%s)" % (phase, out))
                record["connect_s"] = connect_seconds(log)
            if phase == "alias":
                names = pinned_names((state / "ssh/known_hosts").read_text(), public["target"])
                record["target_pinned_under"] = names
                if names != [ALIAS]:
                    raise RuntimeError("alias: T's key is pinned under %s" % names)
            summary["phases"][phase] = record
        seed("direct")
        code, log = xcodebuild_phase(spec, device, root, out, "testJumpAliasDelete", "alias-delete", environment)
        forward.terminate(device)
        pinned = pinned_names((state / "ssh/known_hosts").read_text(), public["target"])
        summary["alias_delete"] = alias_delete_verdict(code, log, pinned)
        if not summary["alias_delete"]["pass"]:
            raise RuntimeError("alias-delete (L5 e): %s" % summary["alias_delete"])
        summary["perf"] = perf_verdict(summary["phases"]["direct"]["connect_s"],
                                       summary["phases"]["routed"]["connect_s"])
        summary["result"] = "pass" if summary["perf"]["pass"] else "fail"
        (out / "summary.json").write_text(json.dumps(summary, indent=2))
        if not summary["perf"]["pass"]:
            raise RuntimeError("the jump added %.3f s to the connect (limit 1 s)" % summary["perf"]["added_s"])
        print("JUMP PASS: the app forwarded 127.0.0.1:%d to T through J with the line it shows; the "
              "alias pin held; a plain restrict line at J refused the route; a deleted alias "
              "left no pin." % args.port, flush=True)
    finally:
        (out / "summary.json").write_text(json.dumps(summary, indent=2))
        if not args.keep:
            for child in children:
                child.terminate()
            for child in children:
                try:
                    child.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    child.kill()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
