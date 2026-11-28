#!/usr/bin/env python3
"""#277: run testKeyboardSplitInset (SmokeQA+SplitInset.swift) on HERDR_IOS_SIMULATOR.

The test splits the software keyboard from inside a Simulator build (YEBISU_QA_SPLIT_INSET,
`split_keyboard_qa.rs`: UIKit's private `setSplit:YES animated:YES`, never in a device build)
and checks that qa.state's `keyboard`, the inset the terminal takes, stays at least 300 pt while
the keyboard is Undocked. It needs a Simulator that can split (the iPad mini (A20 Pro) can; the
iPad Pro 13-inch (M5) cannot). This uses keyboard-bar-check.py's runner (build, install, run,
keep the KBAR lines, screenshots and summary.json in --out) with this one test. Exits with
xcodebuild's status. A device's split keyboard stays an owner device check (docs/device-check.md
#277). Simulator results do not prove real IME or hardware keyboard behaviour (AGENTS.md).
"""
import importlib.util
from pathlib import Path
import sys

TESTS = ('testKeyboardSplitInset',)


def runner():
    """keyboard-bar-check.py as a module (its file name has hyphens)."""
    path = Path(__file__).resolve().with_name('keyboard-bar-check.py')
    spec = importlib.util.spec_from_file_location('keyboard_bar_check', path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


if __name__ == '__main__':
    check = runner()
    check.TESTS = TESTS
    sys.exit(check.main())
