# Installing Mime with Claude Code

**For the person:** paste the link of this repository into Claude Code and say
**"install this"**. Claude Code does the installing itself. You only:

1. **answer one question** at the start (and a second one if a display driver
   is needed)
2. **say which apps** Claude may use (for example "Notepad")
3. **click "Yes"** on a Windows prompt and one button in an installer, *only
   if* a display driver is needed
4. **restart Claude Code once** at the end

It takes about 5 minutes.

---

**For Claude Code:** the rest of this file is written to you.

## How to work

- **Do every step yourself** with your PowerShell tool. Don't send the person
  to menus, settings pages, files or slash commands. Ask them only at the
  moments marked **✋ HAND NEEDED**.
- **At a ✋ moment, show the message given there.** Use the same short
  numbered lines, one action per line, and say what they will see and what to
  reply. Then wait for their answer. Never mix a hand-needed step with
  explanations.
- **Ask once, at the start** (step 1), for permission to install everything.
  Ask again only for the display driver, because it needs admin rights. Don't
  ask before each small step.
- **Keep updates short:** one line per finished step, e.g. "✓ uv installed".
- **You don't need to clone or review the repository:** the commands below
  fetch what they need. If the person asks, you may read the code first.
- **If a step fails:** try the fix listed under it once. If it still fails,
  stop and tell the person in one or two sentences what failed and what you
  suggest.
- **Safety rules:**
  - Write the allow-list **only in step 5**, and only with the apps the person
    named.
  - **Never** change Claude Code permission settings, except adding the
    one protective rule in step 5b (it only takes permissions away).
  - Use **only** the official sources named here.

Run each block in **one** PowerShell call. Variables like `$uv` and `$claude`
don't survive between calls, so every block that needs them finds them again
first.

---

## Step 0 – Look around (no questions, nothing changes)

```powershell
"windows: $([Environment]::OSVersion.Version)  $env:PROCESSOR_ARCHITECTURE"
$uv = (Get-Command uv -ErrorAction SilentlyContinue).Source
if (-not $uv) { $uv = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\astral-sh.uv_*\uv.exe" -ErrorAction SilentlyContinue | Select-Object -First 1).FullName }
"uv: $uv"
$claude = (Get-Command claude -ErrorAction SilentlyContinue).Source
if (-not $claude -and $env:CLAUDE_PID) { $claude = (Get-Process -Id $env:CLAUDE_PID -ErrorAction SilentlyContinue).Path }
if (-not $claude) { $claude = (Get-ChildItem "$env:LOCALAPPDATA\Claude-Data\*\claude-code\*\*\claude.exe" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1).FullName }
"claude: $claude"
"winget: $((Get-Command winget -ErrorAction SilentlyContinue).Source)"
if ($claude) { & $claude plugin list 2>$null | Select-String 'mime' }
```

- **Windows:** you need version 10.0 with build 19041 or newer, on **AMD64**.
  On anything else, stop and say: "Mime needs 64-bit Windows 10
  (2004 or newer) or Windows 11."
- **claude:** this is Claude Code's own program. In the desktop app it is the
  `claude.exe` the session runs in. You use it in step 6. If none is found,
  step 6 has a ✋ fallback.
- **Already installed:** if `mime` already shows in the plugin list,
  this is an update or repair. Run all steps anyway. They are safe to repeat.
- **Installed under the old name:** Mime used to be called Second Screen.
  If `second-screen` shows in the plugin list, step 6 removes it. The
  allow-list moves to the new folder by itself the first time Mime starts.

## Step 1 – One question for everything

✋ **HAND NEEDED.** Ask this, with a yes/no choice if your interface has one:

> I'll set up Mime for you. I will:
> 1. install **uv**, a free tool that installs Python for Mime (no admin rights), *(leave this line out if uv was found)*
> 2. install the **Mime plugin** for Claude Code,
> 3. save the **apps you choose** as the ones I may use,
> 4. add one rule to Claude Code's settings so that **Claude Code can't edit
>    that list later**. Only you can, by hand or with Ctrl+Alt+F11.
>
> Everything can be removed again: the steps are in the "Uninstall" section of
> INSTALL.md, and I can do it for you. If a virtual display driver is also
> needed, I'll ask you separately.
>
> **Shall I go ahead?**

## Step 2 – uv

Skip if step 0 found uv. Otherwise:

```powershell
winget install --id astral-sh.uv -e --accept-source-agreements --accept-package-agreements --disable-interactivity
$uv = (Get-Command uv -ErrorAction SilentlyContinue).Source
if (-not $uv) { $uv = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\astral-sh.uv_*\uv.exe" | Select-Object -First 1).FullName }
& $uv --version
```

(winget checks the download against the checksum in its own catalog.)

**If winget is missing**, use uv's official installer instead. It is also
free and needs no admin rights. Use **this exact version**, and run it only
if its checksum matches the one GitHub publishes for it:

```powershell
$script = Join-Path $env:TEMP 'uv-installer-0.13.13.ps1'
Invoke-WebRequest 'https://github.com/astral-sh/uv/releases/download/0.13.13/uv-installer.ps1' -OutFile $script
if ((Get-FileHash $script -Algorithm SHA256).Hash.ToLower() -ne 'a89861bf9cda96ed5709985990089362eb20ecae9329d707611166d3409c55c1') {
  Remove-Item $script; throw 'The uv installer does not match the expected file. Stopped.'
}
powershell -NoProfile -ExecutionPolicy ByPass -File $script
Remove-Item $script
$uv = "$env:USERPROFILE\.local\bin\uv.exe"; & $uv --version
```

If it stops with "does not match", tell the person and stop. Don't fall back
to another download.

## Step 3 – Setup check

This runs Mime's own check straight from GitHub. Nothing gets
installed for good.

```powershell
$uv = (Get-Command uv -ErrorAction SilentlyContinue).Source
if (-not $uv) { $uv = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\astral-sh.uv_*\uv.exe", "$env:USERPROFILE\.local\bin\uv.exe" -ErrorAction SilentlyContinue | Select-Object -First 1).FullName }
& $uv tool run --quiet --from https://github.com/ethereal3373/mime/archive/refs/tags/v0.8.0.zip mime check
```

Read the lines:
- **Agent screen FAIL:** there is no virtual monitor yet. Go to step 4.
  Otherwise skip step 4.
- **Hotkeys FAIL:** another program uses Ctrl+Alt+F12. Tell the person:
  "Another program uses Ctrl+Alt+F12, which Mime needs as its stop
  key. Please close that program and tell me when it's done."
- **Config NOTE** (no windows allowed): normal. Step 5 deals with it.
- **Any other FAIL:** stop, and show the person that line and its "->" advice.

## Step 4 – The virtual monitor (only if the check said Agent screen FAIL)

✋ **HAND NEEDED.** Ask:

> Mime needs a virtual monitor: a screen that only I use, so I don't
> get in your way. For that I'll install the free, signed, open-source
> **Virtual Display Driver**
> (github.com/VirtualDrivers/Virtual-Display-Driver).
>
> Windows will ask you to allow it (admin rights). To remove it later:
> Device Manager → Display adapters → right-click "Virtual Display Driver" →
> Uninstall device.
>
> **Shall I install it?**

On yes, download **this exact version** and check it twice: its checksum
must match, and its signature must be valid.

```powershell
$tag = '26.12.3'; $name = 'VirtualDriverControl-2.0.1-x64.exe'
$sha256 = '875b905fdc1b4b589f99bf96cdfa31cb3b813e7755738645326cee80e275f1cc'
$folder = Join-Path $env:TEMP 'mime-driver'; New-Item -ItemType Directory -Force $folder | Out-Null
$installer = Join-Path $folder $name
Invoke-WebRequest "https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/$tag/$name" -OutFile $installer
$hashOk = (Get-FileHash $installer -Algorithm SHA256).Hash.ToLower() -eq $sha256
$signature = Get-AuthenticodeSignature $installer
"$tag  $name  checksum ok: $hashOk  signature: $($signature.Status)  $($signature.SignerCertificate.Subject)"
```

- Continue **only if** `checksum ok: True`, the signature is `Valid`, and the
  signer starts with `CN=SignPath Foundation`. Otherwise delete the file,
  stop, and tell the person: "The download doesn't match the expected file,
  so I stopped. Please report this on the Mime GitHub page."
- Then start the installer:

```powershell
Start-Process "$env:TEMP\mime-driver\VirtualDriverControl-2.0.1-x64.exe"
```

*(For maintainers: the version is pinned on purpose, so that a changed or
replaced download is caught. To move to a newer release, update `$tag`,
`$name` and `$sha256`. GitHub shows each file's SHA-256 on the release
page, and the API calls it `digest`.)*

✋ **HAND NEEDED.** Show this:

> A window called **Virtual Driver Control** is opening.
> 1. Windows asks "Do you want to allow this app to make changes?" → click **Yes**.
> 2. In Virtual Driver Control, click **Download & install** (on the Dashboard, under "Display driver lifecycle").
> 3. If Windows asks again → click **Yes**.
> 4. Wait until it says **Driver online**, then close Virtual Driver Control.
>
> I'll notice by myself when the new screen is there. You don't need to reply.

Then **wait for the screen yourself**. This checks every 10 seconds for up to
10 minutes:

```powershell
$uv = (Get-Command uv -ErrorAction SilentlyContinue).Source
if (-not $uv) { $uv = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\astral-sh.uv_*\uv.exe", "$env:USERPROFILE\.local\bin\uv.exe" -ErrorAction SilentlyContinue | Select-Object -First 1).FullName }
$ready = $false
for ($i = 0; $i -lt 60 -and -not $ready; $i++) {
  $report = & $uv tool run --quiet --from https://github.com/ethereal3373/mime/archive/refs/tags/v0.8.0.zip mime check --json | Out-String | ConvertFrom-Json
  $ready = [bool]($report.checks | Where-Object { $_.check -eq 'Agent screen' -and $_.status -eq 'OK' })
  if (-not $ready) { Start-Sleep 10 }
}
"virtual monitor ready: $ready"
```

If after 10 minutes there is still no
virtual monitor, tell the person:

> I don't see the new screen yet. In Virtual Driver Control, does it say
> **Driver online**? If it does, set "Virtual displays" to **1** and tell me.

When it is ready, tell them: "✓ Virtual monitor ready." The person may move
it in Windows Settings → Display, but doesn't have to.

## Step 5 – Which apps may I use?

✋ **HAND NEEDED.** Ask:

> Which apps may I use on my screen? For example: **Notepad** or **Paint**.
> You can change this later.
>
> Good to know: in Chrome, Edge and similar apps I can only look (take
> screenshots), not click or type. Classic Windows apps work best. For your
> safety, some apps can never be allowed: terminals, File Explorer, Task
> Manager, Claude Code itself and password managers, because from there I
> could start any program.

Turn their answer into program names. Common ones:

| App | program | |
|---|---|---|
| Notepad | `notepad.exe` | tested the most |
| Paint | `mspaint.exe` | not tested yet |
| Chrome / Edge | `chrome.exe` / `msedge.exe` | look only |

Store apps such as Calculator or Settings don't work yet: their windows
belong to a helper program (`ApplicationFrameHost.exe`), so a rule with
their own program name never matches. Tell the person if they ask for one.

Others: ask the person to open the app, then run
`Get-Process | Where-Object MainWindowTitle | Select-Object ProcessName, MainWindowTitle`.
`ProcessName` + `.exe` is the program name.

**Never allowed** (Mime ignores such rules and refuses them on
Ctrl+Alt+F11): terminals (`cmd.exe`, `powershell.exe`,
`WindowsTerminal.exe`…), `explorer.exe` (File Explorer, the taskbar and the
desktop), Task Manager, Registry Editor, Control Panel, Settings, `claude.exe`,
editors with a terminal or a Run command (VS Code, Cursor, JetBrains IDEs,
Notepad++), Python, launchers (Start menu search, PowerToys Run, Everything),
remote-help tools (Quick Assist, AnyDesk, TeamViewer), and password managers.
Open/Save dialogs are refused in every app, so the agent can't do "Save as"
or "Open" (Ctrl+S on a file that already has a name works). If
the person asks for one, explain why: from there the agent could start any
program, which would get around Claude Code's own permission prompts. Don't
offer a workaround. In Microsoft Office, the macro editor, the classic
dialogs (Macros, Font, Paragraph, Find and Replace…), Options with the Trust
Center, and Office's sign-in and account pop-ups are refused too, because
macros can start programs and sign-ins belong to the person.

Tell them which programs you will allow ("I'll allow: notepad.exe,
mspaint.exe"), then save them. This is the **only** time you write this file:

```powershell
$apps = @('notepad.exe')          # <- the programs the person named
$cfgPath = "$env:LOCALAPPDATA\mime\config.json"
$cfg = Get-Content $cfgPath -Raw | ConvertFrom-Json
$rules = @($cfg.allow | Where-Object { $_ })
foreach ($app in $apps) { if (-not ($rules | Where-Object { $_.program -eq $app })) { $rules += [pscustomobject]@{ program = $app; title_contains = '' } } }
$cfg.allow = $rules
[IO.File]::WriteAllText($cfgPath, ($cfg | ConvertTo-Json -Depth 5))
(Get-Content $cfgPath -Raw | ConvertFrom-Json).allow
```

(The config file was created by the check in step 3. Write it with
`WriteAllText` as above: Mime can't read a file with a BOM.)

## Step 5b – Protect the allow-list

Add one **deny** rule to Claude Code's user settings. From then on, Claude
Code's own file tools (in any session) refuse to edit anything in Second
Screen's settings folder. The person can still edit it by hand. Keep
everything else in the file as it is:

```powershell
$settingsPath = "$env:USERPROFILE\.claude\settings.json"
$rule = 'Edit(~/AppData/Local/mime/**)'
if (Test-Path $settingsPath) { $s = Get-Content $settingsPath -Raw | ConvertFrom-Json } else { $s = New-Object psobject }
if (-not $s.permissions) { $s | Add-Member -NotePropertyName permissions -NotePropertyValue (New-Object psobject) }
$deny = @($s.permissions.deny | Where-Object { $_ })
if ($deny -notcontains $rule) { $deny += $rule }
$s.permissions | Add-Member -NotePropertyName deny -NotePropertyValue $deny -Force
[IO.File]::WriteAllText($settingsPath, ($s | ConvertTo-Json -Depth 20))
(Get-Content $settingsPath -Raw | ConvertFrom-Json).permissions.deny
```

The last line should list `Edit(~/AppData/Local/mime/**)` (and any
deny rules the person already had). Tell them: "✓ Allow-list protected."

(Tested: this path form is the one Claude Code matches on Windows. A form
starting with `//C:/` does not work.)

## Step 6 – The plugin

```powershell
$uv = (Get-Command uv -ErrorAction SilentlyContinue).Source
if (-not $uv) { $uv = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\astral-sh.uv_*\uv.exe", "$env:USERPROFILE\.local\bin\uv.exe" -ErrorAction SilentlyContinue | Select-Object -First 1).FullName }
$claude = (Get-Command claude -ErrorAction SilentlyContinue).Source
if (-not $claude -and $env:CLAUDE_PID) { $claude = (Get-Process -Id $env:CLAUDE_PID -ErrorAction SilentlyContinue).Path }
if (-not $claude) { $claude = (Get-ChildItem "$env:LOCALAPPDATA\Claude-Data\*\claude-code\*\*\claude.exe" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1).FullName }
Set-Location $env:TEMP
if (& $claude plugin list 2>$null | Select-String 'second-screen@') { & $claude plugin uninstall second-screen@second-screen; & $claude plugin marketplace remove second-screen }
& $claude plugin marketplace add ethereal3373/mime
& $claude plugin marketplace update mime
& $claude plugin install mime@mime --scope user --config "uv_path=$uv"
& $claude plugin update mime@mime
$file = Join-Path $env:TEMP 'mime-plugin-config.json'
[IO.File]::WriteAllText($file, (@{ uv_path = $uv } | ConvertTo-Json -Compress))
cmd /c "`"$claude`" plugin configure mime@mime --values-stdin < `"$file`""
Remove-Item $file
& $claude plugin list | Select-String 'mime' -Context 0,3
```

- **`uv_path`** tells the plugin exactly where uv is, so the server also
  starts in Claude Code windows that were opened before uv was installed.
  Re-running `configure` makes sure it is set, even on an update.
- **Messages like "already added" or "already installed"** are fine.
- **The old name:** the `if` line removes the plugin's old version, called
  `second-screen`, if it is there. Without it, both would run.
- **Success** means `mime@mime` is listed as installed and
  enabled.

✋ **HAND NEEDED, only if no `claude` program was found.** Show this:

> Please type this line into Claude Code's message box and send it:
> `/plugin install mime --marketplace ethereal3373/mime`
> If it asks where to install, choose **user**. Tell me when it's done.

Afterwards, still run the `configure` lines above if you can. If you can't,
uv must be on PATH, which it is after the restart in step 7.

## Step 7 – Restart Claude Code

Before asking, tell the person what Mime gives them (short), then:

✋ **HAND NEEDED.** Show this:

> Last step for you: **restart Claude Code** so it loads Mime.
> 1. Close Claude completely. If it has an icon near the clock, right-click it → **Quit**.
> 2. Open Claude again and come back to this conversation.
> 3. Type **continue**.

## Step 8 – Final check (after the restart)

1. **Check that the tools exist.** You should have tools named
   `mcp__plugin_mime_mime__…` (you may have to load them
   with your tool search). If they're missing or failed to start:
   - if you have a tool that reconnects MCP servers / connectors, reconnect
     `plugin:mime:mime`, and check again
   - otherwise, ✋ ask the person: *"Please type `/mcp`, choose
     **plugin:mime:mime**, then **Reconnect**, and tell me
     when it's done."*
2. **Run the setup check from step 3 again.** Server should say *"Already
   running in a Claude Code session"*, and the result should be *ready*.
3. **Call `list_windows`.** If it's empty, the allowed apps aren't open.
   That's fine. On this first start, its note lists the apps from step 5 as
   "new since the last start", and the PC plays a short sound. That is
   expected: Mime points out every allow rule it hasn't seen
   before. Tell the person in one line: "Mime noticed the apps you
   named (…) as new rules. That's right, they were just added."
4. **Finish with this message:**

> ✓ Mime is installed.
>
> **Try it:** open Notepad and say *"Use Mime to write a shopping list in Notepad"*. I'll do it on my own screen while you keep working.
>
> **Your keys:**
> - **Ctrl+Alt+F12**: stop me at once (windows go back to you)
> - **Ctrl+Alt+F10**: show/hide the preview of my screen (it has a red STOP button)
> - **Ctrl+Alt+F11**: allow the window in front, until the next restart
>
> Claude Code will ask before each Mime action. To change which apps I may use, or to stop the approval questions, just ask me how.

If the person later asks how to stop the approval questions, explain:
- they themselves add `"mcp__plugin_mime_mime"` to
  `"permissions"` → `"allow"` in `%USERPROFILE%\.claude\settings.json`
- you may open the file for them (`notepad "$env:USERPROFILE\.claude\settings.json"`),
  but **don't edit it yourself**
- the allow-list, the stop key and the guard still protect them

---

## Uninstall

You can do all of this for the person (ask first). Only the driver needs
their hands.

```powershell
$claude = (Get-Command claude -ErrorAction SilentlyContinue).Source
if (-not $claude -and $env:CLAUDE_PID) { $claude = (Get-Process -Id $env:CLAUDE_PID -ErrorAction SilentlyContinue).Path }
if (-not $claude) { $claude = (Get-ChildItem "$env:LOCALAPPDATA\Claude-Data\*\claude-code\*\*\claude.exe" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1).FullName }
Set-Location $env:TEMP
& $claude plugin uninstall mime@mime --scope user -y      # the plugin and its Python environment
& $claude plugin marketplace remove mime
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\mime"               # settings and the allow-list
# the protective rule from step 5b
$settingsPath = "$env:USERPROFILE\.claude\settings.json"
$rule = 'Edit(~/AppData/Local/mime/**)'
if (Test-Path $settingsPath) {
  $s = Get-Content $settingsPath -Raw | ConvertFrom-Json
  if ($s.permissions -and $s.permissions.deny) {
    $s.permissions | Add-Member -NotePropertyName deny -NotePropertyValue @($s.permissions.deny | Where-Object { $_ -ne $rule }) -Force
    [IO.File]::WriteAllText($settingsPath, ($s | ConvertTo-Json -Depth 20))
  }
  "deny rules left: $((Get-Content $settingsPath -Raw | ConvertFrom-Json).permissions.deny -join ', ')"
}
```

**uv** (only if nothing else uses it):
```powershell
uv cache clean
Remove-Item -Recurse -Force "$(uv python dir)" -ErrorAction SilentlyContinue
winget uninstall --id astral-sh.uv -e
Remove-Item -Recurse -Force "$env:APPDATA\uv", "$env:LOCALAPPDATA\uv" -ErrorAction SilentlyContinue
```

**The display driver.** ✋ HAND NEEDED, because it needs admin rights. Show this:

> 1. Right-click Start → **Device Manager**.
> 2. Open **Display adapters**, right-click **Virtual Display Driver** → **Uninstall device**.
> 3. Tick **Attempt to remove the driver for this device** → **Uninstall**, then restart Windows.

More detail (command line, black-screen recovery):
[docs/virtual-display-driver.md](docs/virtual-display-driver.md).

---

## If something goes wrong

| What you see | What to do |
|---|---|
| Tools answer **BUSY** | Another Claude Code session is using Mime. Tell the person to close it, or use that session. |
| Tools answer **STOPPED** | The stop key or STOP button was pressed. Restart Claude Code. |
| `list_windows` is empty | No allowed app is open. Open one, or allow a window with Ctrl+Alt+F11. |
| The plugin's server doesn't start | Run step 6 again (it sets `uv_path`), then reconnect as in step 8. |
| A screen stays black after a graphics-driver update | Uninstall the virtual driver (Safe Mode if needed), update, reinstall. See the driver doc. |
| Anything else | Report it at https://github.com/ethereal3373/mime/issues with the setup check's output. It contains no window contents. |
