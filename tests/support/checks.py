"""checks.py - the frame every test file uses: count and print what was checked."""

import sys

from tests.support import server


class Checks:
    def __init__(self):
        self.results = []

    def __call__(self, name, ok, detail=""):
        """One check. `detail` is printed only if it failed."""
        self.results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:900]}"), flush=True)

    def finish(self):
        """The exit code: 0 only if something was checked and all of it was right."""
        print(f"\n{sum(self.results)} of {len(self.results)} checks passed")
        return 0 if self.results and all(self.results) else 1


def run(test):
    """Run a test file's `test(check)`. It needs a built mime.exe and no other Mime."""
    check = Checks()
    if not server.RUST_EXE.exists():
        check("mime.exe is built (cargo build --release in rust/)", False)
    elif server.server_running():
        check("no other Mime is running (close Claude Code first)", False)
    else:
        test(check)
    sys.exit(check.finish())
