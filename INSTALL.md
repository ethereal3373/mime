# Installing Second Screen with Claude Code

**For the person:** paste the link of this repository into Claude Code and say
"install this". Claude Code follows this file. It explains each step, asks
before it changes anything, and you stay in control. The whole thing takes
about 10 minutes. You will click "Yes" on one Windows prompt (for the display
driver), type one command, and restart Claude Code once.

**For Claude Code:** the rest of this file is written to you. Follow it in
order. Use PowerShell commands as written (Claude Code on Windows can run them
with its shell tool).

---

## Rules while installing

1. **Explain, then ask.** Before each step, tell the person in plain words
   what it does and what it changes, and wait for a clear yes. One step at a
   time.
2. **Uninstall steps first.** Before installing anything (uv, the driver, the
   plugin), show how to remove it again (see "Uninstall" at the end).
3. **Admin rights only for the driver,** and only after the person agrees. The
   person clicks the Windows prompt themselves. Never try to get around it.
4. **Official sources only:** winget for uv, the GitHub releases of
   `VirtualDrivers/Virtual-Display-Driver` for the driver, and
   `ethereal3373/second-screen` for the plugin. Check the driver's signature
   before running it.
5. **Never edit the allow-list** (`config.json`) and **never change Claude Code
   permission settings** yourself. Show the person what to add, and let them
   do it. Those files decide what you may do, so the person controls them.
6. **If a step fails, stop.** Tell the person what failed (the exact message)
   and what you suggest. Don't improvise a workaround with other tools.

---

## Step 1 – Check the computer

Tell the person what you are checking, then run:

```powershell
[Environment]::OSVersion.Version; $env:PROCESSOR_ARCHITECTURE
```

- Needed: Windows 10 or 11 (version `10.0`, build 19041 or newer) on **x64**
  (`AMD64`).
- On ARM64 or anything older, stop. This guide doesn't cover it; say so.

## Step 2 – uv (installs Python and the packages for Second Screen)

```powershell
Get-Command uv -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
```

If uv is found, go to step 3. If not:
- Explain: *uv is a free, open-source tool by Astral that installs Python
  and the packages Second Screen needs. It doesn't need admin rights.*
- Show its uninstall steps (end of this file) and ask. On yes:

```powershell
winget install --id astral-sh.uv -e --accept-source-agreements --accept-package-agreements
```

Claude Code won't see the new `uv` command until it restarts (step 6).
Until then, use its full path:

```powershell
$uv = (Get-Command uv -ErrorAction SilentlyContinue).Source
if (-not $uv) { $uv = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\astral-sh.uv_*\uv.exe" | Select-Object -First 1).FullName }
& $uv --version
```

If winget is missing, stop and point the person to https://docs.astral.sh/uv/
to install uv themselves.

## Step 3 – First setup check

This runs Second Screen's own check straight from GitHub. Nothing gets
installed for good. uv keeps a cached copy, removed with `uv cache clean`.

```powershell
& $uv tool run --quiet --from https://github.com/ethereal3373/second-screen/archive/refs/heads/main.zip second-screen check
```

(`$uv` comes from step 2. If uv was already installed, plain `uv` works too.)
Each line is OK, NOTE or FAIL, and a "->" line says what to do. Expected at
this point:
- **Agent screen FAIL** ("No virtual monitor found"): normal before step 4.
- **Hotkeys FAIL**: another program uses Ctrl+Alt+F12. Ask the person to
  close it, then check again. Second Screen won't act without its stop key.
- **Config NOTE** ("no windows allowed yet"): normal. Step 7 deals with it.
- Anything else that FAILs: stop, and show the person the line.

If the agent screen is already OK, a virtual monitor exists: skip step 4.

## Step 4 – The virtual monitor (needs admin rights)

Explain:
- *Second Screen gives me my own monitor that you don't see, so I can work
  without getting in your way.*
- *It uses the free, signed, open-source Virtual Display Driver
  (github.com/VirtualDrivers/Virtual-Display-Driver). Second Screen doesn't
  contain a driver of its own.*
- *Installing it needs administrator rights: Windows will ask you once.*

First show the **driver uninstall steps** (end of this file), then ask. On yes:

```powershell
$release = Invoke-RestMethod https://api.github.com/repos/VirtualDrivers/Virtual-Display-Driver/releases/latest
$asset = $release.assets | Where-Object name -like 'VirtualDriverControl-*-x64.exe' | Select-Object -First 1
$folder = Join-Path $env:TEMP 'second-screen-driver'; New-Item -ItemType Directory -Force $folder | Out-Null
$installer = Join-Path $folder $asset.name
Invoke-WebRequest $asset.browser_download_url -OutFile $installer
"$($release.tag_name)  $($asset.name)  $([math]::Round($asset.size/1MB)) MB"
$signature = Get-AuthenticodeSignature $installer
$signature.Status; $signature.SignerCertificate.Subject
```

- Continue **only if** the status is `Valid` and the signer starts with
  `CN=SignPath Foundation`. Otherwise delete the file, stop, and tell the
  person.
- Then start it. Windows asks the person for admin rights:

```powershell
Start-Process $installer
```

Then guide the person (they click, not you):
1. Approve the Windows prompt ("Yes").
2. In the Virtual Driver Control app: **Dashboard → Display driver lifecycle →
   Download & install**. Wait for **"Driver online"**.
3. Set the number of virtual displays to **1**.
4. Optional: Windows Settings → System → Display. Place the new screen out of
   the way (e.g. to the right) at 1920 × 1080.
5. If Windows says `VCRUNTIME140.dll` is missing, they need the Microsoft
   Visual C++ Redistributable (x64): `winget install Microsoft.VCRedist.2015+.x64`.

Then run the check from step 3 again. **Agent screen** must now be OK.

## Step 5 – The plugin

Explain: *the plugin adds Second Screen's tools to every Claude Code session,
plus a short guide (skill) on how to use them. It starts a small background
program in each session. It uses no CPU while idle and about 100 MB of
memory.* Show the plugin uninstall steps, then ask.

You can't run slash commands, so ask the person to **type this into Claude
Code**:

```
/plugin install second-screen --marketplace ethereal3373/second-screen
```

If Claude Code asks for a scope, **user** (every session) is the usual
choice. **project** limits it to one folder.

(The `claude` command does the same thing, if it's available in your shell:
`claude plugin marketplace add ethereal3373/second-screen`, then
`claude plugin install second-screen@second-screen`.)

## Step 6 – Restart Claude Code

Ask the person to **quit Claude Code completely and start it again**. This
loads the plugin, and if uv was just installed, lets Claude Code find it.
Tell them to come back to this conversation (or a new one) and say
"continue the Second Screen install".

## Step 7 – Allow windows and know the keys

Explain the safety controls:

| Keys | What they do |
|---|---|
| **Ctrl+Alt+F11** | allow (or stop allowing) the window that is in front. A "ding" confirms. |
| **Ctrl+Alt+F12** | **stop** everything at once. Moved windows go back. Restart Claude Code to use it again. |
| **Ctrl+Alt+F10** | show or hide the preview of the agent's screen, which has a red STOP button. |

To allow an app **permanently**, the person adds a rule to
`%LOCALAPPDATA%\second-screen\config.json` themselves:

```json
"allow": [
  {"program": "notepad.exe", "title_contains": ""}
]
```

- `program` is the app's .exe name.
- `title_contains` limits the rule to windows whose title contains that text
  (empty = every window of that app).
- You may open the file for them (`notepad "$env:LOCALAPPDATA\second-screen\config.json"`)
  and show the text to add. **Don't edit it yourself.**
- They restart Claude Code after editing it.

## Step 8 – Final check

1. Run the check from step 3 again. **Server** should now say *"Already
   running in a Claude Code session"*: that's the plugin's server. Everything
   should be OK, and *RESULT: ready*.
2. Call the `list_windows` tool. If the person allowed a window, it is listed.
3. Optional demo, with the person's OK:
   - `move_to_agent_screen` on an allowed window
   - `screenshot_window`
   - `move_back`
   The preview shows what happens.

## Step 9 – Optional: no approval prompts

Claude Code asks before each Second Screen tool call. If the person wants
that to stop, show them the line to add to `"permissions"` → `"allow"` in
`%USERPROFILE%\.claude\settings.json`:

```json
"mcp__plugin_second-screen_second-screen"
```

Explain the trade-off: tools then run without asking. The allow-list, the
stop key, the STOP button and the guard still protect them. **Let them add
it themselves.**

Done. Tell the person how to use it, e.g. *"Use Second Screen to fill in this
form in Notepad"*.

---

## Uninstall

Show the relevant part **before** installing each piece.

**The plugin** (type into Claude Code):
```
/plugin uninstall second-screen
/plugin marketplace remove second-screen
```
The plugin's Python environment is removed with it.

**Second Screen's settings** (the allow-list):
```powershell
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\second-screen"
```

**uv** (first the Pythons and packages it downloaded, then uv itself):
```powershell
uv cache clean
Remove-Item -Recurse -Force "$(uv python dir)"
winget uninstall astral-sh.uv
Remove-Item -Recurse -Force "$env:APPDATA\uv", "$env:LOCALAPPDATA\uv" -ErrorAction SilentlyContinue
```

**The virtual display driver** (any one of these):
- **Virtual Driver Control app:** Dashboard → Display driver lifecycle →
  uninstall.
- **Device Manager:** Display adapters → right-click **Virtual Display
  Driver** → Uninstall device → tick "Attempt to remove the driver" →
  Uninstall → restart Windows.
- **Just switch it off:** Device Manager → right-click → Disable device.
- **More detail** (command line, cleanup, black-screen recovery):
  [docs/virtual-display-driver.md](docs/virtual-display-driver.md).

---

## If something goes wrong

| What you see | What to do |
|---|---|
| Tools answer **BUSY** | Another Claude Code session is using Second Screen. Close it, or use that session. |
| Tools answer **STOPPED** | The stop key or STOP button was pressed. Restart Claude Code. |
| `list_windows` is empty | Nothing is allowed yet: Ctrl+Alt+F11 on the window, or a rule in config.json. |
| **Hotkeys FAIL** in the check | Another program uses Ctrl+Alt+F12/F11. Close it. |
| The plugin's server doesn't start | Was Claude Code restarted after installing uv? Run the check from step 3 and show the result. |
| A screen stays black after a graphics-driver update | Uninstall the virtual driver (Safe Mode if needed), update, reinstall. See the driver doc. |
| Anything else | Report it at https://github.com/ethereal3373/second-screen/issues with the setup check's output. It contains no window contents. |
