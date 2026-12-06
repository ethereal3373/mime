"""
browser_cdp_test.py - can the Chrome DevTools Protocol (CDP) operate the
test browser in the background?

CDP is Chrome's own remote-control channel (developer tools such as
Playwright use it). Commands like "press the mouse at x,y" or "insert this
text" are delivered INSIDE Chrome, to the page, so no Windows input and no
window activation should be needed. Every command runs inside the Guard.

SAFETY:
  - Only the SEPARATE test Chrome (own empty profile in scratch\\chrome-profile)
    is started with CDP switched on. Your own Chrome is never touched.
  - CDP listens on 127.0.0.1 (this PC only) on a random port that Chrome
    picks itself and writes into the test profile folder.
  - Only the page whose title starts with "SST|" is controlled.
  - Screenshots stay in memory and are never saved.

Run:  .venv\\Scripts\\python.exe spike\\browser_cdp_test.py
(It closes an old test browser, starts a new one with CDP, runs the tests.)
"""

import base64
import itertools
import json
import subprocess
import sys
import time
import urllib.request

from websockets.sync.client import connect

from guard import Guard, user32
import browser_test as bt   # reuse window finding, page_state, constants

WM_CLOSE = 0x0010
SW_MINIMIZE = 6


# --- Starting / stopping the test browser ---------------------------------------
def close_old_test_browser():
    """Close the test Chrome cleanly. Closing it from outside (WM_CLOSE) made
    Chrome think it had crashed, and its "Restore pages?" popup then jumped
    to the front on the next start - so prefer CDP's Browser.close."""
    port_file = bt.PROFILE / "DevToolsActivePort"
    if bt.find_test_windows() and port_file.exists():
        try:
            port = int(port_file.read_text().split()[0])
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/version", timeout=3) as reply:
                browser_url = json.load(reply)["webSocketDebuggerUrl"]
            with connect(browser_url) as socket:
                socket.send(json.dumps({"id": 1, "method": "Browser.close"}))
        except Exception:
            pass   # fall back to WM_CLOSE below
        for _ in range(50):
            if not bt.find_test_windows():
                break
            time.sleep(0.1)
    for hwnd in bt.find_test_windows():
        user32.PostMessageW(hwnd, WM_CLOSE, 0, 0)   # our own test window only
    for _ in range(50):
        if not bt.find_test_windows():
            break
        time.sleep(0.1)
    time.sleep(2.0)   # let the old Chrome process finish exiting


def launch_with_cdp():
    """Start the test Chrome minimized/without activating, with CDP on a random port."""
    port_file = bt.PROFILE / "DevToolsActivePort"
    if port_file.exists():
        port_file.unlink()
    bt.PROFILE.mkdir(parents=True, exist_ok=True)
    startup = subprocess.STARTUPINFO()
    startup.dwFlags = subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = bt.SW_SHOWMINNOACTIVE
    command = [str(bt.CHROME), f"--user-data-dir={bt.PROFILE}", "--no-first-run",
               "--no-default-browser-check", "--hide-crash-restore-bubble",
               "--remote-debugging-address=127.0.0.1",
               "--remote-debugging-port=0", "--new-window", bt.PAGE.as_uri()]
    with Guard("start test Chrome with CDP") as guard:
        subprocess.Popen(command, startupinfo=startup)
        for _ in range(100):
            if bt.find_test_windows() and port_file.exists():
                break
            time.sleep(0.1)
        time.sleep(1.0)
    print(guard.report())
    hwnd = bt.find_test_windows()[0]
    if user32.IsIconic(hwnd):
        with Guard("show it without activating", target_hwnd=hwnd) as guard:
            user32.ShowWindow(hwnd, bt.SW_SHOWNOACTIVATE)
            time.sleep(1.0)
        print(guard.report())
    port = int(port_file.read_text().split()[0])
    return hwnd, port


def push_to_background(hwnd):
    """If OUR test window ended up in front: minimize it (Windows then
    activates the window behind it) and show it again without activating."""
    if user32.GetForegroundWindow() == hwnd:
        user32.ShowWindow(hwnd, SW_MINIMIZE)
        time.sleep(0.5)
        user32.ShowWindow(hwnd, bt.SW_SHOWNOACTIVATE)
        time.sleep(0.5)


# --- A tiny CDP client --------------------------------------------------------------
class CDP:
    """Send CDP commands to one page and wait for their answers."""

    def __init__(self, port):
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list", timeout=5) as reply:
            targets = json.load(reply)
        pages = [t for t in targets if t.get("type") == "page" and t.get("title", "").startswith("SST|")]
        if len(pages) != 1:
            raise SystemExit(f"STOP: expected one SST test page over CDP, found {len(pages)}.")
        self.url = pages[0]["webSocketDebuggerUrl"]
        self.socket = None
        self.ids = itertools.count(1)

    # "with CDP(port) as cdp:" opens the connection and always closes it again.
    def __enter__(self):
        self.socket = connect(self.url, max_size=None).__enter__()
        # A covered Chrome window counts as "hidden", and Chrome then holds
        # back wheel scrolling. Focus emulation makes the page act as if it
        # were in front - inside Chrome only, the real window stays behind.
        self.call("Emulation.setFocusEmulationEnabled", enabled=True)
        return self

    def __exit__(self, *error):
        self.socket.close()
        return False

    def call(self, method, **params):
        message_id = next(self.ids)
        self.socket.send(json.dumps({"id": message_id, "method": method, "params": params}))
        while True:
            reply = json.loads(self.socket.recv(timeout=10))
            if reply.get("id") == message_id:
                if "error" in reply:
                    raise RuntimeError(f"{method}: {reply['error']}")
                return reply.get("result", {})

    def js(self, expression):
        result = self.call("Runtime.evaluate", expression=expression, returnByValue=True)
        return result.get("result", {}).get("value")

    def center(self, element_id):
        """Centre of a page element, in page (CSS pixel) coordinates."""
        box = self.js(f"(() => {{ const r = document.getElementById('{element_id}')"
                      ".getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()")
        return box[0], box[1]

    def mouse(self, kind, x, y, **extra):
        self.call("Input.dispatchMouseEvent", type=kind, x=x, y=y, **extra)

    def click(self, x, y):
        self.mouse("mousePressed", x, y, button="left", clickCount=1, buttons=1)
        self.mouse("mouseReleased", x, y, button="left", clickCount=1, buttons=0)


def state(cdp):
    """Read the page's state straight from the page (not from the title)."""
    return cdp.js("({clicks: state.clicks, canvas: state.canvas, text: text.value,"
                  " slider: Number(slider.value), scroll: Math.round(scrollY)})")


# --- The tests ---------------------------------------------------------------------------
def test_read(cdp):
    s = state(cdp)
    return s is not None, f"Runtime.evaluate read {s}"


def test_capture(cdp):
    data = cdp.call("Page.captureScreenshot", format="png")["data"]
    size = len(base64.b64decode(data))     # kept in memory only, never saved
    return size > 5000, f"Page.captureScreenshot: {size} bytes PNG in memory"


def test_click_button(cdp):
    before = state(cdp)["clicks"]
    cdp.click(*cdp.center("button"))
    time.sleep(0.3)
    after = state(cdp)["clicks"]
    return after == before + 1, f"Input.dispatchMouseEvent click: clicks {before} -> {after}"


def test_type_insert_text(cdp):
    cdp.js("text.value = ''; text.dispatchEvent(new Event('input'))")
    cdp.click(*cdp.center("text"))            # put the page's cursor in the text box
    cdp.call("Input.insertText", text="hello àè €")
    time.sleep(0.3)
    value = state(cdp)["text"]
    return value == "hello àè €", f"click + Input.insertText -> {value!r}"


def test_type_keys(cdp):
    for ch in " ok":
        cdp.call("Input.dispatchKeyEvent", type="keyDown", text=ch, key=ch)
        cdp.call("Input.dispatchKeyEvent", type="keyUp", key=ch)
    time.sleep(0.3)
    value = state(cdp)["text"]
    return value.endswith(" ok"), f"Input.dispatchKeyEvent keys -> {value!r}"


def test_scroll(cdp):
    # Works only with focus emulation on (see CDP.__enter__): without it the
    # covered page is "hidden" and the wheel command never finishes.
    x, y = 300, 300
    cdp.mouse("mouseWheel", x, y, deltaX=0, deltaY=1500)
    time.sleep(0.8)
    down = state(cdp)["scroll"]
    cdp.mouse("mouseWheel", x, y, deltaX=0, deltaY=-5000)
    time.sleep(0.8)
    up = state(cdp)["scroll"]
    return down > 300 and up == 0, f"mouseWheel: down -> scrollY={down}, up -> scrollY={up}"


def test_click_canvas(cdp):
    before = state(cdp)["canvas"]
    cdp.click(*cdp.center("canvas"))
    time.sleep(0.3)
    after = state(cdp)["canvas"]
    return after == before + 1, f"click on canvas: canvas {before} -> {after}"


def test_drag_slider(cdp):
    box = cdp.js("(() => { const r = slider.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })()")
    x0, y0, width, height = box
    start_x, y = x0 + width / 2, y0 + height / 2
    end_x = x0 + 2
    cdp.mouse("mousePressed", start_x, y, button="left", clickCount=1, buttons=1)
    for i in range(1, 9):
        cdp.mouse("mouseMoved", start_x + (end_x - start_x) * i / 8, y, button="left", buttons=1)
    cdp.mouse("mouseReleased", end_x, y, button="left", clickCount=1, buttons=0)
    time.sleep(0.3)
    value = state(cdp)["slider"]
    return value < 10, f"pressed / moved / released drag -> slider={value}"


TESTS = [
    ("read page", test_read),
    ("capture image", test_capture),
    ("click button", test_click_button),
    ("type (insertText)", test_type_insert_text),
    ("type (key events)", test_type_keys),
    ("scroll down/up", test_scroll),
    ("click canvas", test_click_canvas),
    ("drag slider", test_drag_slider),
]


def main():
    close_old_test_browser()
    hwnd, port = launch_with_cdp()
    push_to_background(hwnd)
    target = bt.BrowserTarget(hwnd)
    with CDP(port) as cdp:
        print(f"Connected to the test page over CDP (port {port}, this PC only).")
        time.sleep(2)
        rows = run_tests(cdp, target, hwnd)

    print()
    print(f"{'action':<20} {'worked':<7} {'guard':<40} note")
    print("-" * 120)
    for name, worked, verdict, note in rows:
        print(f"{name:<20} {worked:<7} {verdict:<40} {note}")


def run_tests(cdp, target, hwnd):
    rows = []
    for name, test in TESTS:
        target.check_still_ours()
        push_to_background(hwnd)   # only matters if a previous test failed
        try:
            with Guard(name, target_hwnd=hwnd) as guard:
                worked, note = test(cdp)
        except Exception as error:
            rows.append((name, "ERROR", "-", f"{type(error).__name__}: {error}"))
            continue
        rows.append((name, "yes" if worked else "NO",
                     "PASS" if guard.passed else "FAIL: " + "; ".join(guard.problems), note))
    return rows


if __name__ == "__main__":
    sys.exit(main())
