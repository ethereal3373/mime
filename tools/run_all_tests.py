"""
run_all_tests.py - runs every test in tests/ and writes a report that is
safe to put on GitHub, so anyone can see what was tested and how it went.

    .venv\\Scripts\\python.exe tools\\run_all_tests.py --note "why this run"

In two parts, so that you need to keep your hands off the PC only for the second:

    ... --part unseen        tests that run on an invisible desktop (tools/hidden_test.py)
    ... --part real-screen   the others: real apps, monitors, your front window and mouse

The report goes to docs/test-results/<date>_<time>.md, and a line is added
to docs/test-results/README.md.

What the report keeps: each check's name and OK/FAIL, CPU/memory numbers,
the date, the commit, and the Windows and Python versions.
What it leaves out on purpose: the details after a check's name, and any
other output. Those can contain window titles or text from your windows,
which must never go to GitHub (project rule).
"""

import argparse
import os
import platform
import re
import subprocess
import sys
import time
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RESULTS = ROOT / "docs" / "test-results"
CHECK = re.compile(r"^(OK  |FAIL) (.*)$")
KEEP_AS_IS = re.compile(r"^(RESULT: \w+|CPU while [^:]*: \{['\w: ,.]*\})$")   # only words and numbers


# Tests that need the real screen: real apps, or proof that your front window and your
# mouse are left alone. All others run on an invisible desktop.
REAL_SCREEN = ["test_frame_focus", "test_guard", "test_settings_in_front", "test_notepad", "test_office", "test_open_real_game", "test_play", "test_without_screen"]


def safe_lines(output):
    """The check lines (name only, details cut off) and pure-number lines."""
    lines = []
    for line in output.splitlines():
        line = line.rstrip()
        match = CHECK.match(line)
        if match:
            name = match.group(2).split("  - ")[0]
            if len(name) > 60:                  # an error message, not a check name: keep its start
                name = name.split(": ")[0][:60]
            lines.append(f"{match.group(1).strip()} {name}")
        elif KEEP_AS_IS.match(line):
            lines.append(line)
    return lines


def git(*arguments):
    return subprocess.run(["git", *arguments], cwd=ROOT, capture_output=True, text=True).stdout.strip()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--note", default="", help="one line: why this run (shown in the report)")
    parser.add_argument("--part", choices=["unseen", "real-screen"], help="only these tests (default: all, on the real screen)")
    args = parser.parse_args()
    if args.part:
        args.note = f"{args.note} (part: {args.part})".strip()

    started = datetime.now()
    commit = git("rev-parse", "--short", "HEAD")
    changed = bool(git("status", "--porcelain", "--untracked-files=no"))
    tests = sorted(p.stem for p in (ROOT / "tests").glob("test_*.py")
                   if args.part is None or (p.stem in REAL_SCREEN) == (args.part == "real-screen"))

    sections, summary = [], []
    for test in tests:
        t0 = time.monotonic()
        how = [str(ROOT / "tools" / "hidden_test.py"), test] if args.part == "unseen" else ["-m", f"tests.{test}"]
        run = subprocess.run([sys.executable, *how], cwd=ROOT,
                             capture_output=True, text=True, encoding="utf-8", errors="replace",
                             env={**os.environ, "PYTHONFAULTHANDLER": "1"})     # a crash says where it was
        if args.part == "unseen":                   # (its output is in a file)
            run.stdout = (ROOT / "scratch" / f"hidden-{test}.txt").read_text(encoding="utf-8", errors="replace")
        seconds = time.monotonic() - t0
        lines = safe_lines(run.stdout + "\n" + run.stderr)
        oks = sum(line.startswith("OK ") for line in lines)
        fails = sum(line.startswith("FAIL ") for line in lines)
        passed = run.returncode == 0
        if not lines:
            lines = ["(stopped before any check - see the test's own message when you run it)"]
        if not passed:
            lines.append(f"(exit code {run.returncode}: " + {1: "a check failed or the test stopped", 2: "skipped itself"}.get(
                run.returncode, "the test's program crashed") + ")")
            with (ROOT / "scratch" / "failed-tests.txt").open("a", encoding="utf-8") as f:   # stays on this PC
                f.write(f"=== {started:%Y-%m-%d %H:%M} {test}, exit code {run.returncode}\n{run.stdout}\n{run.stderr}\n")
        summary.append((test, passed, oks, fails))
        print(f"{'PASS' if passed else 'FAIL'} {test}  ({oks} OK, {fails} FAIL, {seconds:.0f} s)", flush=True)
        sections.append(f"### {test} - {'PASS' if passed else 'FAIL'} ({seconds:.0f} s)\n\n```\n"
                        + "\n".join(lines) + "\n```\n")

    all_passed = all(passed for _, passed, _, _ in summary)
    stamp = started.strftime("%Y-%m-%d_%H%M")
    report = RESULTS / f"{stamp}.md"
    if report.exists():                             # (two runs in the same minute: keep both)
        report = RESULTS / f"{started:%Y-%m-%d_%H%M%S}.md"
    head = [
        f"# Test run {started:%Y-%m-%d %H:%M} - {'ALL PASSED' if all_passed else 'SOME FAILED'}",
        "",
        f"- Note: {args.note or '-'}",
        f"- Commit: `{commit}`" + (" plus changes not committed yet (they are in the next commit)" if changed else ""),
        f"- Windows {".".join(map(str, sys.getwindowsversion()[:3]))}, Python {platform.python_version()}",
        "- Only check names and OK/FAIL are kept here; details are left out because they can",
        "  contain window titles (see tools/run_all_tests.py).",
        "",
        "| Test | Result | OK | FAIL |",
        "|---|---|---|---|",
        *[f"| {t} | {'PASS' if p else '**FAIL**'} | {o} | {f} |" for t, p, o, f in summary],
        "",
    ]
    RESULTS.mkdir(parents=True, exist_ok=True)
    report.write_text("\n".join(head) + "\n" + "\n".join(sections), encoding="utf-8")

    index = RESULTS / "README.md"
    if not index.exists():
        index.write_text("# Test runs\n\nEvery full test run, newest last. Made with "
                         "`tools/run_all_tests.py`.\n\n", encoding="utf-8")
    passed_count = sum(p for _, p, _, _ in summary)
    with index.open("a", encoding="utf-8") as f:
        f.write(f"- [{started:%Y-%m-%d %H:%M}]({report.name}) - {passed_count}/{len(summary)} tests passed"
                + (f" - {args.note}" if args.note else "") + "\n")
    print(f"report: {report.relative_to(ROOT)}")
    return 0 if all_passed else 1


if __name__ == "__main__":
    sys.exit(main())
