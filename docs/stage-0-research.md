# Stage 0 – Research: what already exists?

Date: 2026-12-05. Research only: nothing was installed or run on this PC.
Everything below comes from reading each project's own docs and source listing (links at the end).

## Your PC (checked, because it changes the options)

| Item | Value | Why it matters |
|---|---|---|
| Windows | 11 **Home**, Insider build 26300 (26H2) | Home has no Windows Sandbox and cannot host Remote Desktop, so "run the agent in a VM / RDP session" options are mostly closed. |
| Monitors | 2 real ones: iiyama PL2792QN 2560×1440 + HP OMEN 25 1920×1080 | You already have a second screen. We could test Stages 1–3 on it before installing any driver. |
| GPU | NVIDIA RTX 3060 | The Virtual Display Driver must be uninstalled before big GPU driver updates (see below). |
| Virtual display driver | none installed | Stage 3 will need your OK and admin rights. |
| Tools | Git 2.56, GitHub CLI (logged in), Python 3.15 | Enough to start. |

## Checking the "facts to design around"

| Fact in your brief | Verdict | Evidence |
|---|---|---|
| One cursor and one keyboard focus per desktop; a virtual monitor doesn't change that | **Confirmed** | cua says `SendInput` "touches the system input queue and may require a foreground swap". |
| Independent work needs UI Automation first, PostMessage second | **Confirmed** | cua's Windows default is "UIA and `PostMessage`". AgentMouse uses window messages plus UIA. |
| Chromium coordinate clicks, some drags and canvas fail in the background | **Confirmed** | cua lists "Chromium coordinate clicks … WPF drags" as needing the real input queue. AgentMouse found Chromium calls `SetForegroundWindow` on mouse presses. |
| Minimized windows cannot be captured | **Confirmed** | cua: "Minimized windows have no pixels". AgentMouse: hidden/minimized windows "cannot be captured or clicked". |
| *New:* apps running as Administrator can't be controlled | **Added** | Windows blocks a normal process from sending input to an elevated one (cua docs). |

## The candidates

### 1. trycua/cua – "Cua Driver" (MIT, ~34k stars, updated today)

**What it already solves:** almost exactly our Stages 1–2.
- Background-first input on Windows: UIA patterns, then `PostMessage`, plus an MSAA path for older apps.
- Window capture: `PrintWindow` first, then Windows.Graphics.Capture, then a marked screen grab.
- Its own agent cursor drawn in a click-through overlay, hidden from screenshots.
- An MCP server for Claude Code (`claude mcp add … cua-driver mcp`), with about 70 tools.
- A "deny by default" permission file listing which **programs** the agent may touch.
- No admin rights needed to install.

**Where it fails our rules:**
- It **does** have a real-input path (`delivery_mode: "foreground"` briefly brings the window to front and uses `SendInput`). The agent has to ask for it on each call, so it is opt-in, not automatic. A policy file can probably lock it to `background` only, but the docs only show this for macOS. We'd have to test it on Windows.
- The allow-list works per **program**, not per **window**.
- It has no stop **hotkey**, only `cua-driver stop` / `revoke` commands.
- It has **no virtual monitor on Windows** (`agent_display` is macOS-only) and no preview window, so our Stages 3–4 aren't covered.
- Idle CPU and memory use aren't documented.
- It's very large: about 60 MB of Rust plus TypeScript and Python. You can't learn from it step by step.
- You install it by piping a remote script into PowerShell (`irm … | iex`). We'd read the script first.

### 2. Mint-hfut/AgentMouse (Apache-2.0, 3 stars, one developer, beta)

**What it already solves:**
- Background mouse input and capture of covered windows.
- An invisible "agent pointer" and a small status window with a **Stop button**.
- Every click must name its target window plus a fresh screenshot token, otherwise it is rejected.
- It records "receipts" proving that the foreground window, focus and real pointer didn't change. That is very close to the automated check you asked for.

**Where it fails:**
- **No background keyboard typing.** The docs say "independent keyboard input … remain outside the verified scope". Our "Done" goal (fill in and save a text file) needs exactly that.
- Webpages go through a Chrome extension that uses the debugger API, not normal window messages.
- It needs Node.js 18+ and .NET. The binaries are **unsigned** (signing is still pending) and the controller UI is in Chinese.
- Early-stage software: the author's own log records a real failure where a click brought WeChat to the front.
- No virtual monitor.

### 3. Anthropic's official computer use (Claude desktop app)

- On Windows the Claude desktop app has computer use, but the **background mode is macOS 15+ only**. Official docs: "On macOS 15 or later, computer use can also run in the background." On Windows it takes over the screen.
- Computer use in the CLI version of Claude Code: "not available on Linux or Windows".
- Closed source, no virtual display, no separate desktop.
- **Verdict:** it doesn't solve our problem on Windows today.

### 4. Two more worth knowing about

- **Windows "Agent Workspace"** (Microsoft, experimental). Each agent runs in a **separate Windows session under its own account**. That really solves the "one cursor" problem, because a separate session gets its own input.
  - It is off by default, needs admin to turn on, and the docs we found describe it as a **private Insider preview** made for Copilot.
  - We found **no evidence that Claude Code or any outside agent can use it yet**, and its status in Dec 2026 is unclear.
  - Worth checking again later; we can't build on it now.
- **microsoft/UFO² "Picture-in-Picture desktop"** (MIT). The design runs the agent in a nested Remote Desktop session.
  - It is still marked "coming soon / in development".
  - From general knowledge, not checked in UFO's docs: Windows Home can't host a Remote Desktop session.
  - UFO also uses its own LLM, so it breaks the "no AI inside the tool" rule.
- **CursorTouch/Windows-MCP** (MIT, ~12.5k stars). Popular, but it clicks and switches apps with **real input** in the foreground, which our hard rules forbid. Its window/control listing ideas are still useful.

### 5. Virtual Display Driver (MIT) – for Stage 3

- **License:** MIT. **Signed:** yes, through SignPath Foundation. **Latest release:** 26.12.3 (3 Dec 2026).
- **Install:** needs **administrator** rights. You use the "Virtual Driver Control" app or the driver-only ZIP plus Device Manager.
- **Warnings from its README:**
  - Uninstall it before a major GPU or chipset driver update.
  - If a physical monitor stays black after an update: boot into Safe Mode, remove it under Device Manager → Display adapters, then restart.
- We'll write out the full uninstall steps for you *before* Stage 3, as agreed.

## Summary table

| Need | cua Driver | AgentMouse | Anthropic (Windows) | Windows Agent Workspace |
|---|---|---|---|---|
| Background click | ✅ (UIA/PostMessage) | ✅ | ❌ takes over screen | ✅ separate session |
| Background typing | ✅ | ❌ | ❌ | ✅ |
| Never falls back to real input | ⚠️ opt-in per call; maybe lockable | ✅ (refuses) | ❌ | ✅ |
| Per-window allow-list | ⚠️ per program | ✅ per action | ⚠️ per app | ⚠️ per app/folder |
| Stop hotkey | ❌ (stop command) | ⚠️ button, no hotkey | ✅ Esc | ? |
| Virtual monitor / preview | ❌ on Windows | ❌ | ❌ | ? |
| Works with Claude Code | ✅ MCP | ✅ MCP | built in | ❌ not found |
| Works on Windows 11 Home | ✅ | ✅ | ✅ | ? |
| License | MIT | Apache-2.0 | proprietary | proprietary (part of Windows) |
| Small enough to learn from | ❌ | ⚠️ | – | – |

## Recommendation: **build a small tool of our own, borrowing ideas from cua and AgentMouse**

Why:
1. **None of them meets all the hard rules.** cua is closest, but it allows real input, has no per-window allow-list, and has no virtual monitor or preview on Windows. AgentMouse can't type in the background, and that is the core of our "Done" test.
2. **Stages 3–4 (virtual monitor, preview, crash-restore) exist nowhere.** We'd write them anyway, and they are easier to build into a small tool we fully understand.
3. **You're learning.** A few hundred lines of commented Python teach you more than a huge Rust codebase.
4. **The licenses allow it.** MIT and Apache-2.0 let us copy *ideas* freely. If we ever copy actual code, we keep their license notice.

Proposed toolset (to be confirmed in Stage 1):
- Python
- UI Automation through `comtypes`/`pywinauto`, using only methods that send no real input
- Win32 `PostMessage` through `pywin32`/`ctypes`
- `PrintWindow` / Windows.Graphics.Capture for screenshots
- the official MCP Python SDK

**Alternatives you could pick instead:**
- **"Just use cua":** install cua-driver, lock it to background-only with a policy file, and only build Stages 3–4 around it. This is faster, but we depend on a big project that changes daily, and we'd have to prove the lock really works on Windows.
- **"Extend AgentMouse":** add background keyboard typing to it. Not recommended: it's very small/young, mixes Node, C# and C, and its main UI is in Chinese.

**Optional for Stage 1:** we could also install cua-driver (no admin needed) and run the same Notepad/Explorer/browser test on it as a comparison. That needs your OK, because it runs a remote install script.

## Not verified yet

- Whether a cua policy file can block its `foreground` mode on Windows.
- Whether Windows Agent Workspace is available on your build, and whether outside agents can use it.
- Idle CPU and memory use of cua-driver and AgentMouse (neither documents it).

## Sources

- cua Windows write-up: https://cua.ai/blog/inside-windows-computer-use
- cua driver docs: https://cua.ai/docs/cua-driver (platform-support, permissions, reference, quickstart pages)
- cua repo: https://github.com/trycua/cua
- AgentMouse: https://github.com/Mint-hfut/AgentMouse (README, docs/compatibility.md)
- Claude desktop computer use: https://code.claude.com/docs/en/desktop.md
- Claude Code CLI computer use: https://code.claude.com/docs/en/computer-use.md
- Claude support article: https://support.claude.com/en/articles/14128542
- Windows agentic features: https://support.microsoft.com/en-us/windows/ai/ai-features/experimental-agentic-features
- Petri on Agent Workspace: https://petri.com/windows-11-agentic-computing-workspaces/
- UFO: https://github.com/microsoft/UFO and https://microsoft.github.io/UFO/ufo2/overview/
- Windows-MCP: https://github.com/CursorTouch/Windows-MCP
- Virtual Display Driver: https://github.com/VirtualDrivers/Virtual-Display-Driver
