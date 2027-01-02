"""The end-to-end test's own parts: bytes, headers, parsers and counting.

None of these start Claude Code, Herdr or yebisu-bell.
"""

import json
import os
from pathlib import Path
import socket
import sys
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts" / "bell"))

import e2e  # noqa: E402
from e2e_lab import apple, curve, http2, isolate, model, phone, questions, results, terminal, wire  # noqa: E402
from e2e_lab.host import is_dialog  # noqa: E402

VECTORS = ROOT / "crates" / "yebisu-bell-core" / "fixtures" / "vectors"


def vectors(name):
    return json.loads((VECTORS / f"{name}.json").read_text(encoding="utf-8"))


class WireTest(unittest.TestCase):
    """Against the vectors that the program and the apps are checked with."""

    def test_sealed_texts_open_and_damaged_ones_do_not(self):
        said = vectors("seal")
        key = curve.Key(int(said["device"]["private_hex"], 16))
        self.assertEqual(wire.b64(key.public), said["device"]["public"])
        for case in said["cases"]:
            opened = wire.unseal(key, case["info"], wire.unb64(case["sealed"]))
            self.assertEqual(opened.decode(), case["plaintext"], case["name"])
        for case in said["refused"]:
            sealed = wire.unb64(case["sealed"])
            self.assertIsNone(wire.unseal(key, case.get("info", wire.ALERT), sealed), case)

    def test_cards(self):
        said = vectors("card")
        for case in said["cases"]:
            self.assertEqual(wire.card_bytes(case["card"]).hex(), case["framed_hex"], case["name"])
            self.assertTrue(wire.is_genuine(case["card"]))
        changed = {**said["cases"][0]["card"], "body": "rm -rf /"}
        self.assertFalse(wire.is_genuine(changed))

    def test_answers_and_their_signatures(self):
        said = vectors("answer")
        for case in said["cases"]:
            answer = case["answer"]
            framed = wire.answer_bytes(answer)
            self.assertEqual(framed.hex(), case["framed_hex"], case["name"])
            level = "presence" if answer["level"] == "presence" else "everyday"
            public = wire.unb64(said["keys"][level]["public"])
            self.assertTrue(curve.verify(public, framed, wire.unb64(answer["signature"])), case["name"])
            self.assertFalse(curve.verify(public, framed + b"\0", wire.unb64(answer["signature"])))

    def test_receipts_and_sessions(self):
        said = vectors("receipt")
        for case in said["cases"]:
            framed = wire.receipt_bytes(said["hub"], said["device"], case["receipts_json"].encode())
            self.assertEqual(framed.hex(), case["framed_hex"], case["name"])
        said = vectors("session")
        framed = wire.session_bytes(said["hub"], said["session"]["device"], bytes.fromhex(said["nonce_hex"]))
        self.assertEqual(framed.hex(), said["session"]["framed_hex"])

    def test_own_signature_and_key_file(self):
        key = curve.Key()
        signature = key.sign(b"message")
        self.assertTrue(curve.verify(key.public, b"message", signature))
        self.assertFalse(curve.verify(curve.Key().public, b"message", signature))
        self.assertRaises(ValueError, curve.decode, b"\4" + bytes(64))
        self.assertTrue(key.pem().startswith("-----BEGIN PRIVATE KEY-----\n"))

    def test_push_numbers(self):
        self.assertEqual(wire.push_id("abababab-abab-abab-abab-abababababab"), "ab" * 16)
        for wrong in ("", "ab" * 16, "ABABABAB-abab-abab-abab-abababababab"):
            self.assertIsNone(wire.push_id(wrong), wrong)


class Http2Test(unittest.TestCase):
    def test_headers_of_the_standard(self):
        # RFC 7541, C.4: Huffman codes and a table that grows.
        reader = http2.HeaderReader()
        first = reader.read(bytes.fromhex("828684418cf1e3c2e5f23a6ba0ab90f4ff"))
        self.assertEqual(first, [(":method", "GET"), (":scheme", "http"), (":path", "/"),
                                 (":authority", "www.example.com")])
        second = reader.read(bytes.fromhex("828684be5886a8eb10649cbf"))
        self.assertEqual(second[3:], [(":authority", "www.example.com"), ("cache-control", "no-cache")])
        third = reader.read(bytes.fromhex("828785bf408825a849e95ba97d7f8925a849e95bb8e8b4bf"))
        self.assertEqual(third[4:], [("custom-key", "custom-value")])

    def test_a_small_table_forgets(self):
        reader = http2.HeaderReader(limit=50)
        reader.read(http2.write_headers({"a": "b"}).replace(b"\0", b"\x40", 1))
        self.assertEqual(reader.kept, [("a", "b")])
        reader.read(b"\x40\1c\1d")
        self.assertEqual(reader.kept, [("c", "d")])

    def test_broken_headers(self):
        for wrong in (b"\xff\xff\xff\xff\xff\xff\xff", b"\xbf", b"\x40\x05ab", b"\x80", b"\x00\x81\x00\x00"):
            with self.assertRaises(http2.Broken, msg=wrong.hex()):
                http2.HeaderReader().read(wrong)

    def test_a_request_in_pieces(self):
        got = []

        def answer(headers, body):
            got.append((headers, body))
            return 400, {"apns-id": "x"}, b"{}"

        server = http2.Server(answer)
        self.addCleanup(server.close)
        block = http2.write_headers({":method": "POST", ":path": "/3/device/ab"})
        with socket.create_connection(("127.0.0.1", server.port), 5) as link:
            link.sendall(http2.PREFACE + http2.frame(http2.SETTINGS, 0, 0)
                         + http2.frame(http2.HEADERS, http2.PADDED | http2.PRIORITY, 1, b"\2" + bytes(5) + block[:9] + b"\0\0")
                         + http2.frame(http2.CONTINUATION, http2.END_HEADERS, 1, block[9:])
                         + http2.frame(http2.DATA, 0, 1, b"ab")
                         + http2.frame(http2.DATA, http2.END_STREAM | http2.PADDED, 1, b"\1c\0"))
            file, status = link.makefile("rb"), None
            while status is None:
                head = file.read(9)
                payload = file.read(int.from_bytes(head[:3], "big"))
                if head[3] == http2.HEADERS:
                    status = dict(http2.HeaderReader().read(payload))
        self.assertEqual(got, [({":method": "POST", ":path": "/3/device/ab"}, b"abc")])
        self.assertEqual(status, {":status": "400", "apns-id": "x"})


class ClosingTest(unittest.TestCase):
    """Whoever still waits at a closed file takes what comes to the next one with its number."""

    def test_a_closed_server_leaves_nobody_waiting(self):
        server = http2.Server(lambda headers, body: (200, {}, b""))
        with socket.create_connection(("127.0.0.1", server.port)) as link:
            while not server.links:
                time.sleep(0.01)
            server.close()
            self.assertEqual(link.recv(1), b"")
        server.waiting.join(5)
        self.assertFalse(server.waiting.is_alive())
        with self.assertRaises(OSError):
            socket.create_connection(("127.0.0.1", server.port)).close()

    def test_a_closed_terminal_reads_no_more(self):
        shell = terminal.Terminal(["/bin/sh", "-c", "echo there; exec sleep 60"], {"PATH": os.defpath}, "/")
        self.assertTrue(shell.wait("there"))
        shell.close()
        self.assertFalse(shell.reader.is_alive() or shell.is_alive())
        shell.close()


class AppleTest(unittest.TestCase):
    def setUp(self):
        self.apple = apple.Apple()
        self.addCleanup(self.apple.close)

    def token(self, now, key=None, team=apple.TEAM):
        head = wire.b64(wire.compact({"alg": "ES256", "kid": apple.KEY_ID}))
        claims = wire.b64(wire.compact({"iss": team, "iat": now}))
        signature = (key or self.apple.provider).sign(f"{head}.{claims}".encode())
        return f"bearer {head}.{claims}.{wire.b64(signature)}"

    def headers(self, **changes):
        fields = {":method": "POST", "apns-topic": apple.TOPIC, "apns-push-type": "alert", "apns-priority": "10",
                  "apns-expiration": "1800000000", "apns-collapse-id": "c",
                  "apns-id": "abababab-abab-abab-abab-abababababab", "authorization": self.token(1000)}
        return {**fields, **{name.replace("_", "-"): value for name, value in changes.items()}}

    def test_what_apple_refuses(self):
        refusal = lambda body=b"{}", now=1000, **changes: self.apple.refusal(self.headers(**changes), body, now)
        self.assertIsNone(refusal())
        self.assertEqual(refusal(b""), "PayloadEmpty")
        self.assertEqual(refusal(json.dumps("x" * 4096).encode()), "PayloadTooLarge")
        self.assertEqual(refusal(apns_topic="other"), "TopicDisallowed")
        self.assertEqual(refusal(apns_id="1"), "BadMessageId")
        self.assertEqual(refusal(apns_collapse_id="c" * 65), "BadCollapseId")

    def test_provider_tokens(self):
        for wrong in ("", "bearer a.b.c", self.token(1000, curve.Key()), self.token(1000, team="OTHER")):
            self.assertEqual(self.apple.refusal(self.headers(authorization=wrong), b"{}", 1000), "InvalidProviderToken")
        self.assertEqual(self.apple.refusal(self.headers(), b"{}", 9000), "InvalidProviderToken")


class ParserTest(unittest.TestCase):
    def test_steps_of_a_script(self):
        ask = {"role": "user", "content": [{"type": "text", "text": "please run lab:one-7"}]}
        used = {"role": "assistant", "content": [{"type": "tool_use"}]}
        back = {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "a", "content": "lab:other"}]}
        self.assertEqual(model.locate([ask]), ("one-7", 0))
        self.assertEqual(model.locate([ask, used, back]), ("one-7", 1))
        self.assertEqual(model.locate([ask, used, back, {"role": "user", "content": "lab:two"}]), ("two", 0))
        self.assertIsNone(model.locate([{"role": "user", "content": "hello"}]))

    def test_first_result_of_a_tool_counts(self):
        mock = model.Model("key")
        self.addCleanup(mock.close)
        result = lambda text: [{"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "a", "content": [{"type": "text", "text": text}]}]}]
        mock.note(result("いいえ"), 1)
        mock.note(result("later"), 2)
        self.assertEqual(mock.wait_result("a", 0)["text"], "いいえ")
        self.assertIsNone(mock.wait_result("b", 0))
        self.assertRaises(ValueError, lambda: [mock.script("x"), mock.script("x")])

    def test_words_of_a_terminal(self):
        raw = "\x1b]0;title\x07\x1b[2J\x1b[1;32mDo\x1b[1Cyou want\r\nto \x1b(Bproceed?\x1b[0m".encode()
        self.assertEqual(terminal.squeezed(terminal.words(raw)), "Doyouwanttoproceed?")

    def test_pairing_link(self):
        link = f"  https://127.0.0.1:7444/pair#t=ab-C_1&fp={'0f' * 32}"
        self.assertEqual(phone.read_link(link + "\n"), ("https://127.0.0.1:7444", "ab-C_1", "0f" * 32))
        self.assertIsNone(phone.read_link(link), "the rest may still be on its way")

    def test_dialogs(self):
        screen = " Bash command\n echo run-7 >>\n log.txt\n Do you want to proceed?\n ❯ 1. Yes"
        self.assertTrue(is_dialog(screen, "run-7 "))
        self.assertTrue(is_dialog(screen, "run-7 >> log.txt"))
        self.assertFalse(is_dialog(screen, "run-8 "))
        self.assertFalse(is_dialog("❯ echo run-7"))

    def test_command_line(self):
        self.assertEqual(e2e.arguments(["--cases", "race,plain"]).cases, ["race", "plain"])
        line = isolate.command(Path("/r"), {"bell": Path("/b")}, ["--seed", "1"])
        self.assertEqual(line[:2], ["env", "-i"])
        self.assertIn("--net", line)
        self.assertEqual(line[-2:], ["--seed", "1"])
        self.assertLess(line.index("/b"), line.index("--"))


class JudgeTest(unittest.TestCase):
    """The judge must see an answer that reached the wrong question."""

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.folder = Path(directory.name)

    def test_a_command(self):
        asked = questions.bash(7, self.folder)
        self.assertFalse(asked.ways["allow"].is_right("done-7"), "it says so, but nothing ran")
        self.assertTrue(asked.ways["deny"].is_right(questions.DENIED))
        self.assertTrue(asked.ways["words"].is_right(questions.WORDS.format(number=7)))
        self.assertFalse(asked.ways["words"].is_right(questions.WORDS.format(number=8)))
        self.assertFalse(asked.ways["deny"].is_right(questions.WORDS.format(number=7)))
        (self.folder / "log.txt").write_text("run-7\n")
        self.assertTrue(asked.ways["allow"].is_right("done-7\n"))
        self.assertFalse(asked.ways["allow"].is_right("done-8"))
        self.assertFalse(asked.ways["deny"].is_right(questions.DENIED), "it was refused, but ran")

    def test_files(self):
        asked = questions.edit(3, self.folder)
        path = self.folder / "app-3.py"
        self.assertTrue(asked.ways["deny"].is_right(questions.DENIED))
        path.write_text(path.read_text().replace("line_20 = 20", "line_20 = '二十 3'"))
        self.assertTrue(asked.ways["allow"].is_right(f"The file {path} has been updated"))
        self.assertFalse(asked.ways["deny"].is_right(questions.DENIED))
        asked = questions.write(4, self.folder)
        self.assertFalse(asked.ways["allow"].is_right("new-4.md"))
        self.assertTrue(asked.ways["deny"].is_right(questions.DENIED))

    def test_questions_of_the_agent(self):
        asked = questions.single(5, self.folder)
        right = 'Your questions have been answered: "{}"="SQLite 5". You can now continue'
        self.assertTrue(asked.ways["label1"].is_right(right.format(asked.marker)))
        self.assertFalse(asked.ways["label0"].is_right(right.format(asked.marker)))
        asked = questions.several(6, self.folder)
        texts = [part["question"] for part in asked.ask["input"]["questions"]]
        answers = ", ".join(f'"{text}"="{answer}"' for text, answer in zip(texts, ("Python", "JSON, HTML", "明日")))
        self.assertTrue(asked.ways["labels"].is_right(f"Your questions have been answered: {answers}. You"))
        self.assertFalse(asked.ways["labels"].is_right(f"Your questions have been answered: {answers[:-1]}. You"))
        self.assertFalse(asked.ways["own"].is_right(f"Your questions have been answered: {answers}. You"))

    def test_presses(self):
        choice = lambda number, label, effect, need: {"id": number, "label": label, "effect": effect, "need": need}
        card = {"title": "Bash", "body": "echo run-7 >> log.txt", "reply": "unlocked", "parts": [
            {"text": "?", "choices": [choice("c1", "Yes", "allow", "presence"), choice("c2", "No", "deny", "locked")]}]}
        self.assertTrue(questions.bash(7, self.folder).fits(card))
        self.assertFalse(questions.bash(70, self.folder).fits(card))
        self.assertEqual(phone.choose("allow")(card), ([{"choices": ["c1"], "text": None}], None, "presence"))
        self.assertEqual(phone.choose("deny")(card), ([{"choices": ["c2"], "text": None}], None, "locked"))
        self.assertEqual(phone.say("だめ")(card), ([], "だめ", "unlocked"))
        self.assertRaises(phone.Fault, phone.say("x"), {**card, "reply": "none"})
        self.assertEqual(phone.fill((["No"], None))(card), ([{"choices": ["c2"], "text": None}], None, "locked"))
        self.assertEqual(phone.fill(([], "own"))(card)[2], "unlocked")


class ResultsTest(unittest.TestCase):
    def row(self, number, **changes):
        at = number * 1_000_000_000
        return {"case": "measured", "kind": "Bash", "by": "device", "first": False, "question": f"q{number}",
                "sent": at, "drawn": at + 40_000_000, "pushed": at + 30_000_000, "pressed": at + 500_000_000,
                "resumed": at + (550 + number) * 1_000_000, "right": True, "verdict": "applied", **changes}

    def record(self, number):
        event = lambda name, **fields: {"event": name, "at_ms": number * 1000 + 510, "question": f"q{number}", **fields}
        return [event("wait"), event("push_sent", push=f"p{number}"),
                {"event": "push_result", "at_ms": 0, "push": f"p{number}"}, event("answer_received"),
                event("committed"), event("handed_over", result="applied"), event("answer_decided"), event("resolved")]

    def summary(self, rows, record=(), late=(), checks=()):
        quiet = {"faults": [], "refused": [], "pushes": len(rows), "foreign": 0}
        return results.summary(rows, list(late), list(checks), quiet, list(record))

    def test_percentiles(self):
        values = [float(number) for number in range(1, 101)]
        self.assertEqual([results.percentile(values, share) for share in (0.5, 0.95, 1.0)], [50.0, 95.0, 100.0])
        self.assertEqual(results.percentile([7.0], 0.95), 7.0)
        self.assertIsNone(results.spread([]))

    def test_a_good_run(self):
        rows = [self.row(number) for number in range(1, 5)]
        result = self.summary(rows, [line for number in range(1, 5) for line in self.record(number)])
        self.assertTrue(results.is_good(result))
        self.assertEqual(result["times"]["drawn_pushed"]["median"], -10.0)
        self.assertEqual(result["times"]["pressed_resumed"], {"n": 4, "median": 52.0, "p95": 54.0, "max": 54.0, "min": 51.0})
        self.assertEqual(result["times"]["received_resumed"]["max"], 44.0)

    def test_what_makes_a_run_bad(self):
        good = self.record(1)
        cases = {
            "wrong": self.summary([self.row(1, right=False)], good),
            "unanswered": self.summary([self.row(1, resumed=None, right=False)], good),
            "not_applied": self.summary([self.row(1, verdict="unknown")], good),
            "late_accepted": self.summary([self.row(1)], good, late=[{"fine": False, "said": "applied"}]),
            "failed_checks": self.summary([self.row(1)], good, checks=[{"fine": False}]),
            "missing_lines": self.summary([self.row(1)], good[:-1]),
        }
        for name, result in cases.items():
            self.assertFalse(results.is_good(result), name)
            self.assertEqual(len(result[name]), 1, name)
        lost = [{**line, "result": "lost"} if line["event"] == "handed_over" else line for line in good]
        self.assertFalse(results.is_good(self.summary([self.row(1)], lost)))

    def test_races_and_held_questions_do_not_count_in_the_times(self):
        result = self.summary([self.row(1), self.row(2, case="race", by="terminal", verdict="lost"), self.row(3, held=3)])
        self.assertEqual(result["times"]["pressed_resumed"]["n"], 1)
        self.assertEqual(result["race"], {"terminal won, phone told lost": 1})

    def test_the_page(self):
        about = {"date": "2026-12-25", "commands": ["run --seed 1"], "versions": {"Herdr": "herdr 0.9.5"}}
        text = results.page(about, self.summary([self.row(1)], self.record(1)))
        self.assertIn("test numbers, not the score", text)
        self.assertIn("| Herdr | herdr 0.9.5 |", text)
        self.assertIn("| **wrong: the agent got something else than was answered to this question** | **0** |", text)
        self.assertIn("| Answer leaves the phone -> its result is at the model | 1 | 51 | 51 | 51 |", text)
        self.assertIn("told about late answers:\n\n- none\n", text)
        self.assertTrue(text.endswith("\n") and not text.endswith("\n\n"))
        self.assertNotIn("Made-up schedules", text)

    def test_the_page_with_runs_of_the_other_runner(self):
        about = {"date": "2026-12-25", "commands": ["run --seed 1"], "versions": {"Herdr": "herdr 0.9.5"}}
        run = {"pass": 50, "fault": 2, "wrong": 1, "could_not_run": 0, "questions": 120, "answers": 200}
        text = results.page(about, self.summary([self.row(1)], self.record(1)), {"built-in": run})
        self.assertIn("| built-in | 53 | 50 | 2 | 1 | 0 | 120 | 200 |", text)


if __name__ == "__main__":
    unittest.main()
