"""The built-in night answered with this Mac's own keys, through the Simulator's hardware keyboard.

XCTest's Return key never reaches the deck, and its line feed arrives as a Return that may have been text.
Here System Events presses real key codes, which the program that shows the Simulator hands to iPadOS as a
hardware keyboard, and the app's lines (deck_oracle.py) say what came of each. That program is Device Hub
since Xcode 27 and was Simulator.app before; it must be in front, so this is only for a runner or a Mac
that nobody types on.
"""
import json
import os
from pathlib import Path
import subprocess
import time

LOG = 'deck-hardware-keys.jsonl'
CODES = {'return': 36, 'tab': 48, 'space': 49, '1': 18}
# On the runner's screen of 1024 by 768: the middle of the device, over the card's text, and the button.
DEVICE, KEYBOARD = (632, 330), (586, 57)
PAUSE = 0.6  # Past the 400 ms in which a screen that changed takes no press.


class NoKeys(Exception):
    """This Mac sends the Simulator no keys, or not the app."""


class Deck:
    def __init__(self, path):
        self.path = Path(path)

    def lines(self):
        text = self.path.read_text() if self.path.is_file() else ''
        # The last line may still be on its way.
        whole = text[:text.rfind('\n') + 1]
        return sorted((json.loads(line) for line in whole.splitlines()), key=lambda line: line['n'])

    def front(self):
        return next((line for line in reversed(self.lines()) if line['kind'] == 'front'), None)

    def wait(self, what, ready, limit):
        """The lines once `ready` holds for them; None after `limit` seconds."""
        end = time.monotonic() + limit
        while time.monotonic() < end:
            lines = self.lines()
            if ready(lines):
                return lines
            time.sleep(0.05)
        print(f'DECK KEYS no {what} within {limit} s', flush=True)
        return None


def script(text):
    sent = subprocess.run(['osascript', '-e', text], text=True, capture_output=True, timeout=30)
    if sent.returncode != 0:
        raise NoKeys(' '.join(sent.stderr.split()))
    return sent.stdout.strip()


def press(name):
    script(f'tell application "System Events" to key code {CODES[name]}')


def show(device):
    """Puts `device` on this Mac's screen, in front."""
    if subprocess.run(['open', '-a', 'DeviceHub'], timeout=60).returncode == 0:
        time.sleep(10)
        command = ['open', f'devices://device/open?id={device}']
    else:
        command = ['open', '-a', 'Simulator', '--args', '-CurrentDeviceUDID', device]
    opened = subprocess.run(command, text=True, capture_output=True, timeout=60)
    if opened.returncode != 0:
        raise NoKeys(' '.join(opened.stderr.split()))
    time.sleep(10)


def connect(deck, picture):
    """Returns once a key of this Mac reaches the deck. Device Hub passed none on before it was clicked (run
    53185427409) and shows no window to System Events, so the clicks go where that run's picture has the
    device and the keyboard button."""
    for number, clicks in enumerate(((DEVICE,), (KEYBOARD, DEVICE)), 1):
        for x, y in clicks:
            script(f'tell application "System Events" to click at {{{x}, {y}}}')
            time.sleep(1)
        count = len(deck.lines())
        press('tab')
        came = deck.wait('first key', lambda lines: since(lines, count, 'key'), 5)
        subprocess.run(['screencapture', '-x', str(picture.with_stem(f'{picture.stem}-{number}'))], text=True, capture_output=True, timeout=60)
        if came:
            print(f'DECK KEYS the first key came after {clicks}', flush=True)
            return
    front = script('tell application "System Events" to get name of first application process whose frontmost is true')
    raise NoKeys(f'no key of this Mac reached the deck; in front: {front}')


def since(lines, count, kind):
    return [line for line in lines[count:] if line['kind'] == kind]


def answer(deck, press=press):
    """Answers the card on the screen: with Return, or with 1 and Return where that takes two steps. The
    names of the keys that did it."""
    used, name = [], 'return'
    while len(used) < 8:
        count = len(deck.lines())
        time.sleep(PAUSE)
        press(name)
        used.append(name)
        if deck.wait(f'key {name}', lambda lines: since(lines, count, 'key'), 3) is None:
            raise NoKeys(f'{name} never reached the deck')
        # Its result stands right behind the key; a press that was not taken has none.
        time.sleep(0.3)
        came = [line['result'] for line in since(deck.lines(), count, 'result')]
        if 'answered' in came or since(deck.lines(), count, 'front'):
            return used
        if came and came[-1] in ('armed', 'picked'):
            name = 'return'
        elif came and came[-1] == 'not_shown':
            name = 'space'
        else:
            name = 'return' if name == 'space' else '1'
    raise RuntimeError(f'the keys {used} did not answer {deck.front()}')


def night(device, bundle_id, documents, picture):
    """Plays the night on the booted `device`; the keys each card took. `picture` gets this Mac's screen."""
    deck = Deck(documents / LOG)
    show(device)
    child = {'YEBISU_QA_AX': '1', 'YEBISU_DECK_QA': '1', 'YEBISU_DECK_QA_LOG': LOG, 'YEBISU_SMOKE_OBSERVE': '1'}
    subprocess.run(['xcrun', 'simctl', 'launch', '--terminate-running-process', device, bundle_id], check=True, timeout=120,
                   env={**os.environ, **{f'SIMCTL_CHILD_{name}': value for name, value in child.items()}})
    if deck.wait('card', lambda lines: since(lines, 0, 'front'), 60) is None:
        raise NoKeys('the deck did not open')
    time.sleep(2)
    connect(deck, picture)
    taken = []
    while deck.front()['standing'] != 'end':
        taken.append(answer(deck))
        print('DECK KEYS', len(taken), ' '.join(taken[-1]), flush=True)
        if len(taken) > 60:
            raise RuntimeError('the night does not end')
    given = sum(line['result'] == 'answered' for line in since(deck.lines(), 0, 'result'))
    deck.wait('answers', lambda lines: len(since(lines, 0, 'answer')) >= given, 15)
    return taken
