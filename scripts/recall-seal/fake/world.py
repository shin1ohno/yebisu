"""Generated nights: what happened, what the examiner saw of it, and what the
fake recorder kept. Everything here is made up and marked as generated."""

import base64
import hashlib
import json
import os
import random
import time

from fake.emulator import Emulator
from yebisu_seal import examiner, watch
from yebisu_seal.capture import Writer
from yebisu_seal.core import PAINT
from yebisu_seal.home import Home, day_of, night_bounds
from yebisu_seal.probe import LINE, SHORT_LINE, plant
from yebisu_seal.recorder import Recorder, RecorderFailed
from yebisu_seal.say import SHAPES
from yebisu_seal.text import width

JAPANESE = ("記録 検索 端末 画面 報告 夜間 作業 失敗 成功 修正 確認 接続 切断 再起動 欠落 申告 秘密 鍵 保存 再生 時刻 行 語句 "
            "一致 索引 圧縮 展開 試験 測定 負荷 遅延 応答 待機 監督 配下 指示 完了 停止 開始 変更 追加 削除 読込 書込 同期").split()
JOINTS = "を に は が と で から まで より へ".split()
ENDINGS = "した。 します。 できません。 を待っています。 が必要です。 しました。".split()
ENGLISH = ("recording search terminal screen report nightly worker failed passed repaired checked connect restart missing "
           "declared secret storage replay moment line phrase match index packed test measured load delay answer waiting "
           "supervisor started finished stopped changed added removed reading writing synchronised").split()


def sentence(dice, japanese):
    if japanese:
        words = [dice.choice(JAPANESE) + dice.choice(JOINTS) for _ in range(dice.randint(3, 6))]
        words.insert(dice.randrange(len(words)), f"{dice.randrange(1000)}番の")
        return "".join(words) + dice.choice(JAPANESE) + dice.choice(ENDINGS)
    return " ".join(dice.choice(ENGLISH) for _ in range(dice.randint(5, 10))) + f" {dice.randrange(1000)}"


def broken(text, cols):
    """The text as a program breaks it: at its own width, indented."""
    rows, row = [], ""
    for word in text.split(" ") if " " in text else text:
        joint = " " if " " in text and row else ""
        if sum(map(width, row + joint + word)) > cols - 4:
            rows.append(row)
            row, joint = "", ""
        row += joint + word
    return ["  " + part for part in [*rows, row]]


class Actor:
    """One terminal of the generated night."""

    def __init__(self, world, address, own=None):
        self.dice, self.world, self.address = world.dice, world, address
        self.cols, self.rows, self.created = 100, 30, world.start + world.dice.randrange(1000)
        self.key = watch.terminal_key(world.core, address, self.created)
        self.uid = hashlib.sha256(self.key.encode()).hexdigest()[:32]
        self.emulator, self.now, self.own = Emulator(self.cols, self.rows), self.created, own
        self.events, self.screens = [], []

    def write(self, text, after=3):
        self.now += after
        data = text.encode()
        self.emulator.feed(data)
        self.events.append((self.now, "output", data))

    def reconnect(self):
        """The recorder's connection broke here, and nothing was lost."""
        self.events.append((self.now, "gap", {"cause": "link_lost", "from": self.now, "to": self.now, "lines": 0}))
        self.events.append((self.now, "paint", self.emulator.drawing()))

    def look(self, redrawn=False):
        text, drawn = self.emulator.text(), self.emulator.screen()
        self.now += 400
        times = [self.now, self.now + 4, self.now + 1004, self.now + 1008]
        self.now += 1500
        self.screens.append({"k": self.key, "t": times, "cols": self.cols, "rows": self.rows, "redrawn": redrawn,
                             "a": watch.pack(text), "b": None, "drawn": [times[0], times[1], watch.pack(drawn)]})

    def scene(self, turn):
        japanese, dice = turn % 2 == 0, self.dice
        # Long outputs are most of the bytes, so only the first scenes have them.
        kind = turn // 2 % 4 if turn < 24 else turn // 2 % 3
        if kind == 0:
            for _ in range(4):
                self.write(sentence(dice, japanese)[:44] + "\r\n")
            self.write("".join(sentence(dice, japanese) + ("" if japanese else " ") for _ in range(3)) + "\r\n")
            self.look()
        elif kind == 1:
            text = ("" if japanese else " ").join(sentence(dice, japanese) for _ in range(4))
            self.write("\r\n".join(broken(text, self.cols)) + "\r\n")
            self.look()
        elif kind == 2:
            self.write("\x1b[?1049h")
            for _ in range(3):
                body = "".join(f"\x1b[{row};3H\x1b[2K{sentence(dice, japanese)}" for row in range(2, 9))
                self.write("\x1b[1;1H\x1b[7mstate\x1b[0m" + body, 120)
            self.look(True)
            self.write("\x1b[?1049l")
        else:
            for _ in range(self.rows * 5):
                self.write(sentence(dice, japanese)[:44] + "\r\n", dice.random() < 0.5)
            self.now += 2000


class World:
    def __init__(self, home, state, terminals=4, scenes=40, seed=1, probe=True, days=9):
        self.dice, self.core, self.state = random.Random(seed), "c0", state
        self.now = int(time.time() * 1000)
        self.period = self.now - days * 86_400_000
        self.key = day_of(self.now - 2 * 86_400_000)
        self.night = night_bounds(self.key, "22:00", "07:00")
        self.start = self.night[0]
        self.home = Home(str(home))
        self.home.mark_generated()
        self.home.put("salt.json", f"the same choices in every run, {seed}")
        self.actors = [Actor(self, f"t{number}") for number in range(1, terminals + 1)]
        for actor in self.actors:
            for turn in range(scenes):
                actor.scene(turn)
        self.numbered = [self.make_numbered(number) for number in range(3)] if probe else []
        self.short = [self.make_short(number) for number in range(4)] if probe else []
        self.keep_truth()
        self.keep_recording()

    def make_numbered(self, which):
        actor = Actor(self, f"t{90 + which}", "probe")
        rows, shapes = [], list(SHAPES)
        for number in range(700):
            actor.write(LINE.format(number, actor.now), 1000)
            if number % 10 == 3 and not which:
                shape = shapes[number // 10 % len(shapes)]
                text, value = plant(shape, actor.cols, self.dice)
                actor.write(text + "\r\n")
                rows.append({"k": actor.key, "plant": shape, "value": value, "at": actor.now})
            if number % 10 == 9:
                rows.append({"k": actor.key, "first": 0, "next": number + 1, "at": actor.now, "slowest_us": 90})
            if number == 350:
                actor.reconnect()
        for row in rows:
            self.home.append("watch/probe.jsonl", row)
        return actor

    def make_short(self, which):
        actor, word = Actor(self, f"t{80 + which}", "short"), f"{which:08x}"
        actor.write("".join(SHORT_LINE.format(word, number) for number in range(40)))
        self.home.append("watch/short.jsonl", {
            "k": actor.key, "core": self.core, "address": actor.address, "created_ms": actor.created, "word": word, "lines": 40,
            "rm": which % 2 == 1, "at": actor.created})
        return actor

    def every(self):
        return self.actors + self.numbered + self.short

    def keep_truth(self):
        self.home.append("periods.jsonl", {"n": 1, "build": "one", "examiner": examiner.digest(), "from": self.period})
        self.home.put("nights.json", {"start": "22:00", "end": "07:00", "nights": [
            {"key": self.key, "from": self.night[0], "to": self.night[1], "chosen": self.period}]})
        for actor in self.every():
            self.home.append("watch/terminals.jsonl", {
                "k": actor.key, "core": self.core, "address": actor.address, "own": actor.own, "state": "live",
                "at": actor.created, "created_ms": actor.created, "cols": actor.cols, "rows": actor.rows, "argv": ["sh"]})
        for actor in self.actors:
            for row in actor.screens:
                self.home.append("watch/screens.jsonl", row)
            name = f"watch/captures/{actor.key}-{actor.created}-0"
            writer = Writer(self.home.open(name, os.O_WRONLY | os.O_CREAT), {
                "k": actor.key, "core": self.core, "address": actor.address, "created": actor.created,
                "cols": actor.cols, "rows": actor.rows, "at": actor.created, "continued": False}, self.home.sealer,
                name.split("/")[-1])
            writer.data(actor.created, PAINT + b"\x1b[?9001l")
            for at, _, data in actor.events:
                writer.data(at, data)
            writer.close(actor.now, "ended")
            os.utime(self.home.path / name, (actor.now / 1000,) * 2)

    def keep_recording(self):
        for actor in self.every():
            meta = {"uid": actor.uid, "cols": actor.cols, "rows": actor.rows, "record": {
                "core": self.core, "address": actor.address, "created": actor.created}}
            with open(os.path.join(self.state, actor.uid + ".events"), "w", encoding="utf-8") as out:
                rows = [meta, [actor.created, "size", [actor.cols, actor.rows]]]
                rows += [[at, kind, base64.b64encode(data).decode() if isinstance(data, bytes) else data]
                         for at, kind, data in actor.events]
                out.write("".join(json.dumps(row) + "\n" for row in rows))
        self.report("nothing special happened\n")

    def everything_else(self, build="one"):
        """Rows that let every other goal pass, so that a test sees its own.
        They are as made up as the rest, and marked with it."""
        home, kinds = self.home, ("plain", "wrapped", "broken", "redrawn", "long")
        for minute in range(170 * 60):
            home.append("watch/readings.jsonl", {
                "at": self.period + minute * 60_000, "period": 1, "pid": 9, "running": True, "recorder": [minute * 300, 90.0],
                "cores": [{"live": 22}]})
        for number, kind in enumerate(("core_restart", "reboot", "disk_full")):
            at = self.start + 150_000 + number * 10_000
            home.append("watch/failures.jsonl", {"kind": kind, "at": at, "until": at + 5000, "core": self.core})
        home.append("watch/failures.jsonl", {"kind": "reconnect", "at": self.start + 500_000, "until": self.start + 500_000,
                                             "noted": True})
        arms = [{"seconds": 5 + 0.01 * n, "cpu_ms": 40, "winches": 0, "resized": 0} for n in range(3)]
        for index in range(20):
            home.append("results/load.jsonl", {"at": self.now, "period": 1, "kind": "agent", "how": "stopped", "look": 1,
                                               "on": arms[index % 3], "off": arms[1]})
        questions = {"merged": 1, "failed": 1, "failed_count": 1, "waiting": 1, "waiting_count": 1}
        for night in range(20):
            row = {"night": f"n{night}", "at": self.now, "period": 1, "by": "person", "asked": 5, "kinds": questions}
            home.append("results/started.jsonl", row)
            home.append("results/ask.jsonl", {**row, "right": 5, "good": questions, "seconds": 41.0, "minute": 60.0})
            home.append("results/evidence.jsonl", {"night": f"n{night}", "period": 1, "read": True, "rows": 9, "opened": 9})
        home.append("results/phrases.jsonl", {
            "at": self.now, "period": 1, "days": [], "started": True, "hits": 9000, "strange": 0, "ranked": 5000, "first": 5000,
            "clusters": [[f"k{n}", f"d{n % 9}", 10, 0] for n in range(500)],
            "table": [[language, kind, "found", 500] for language in ("japanese", "other") for kind in kinds]})
        home.append("results/compare.jsonl", {
            "at": self.now, "period": 1, "span": [0, 0], "captures": [], "terminals": [f"k{n}" for n in range(9)], "unread": 0,
            "bytes": {"equal": 20_000_000, "compared_ms": 700 * 3_600_000}, "spans": [], "lag99": 3, "lagmax": 40,
            "screens": {"equal": 1000, "characters": 900_000}, "probe": {"leaks": {}}, "short": {"programs": 100}, "roster": {}, "failures": []})

    def report(self, text):
        with open(os.path.join(self.state, "report.json"), "w", encoding="utf-8") as out:
            json.dump({"text": text}, out)


class InProcess(Recorder):
    """The fake recorder without a process for every question."""

    def __init__(self, fake, build="one"):
        super().__init__(["true"])
        self.fake, self.name = fake, build

    def build(self, pid=None):
        return self.name

    def pid(self):
        return 1

    def run(self, *arguments, timeout=120):
        out = self.fake.answer(*arguments)
        if out is None:
            raise RecorderFailed
        return out
