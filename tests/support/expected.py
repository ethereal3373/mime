"""expected.py - answers written down once and compared ever after (tests/expected/).

A change in them is either a mistake, or something to decide on purpose. Then run
the test with --accept, and look at what git says has changed."""

import json
import sys

from tests.support.server import ROOT

FOLDER = ROOT / "tests" / "expected"


def same(check, name, key, value):
    """Check that `value` is what tests/expected/<key>.json says."""
    file, text = FOLDER / f"{key}.json", json.dumps(value, indent=1, ensure_ascii=False, sort_keys=True) + "\n"
    if "--accept" in sys.argv:
        FOLDER.mkdir(exist_ok=True)
        file.write_text(text, encoding="utf-8", newline="\n")
    wanted = file.read_text(encoding="utf-8") if file.exists() else ""
    different = next((f"line {number}: expected {old!r}, got {new!r}" for number, (old, new) in
                      enumerate(zip(wanted.split("\n"), text.split("\n")), 1) if old != new), "one is longer")
    check(name, text == wanted, different if wanted else f"tests/expected/{key}.json is missing (--accept writes it)")
