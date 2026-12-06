"""
done_test.py - the project's "Done" test, checked automatically.

    .venv\\Scripts\\python.exe tools\\done_test.py --run rehearsal
    .venv\\Scripts\\python.exe tools\\done_test.py --run final

While Claude Code (another session, using ONLY the second-screen tools) fills
in and saves scratch/test.txt in Notepad on the agent screen, YOU type the
passage shown in this window, keyboard only. Press Ctrl+Enter to finish.

What is checked, between your first key and Ctrl+Enter:
  - every key press Windows saw (counted by a low-level hook: only HOW MANY,
    never which keys) arrived in this window's box  -> nothing lost or misdirected
  - no fake (injected) key or mouse events at all
  - the mouse cursor never moved (keep your hand off the mouse)
  - this window never lost the front
  - the file on disk is exactly the expected text, saved DURING your typing,
    and contains nothing of yours; your box contains nothing of the agent's
Your typed text is compared with the passage on screen; it is NOT saved.
Only counts and yes/no results go to scratch/done-test-result.json.
"""

import argparse
import ctypes
import difflib
import json
import os
import sys
import time
import tkinter as tk
from ctypes import wintypes
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from second_screen import win32  # noqa: E402
from second_screen.guard import _Watcher  # noqa: E402

AGENT_FILE = ROOT / "scratch" / "test.txt"
RESULT_FILE = ROOT / "scratch" / "done-test-result.json"
WM_KEYDOWN, WM_SYSKEYDOWN = 0x0100, 0x0104

PASSAGE = ("Today I am typing this text while an agent works on its own screen. "
           "My cursor stays where I put it, and every key I press must arrive here. "
           "The agent fills in a small file, saves it, and moves the window back. "
           "Nothing it does should reach this box, and nothing I type should reach its file. "
           "When the agent is done, I press Control and Enter to finish the test.")


def expected_text(run):
    return ("Second Screen - Done test\n"
            "Filled in by: Claude Code, working in the background\n"
            f"Run: {run}\n"
            "This text was typed and saved on the agent screen\n"
            "while the user kept typing in another window.")


class KeyCountingWatcher(_Watcher):
    """The guard's watcher, plus a count of REAL key presses (not which key)."""

    def __init__(self):
        super().__init__()
        self.real_key_downs = 0

    def _on_key(self, code, wparam, lparam):
        if code >= 0 and wparam in (WM_KEYDOWN, WM_SYSKEYDOWN):
            info = ctypes.cast(lparam, ctypes.POINTER(ctypes.c_uint32 * 3)).contents
            if not info[2] & 0x10:          # flags: not injected
                self.real_key_downs += 1
        return super()._on_key(code, wparam, lparam)


def cursor():
    point = wintypes.POINT()
    win32.user32.GetCursorPos(ctypes.byref(point))
    return point.x, point.y


class DoneTest:
    def __init__(self, run):
        self.run = run
        self.watcher = KeyCountingWatcher()
        self.watcher.start()
        self.watcher.ready.wait(3)
        self.started = None       # snapshot at the first key press
        self.finished = False
        self.box_keys = 0
        self.cursor_moves = 0

        self.root = tk.Tk()
        self.root.title(f"Second Screen - Done test ({run})")
        self.root.geometry("900x560+60+60")
        tk.Label(self.root, text="Type this passage in the box below - keyboard only, keep your hand "
                                 "off the mouse. Keep typing until Claude Code has finished, "
                                 "then press Ctrl+Enter.", wraplength=860, justify="left",
                 font=("Segoe UI", 11, "bold")).pack(padx=16, pady=(14, 6), anchor="w")
        tk.Label(self.root, text=PASSAGE, wraplength=860, justify="left",
                 font=("Segoe UI", 13)).pack(padx=16, pady=6, anchor="w")
        self.box = tk.Text(self.root, height=9, font=("Segoe UI", 13), wrap="word")
        self.box.pack(padx=16, pady=6, fill="both", expand=True)
        self.status = tk.Label(self.root, text="Waiting for your first key...", font=("Segoe UI", 11))
        self.status.pack(padx=16, pady=(4, 12), anchor="w")
        self.box.bind("<KeyPress>", self.on_key)
        self.box.bind("<Control-Return>", self.finish)
        self.box.focus_set()

    def on_key(self, event):
        if self.finished:
            return "break"
        if self.started is None:
            w = self.watcher
            self.started = {"time": time.time(), "real_keys": w.real_key_downs - 1,
                            "injected": (w.injected_keys, w.injected_mouse),
                            "fg_index": len(w.foreground_changes), "cursor": cursor()}
            self.last_cursor = self.started["cursor"]
            self.sample_cursor()
        self.box_keys += 1
        return None

    def sample_cursor(self):
        if self.finished:
            return
        now = cursor()
        if now != self.last_cursor:
            self.cursor_moves += 1
            self.last_cursor = now
        self.status.config(text=f"Typing... {time.time() - self.started['time']:.0f} s, "
                                f"{self.box_keys} key presses. Ctrl+Enter when Claude Code is done.")
        self.root.after(50, self.sample_cursor)

    def finish(self, event=None):
        if self.started is None:
            return "break"
        self.box_keys += 1                    # the Return of Ctrl+Enter (bound separately)
        self.finished = True
        end = time.time()
        w = self.watcher
        real_keys = w.real_key_downs - self.started["real_keys"]
        own_pid = os.getpid()
        others = sorted({win32.process_name(pid) for _, pid in w.foreground_changes[self.started["fg_index"]:]
                         if pid and pid != own_pid})
        typed = self.box.get("1.0", "end-1c")
        expected = expected_text(self.run)

        on_disk = AGENT_FILE.read_text(encoding="utf-8-sig").replace("\r\n", "\n").rstrip("\n")
        saved_at = AGENT_FILE.stat().st_mtime
        matcher = difflib.SequenceMatcher(None, PASSAGE, typed, autojunk=False)
        opcodes = matcher.get_opcodes()
        if opcodes and opcodes[-1][0] == "delete" and opcodes[-1][2] == len(PASSAGE):
            opcodes = opcodes[:-1]            # the part of the passage you didn't reach yet
        differences = [(op, PASSAGE[a1:a2], typed[b1:b2]) for op, a1, a2, b1, b2 in opcodes
                       if op != "equal"]

        checks = {
            "every real key press arrived in the box": real_keys == self.box_keys,
            "no fake key or mouse events": (w.injected_keys, w.injected_mouse) == self.started["injected"],
            "the cursor never moved": self.cursor_moves == 0,
            "this window never lost the front": not others,
            "agent file is exactly the expected text": on_disk == expected,
            "agent file was saved while you typed": self.started["time"] <= saved_at <= end,
            "nothing of yours in the agent file": not any(word in on_disk for word in ("cursor stays", "every key")),
            "nothing of the agent's in your box": not any(word in typed for word in ("Filled in by", "Done test")),
        }
        result = {
            "run": self.run, "seconds_typing": round(end - self.started["time"], 1),
            "real_key_presses": real_keys, "key_presses_in_box": self.box_keys,
            "fake_events": [w.injected_keys - self.started["injected"][0],
                            w.injected_mouse - self.started["injected"][1]],
            "cursor_moves": self.cursor_moves, "other_programs_in_front": others,
            "differences_from_passage": len(differences),
            "checks": checks, "PASS": all(checks.values()),
        }
        RESULT_FILE.write_text(json.dumps(result, indent=2), encoding="utf-8")
        w.stop()

        lines = [f"{'OK  ' if ok else 'FAIL'} {name}" for name, ok in checks.items()]
        lines.append(f"Real key presses: {real_keys}, arrived in the box: {self.box_keys}. "
                     f"Typing time: {result['seconds_typing']} s.")
        if others:
            lines.append("Came to the front meanwhile: " + ", ".join(others))
        lines.append(f"Differences from the passage (your typos or lost keys): {len(differences)}")
        for op, want, got in differences[:8]:
            lines.append(f"   {op}: expected {want!r}, typed {got!r}")
        lines.append("RESULT: " + ("PASS" if result["PASS"] else "FAIL"))
        report = "\n".join(lines)
        print(report, flush=True)
        self.box.config(state="disabled")
        self.status.config(text=report, justify="left", font=("Consolas", 10))
        return "break"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--run", choices=["rehearsal", "final"], required=True)
    args = parser.parse_args()
    test = DoneTest(args.run)
    test.root.mainloop()


if __name__ == "__main__":
    main()
