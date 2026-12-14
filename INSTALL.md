# Installing Mime with Claude Code

**For the person:** paste the link of this repository into Claude Code and say
**"install this"**. Claude Code does the installing itself. You only:

1. **say yes** at the start, and what you want to use Mime for
2. **say which apps** Claude may use (for example "Notepad"), or where your own
   projects are, if Claude builds games or apps for you
3. **restart Claude Code once** at the end

It takes about 3 minutes and needs no administrator rights. Only if you want Claude to
have a screen of its own, a free display driver is installed too: that takes one more
question and a "Yes" on a Windows prompt.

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
  Ask again only for the virtual screen (step 3), because its driver needs admin
  rights. Don't ask before each small step.
- **Keep updates short:** one line per finished step, e.g. "✓ Mime downloaded".
- **You don't need to clone or review the repository:** the commands below
  fetch what they need. If the person asks, you may read the code first.
- **If a step fails:** try the fix listed under it once. If it still fails,
  stop and tell the person in one or two sentences what failed and what you
  suggest.
- **Safety rules:**
  - Write the allow-list and the project folders **only in steps 4 and 4a**, and
    only with what the person named.
  - **Never** change Claude Code permission settings, except adding the
    two protective rules in step 4b (they only take permissions away).
  - Use **only** the official sources named here.

Run each block in **one** PowerShell call. Variables like `$claude` don't
survive between calls, so every block that needs them finds them again first.

---

## Step 0 – Look around (no questions, nothing changes)

```powershell
"windows: $([Environment]::OSVersion.Version)  $env:PROCESSOR_ARCHITECTURE"
$claude = (Get-Command claude -ErrorAction SilentlyContinue).Source
if (-not $claude -and $env:CLAUDE_PID) { $claude = (Get-Process -Id $env:CLAUDE_PID -ErrorAction SilentlyContinue).Path }
if (-not $claude) { $claude = (Get-ChildItem "$env:LOCALAPPDATA\Claude-Data\*\claude-code\*\*\claude.exe" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1).FullName }
"claude: $claude"
if ($claude) { & $claude plugin list 2>$null | Select-String 'mime' }
```

- **Windows:** you need version 10.0 with build 19041 or newer, on **AMD64**.
  On anything else, stop and say: "Mime needs 64-bit Windows 10
  (2004 or newer) or Windows 11."
- **claude:** this is Claude Code's own program. In the desktop app it is the
  `claude.exe` the session runs in. You use it in step 5. If none is found,
  step 5 has a ✋ fallback.
- **Already installed:** if `mime` already shows in the plugin list,
  this is an update or repair. Run all steps anyway. They are safe to repeat.
- **Installed under the old name:** Mime used to be called Second Screen.
  If `second-screen` shows in the plugin list, step 5 removes it. The
  allow-list moves to the new folder by itself the first time Mime starts.

## Step 1 – One question for everything

✋ **HAND NEEDED.** Ask this, with A, B, C and "No" to choose from if your interface can do that:

> I'll set up Mime for you. I will:
> 1. download **Mime**: one small program (`mime.exe`, about 1 MB, no admin
>    rights), checked against its published fingerprint before it runs,
> 2. install the **Mime plugin** for Claude Code,
> 3. save the **apps and project folders you choose** as the ones I may use,
> 4. add two rules to Claude Code's settings so that **Claude Code can't edit
>    that list later**. Only you can, by hand or with Ctrl+Alt+F11.
>
> Everything can be removed again: the steps are in the "Uninstall" section of
> INSTALL.md, and I can do it for you. No admin rights are needed.
>
> **Shall I go ahead? And what do you want to use Mime for?**
> - **A: games or apps I build for you.** I run and test them on an invisible desktop.
> - **B: apps you already have**, such as Notepad, Word or Excel.
> - **C: both.**

Remember the answer: it decides which of the steps 3, 4 and 4a you need.

| Answer | Step 3 (virtual screen) | Step 4 (apps) | Step 4a (projects) |
|---|---|---|---|
| **A** | skip | skip | yes |
| **B** | yes | yes | skip |
| **C** | yes | yes | yes |

If they only say "yes", ask once more for A, B or C.

## Step 2 – Download Mime and run its setup check

Mime is one program, `mime.exe`, attached to each release on GitHub. Download
**this exact version** and run it only if its fingerprint (SHA-256) matches:

```powershell
$mimeVersion = '1.4.0'
$mimeSha256 = '95bbcb8f9a8c8ddc8d968b53b8fcc6120ee61c919d3c2ff3eba66d417da08128'
$folder = "$env:LOCALAPPDATA\mime\bin"; New-Item -ItemType Directory -Force $folder | Out-Null
$exe = "$folder\mime-$mimeVersion.exe"
if (-not (Test-Path $exe)) {
  $ProgressPreference = 'SilentlyContinue'
  Invoke-WebRequest "https://github.com/ethereal3373/mime/releases/download/v$mimeVersion/mime.exe" -OutFile "$exe.download"
  Move-Item -Force "$exe.download" $exe
}
if ((Get-FileHash $exe -Algorithm SHA256).Hash.ToLower() -ne $mimeSha256) {
  Remove-Item $exe; throw 'mime.exe does not match the expected file. Stopped.'
}
& $exe check
```

If it stops with "does not match", tell the person: "The download doesn't
match the expected file, so I stopped. Please report this on the Mime GitHub
page." Don't fall back to another download. The plugin later uses this same
file, and checks its fingerprint again every time it starts it.

Read the lines:
- **Agent screen NOTE** ("No virtual screen"): normal, Mime works without one.
  If it says OK, the PC has one already: skip step 3.
- **Hotkeys FAIL:** another program uses Ctrl+Alt+F12. Go on with the
  installation, and tell the person: "Another program uses Ctrl+Alt+F12, which
  Mime needs as its stop key. After the installation, press Ctrl+Alt+F10, then
  **Settings**, and choose other keys there. Until then, Mime does nothing."
- **Config NOTE** (no windows allowed): normal. Step 4 deals with it.
- **Any other FAIL:** stop, and show the person that line and its "->" advice.

## Step 3 – The virtual screen (optional)

Skip this step if the person answered **A**, or if the check said Agent screen OK.

✋ **HAND NEEDED.** Ask:

> One choice: do you want me to have **a screen of my own**?
> - **Without it**, I work in your apps where they are on your screen. Your mouse
>   and keyboard stay yours, but you see the window change while I work in it.
> - **With it**, I move the window to a virtual screen while I work, and back
>   when I'm done. You can watch it in a small preview.
>
> For that I'd install the free, signed, open-source **Virtual Display Driver**
> (github.com/VirtualDrivers/Virtual-Display-Driver). Windows will ask you to
> allow it (admin rights). To remove it later: Device Manager → Display
> adapters → right-click "Virtual Display Driver" → Uninstall device.
>
> **Shall I install it?** You can also add it any time later.

On no, go on with step 4. On yes, download **this exact version** and check it twice: its checksum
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
$exe = "$env:LOCALAPPDATA\mime\bin\mime-1.4.0.exe"
$ready = $false
for ($i = 0; $i -lt 60 -and -not $ready; $i++) {
  $report = & $exe check --json | Out-String | ConvertFrom-Json
  $ready = [bool]($report.checks | Where-Object { $_.check -eq 'Agent screen' -and $_.status -eq 'OK' })
  if (-not $ready) { Start-Sleep 10 }
}
"virtual screen ready: $ready"
```

If after 10 minutes there is still no
virtual screen, tell the person:

> I don't see the new screen yet. In Virtual Driver Control, does it say
> **Driver online**? If it does, set "Virtual displays" to **1** and tell me.

When it is ready, tell them: "✓ Virtual screen ready." The person may move
it in Windows Settings → Display, but doesn't have to.

## Step 4 – Which apps may I use?

Skip this step if the person answered **A**.

✋ **HAND NEEDED.** Ask:

> Which apps may I use? For example: **Notepad** or **Paint**.
> You can change this later in Mime's settings window.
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
mspaint.exe"), then save them. This step and step 4a are the **only** times you
write this file:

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

(The config file was created by the check in step 2. Write it with
`WriteAllText` as above: Mime can't read a file with a BOM.)

## Step 4a – The games and apps I build for you

Skip this step if the person answered **B**.

✋ **HAND NEEDED.** Ask:

> To test what I build on the invisible desktop, so it never opens on your screen,
> I need to know:
> 1. the **folder** your projects are in, for example `C:\Users\you\projects`
> 2. what they run with, for example **Godot** or **Python**
>
> You can change this later in Mime's settings window.

Find the full paths:

- **The folder:** it must exist. A whole drive, the person's user folder and Windows'
  own folders are refused by Mime: ask for the projects' own folder.
- **Python:** the real program, not the Microsoft Store's link:
  `python -c "import sys; print(sys._base_executable)"`
- **Godot or another engine:** ask where its `.exe` is, or look at a running one:
  `Get-Process *godot* | Select-Object Path`
- Programs inside the project folder need no entry.
- **Chrome or Electron:** the entry is
  `[pscustomobject]@{ program = 'C:\...\chrome.exe'; chromium = $true }`.

Tell them what you will save, then save it:

```powershell
$folders = @('C:\Users\you\projects')      # <- the folder the person named
$programs = @('C:\Godot\Godot.exe')         # <- what their projects run with
$cfgPath = "$env:LOCALAPPDATA\mime\config.json"
$cfg = Get-Content $cfgPath -Raw | ConvertFrom-Json
$cfg | Add-Member -NotePropertyName project_folders -NotePropertyValue @(@($cfg.project_folders) + $folders | Where-Object { $_ } | Select-Object -Unique) -Force
$cfg | Add-Member -NotePropertyName project_programs -NotePropertyValue @(@($cfg.project_programs) + $programs | Where-Object { $_ } | Select-Object -Unique) -Force
[IO.File]::WriteAllText($cfgPath, ($cfg | ConvertTo-Json -Depth 5))
& (Get-ChildItem "$env:LOCALAPPDATA\mime\bin\mime-*.exe" | Sort-Object LastWriteTime | Select-Object -Last 1).FullName check
```

The check's Config line should count the folders and programs, without a NOTE about a
folder or program that was ignored.

## Step 4b – Protect the allow-list

Add two **deny** rules to Claude Code's user settings. From then on, Claude
Code's own file tools (in any session) refuse to edit anything in Mime's
settings folder. (Two, because the Claude desktop app keeps its own private copy of
that folder, under `Packages\Claude_...`.) The person can still edit it by hand. Keep
everything else in the file as it is:

```powershell
$settingsPath = "$env:USERPROFILE\.claude\settings.json"
$rules = 'Edit(~/AppData/Local/mime/**)', 'Edit(~/AppData/Local/Packages/Claude_*/LocalCache/Local/mime/**)'
if (Test-Path $settingsPath) { $s = Get-Content $settingsPath -Raw | ConvertFrom-Json } else { $s = New-Object psobject }
if (-not $s.permissions) { $s | Add-Member -NotePropertyName permissions -NotePropertyValue (New-Object psobject) }
$deny = @($s.permissions.deny | Where-Object { $_ })
foreach ($rule in $rules) { if ($deny -notcontains $rule) { $deny += $rule } }
$s.permissions | Add-Member -NotePropertyName deny -NotePropertyValue $deny -Force
[IO.File]::WriteAllText($settingsPath, ($s | ConvertTo-Json -Depth 20))
(Get-Content $settingsPath -Raw | ConvertFrom-Json).permissions.deny
```

The last lines should list both rules (and any deny rules the person already had). Tell them: "✓ Allow-list protected."

(Tested: these path forms are the ones Claude Code matches on Windows. A form
starting with `//C:/` does not work.)

## Step 5 – The plugin

```powershell
$claude = (Get-Command claude -ErrorAction SilentlyContinue).Source
if (-not $claude -and $env:CLAUDE_PID) { $claude = (Get-Process -Id $env:CLAUDE_PID -ErrorAction SilentlyContinue).Path }
if (-not $claude) { $claude = (Get-ChildItem "$env:LOCALAPPDATA\Claude-Data\*\claude-code\*\*\claude.exe" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime | Select-Object -Last 1).FullName }
Set-Location $env:TEMP
if (& $claude plugin list 2>$null | Select-String 'second-screen@') { & $claude plugin uninstall second-screen@second-screen; & $claude plugin marketplace remove second-screen }
& $claude plugin marketplace add ethereal3373/mime
& $claude plugin marketplace update mime
& $claude plugin install mime@mime --scope user
& $claude plugin update mime@mime
& $claude plugin list | Select-String 'mime' -Context 0,3
```

- **How the plugin starts Mime:** through its small launcher
  (`bin\mime.cmd`), which checks `mime.exe`'s fingerprint before every
  start, and downloads it again only if it is missing.
- **Messages like "already added" or "already installed"** are fine.
- **The old name:** the `if` line removes the plugin's old version, called
  `second-screen`, if it is there. Without it, both would run.
- **Success** means `mime@mime` is listed as installed and
  enabled.

✋ **HAND NEEDED, only if no `claude` program was found.** Show this:

> Please type this line into Claude Code's message box and send it:
> `/plugin install mime --marketplace ethereal3373/mime`
> If it asks where to install, choose **user**. Tell me when it's done.

## Step 6 – Restart Claude Code

Before asking, tell the person what Mime gives them (short), then:

✋ **HAND NEEDED.** Show this:

> Last step for you: **restart Claude Code** so it loads Mime.
> 1. Close Claude completely. If it has an icon near the clock, right-click it → **Quit**.
> 2. Open Claude again and come back to this conversation.
> 3. Type **continue**.

## Step 7 – Final check (after the restart)

1. **Check that the tools exist.** You should have tools named
   `mcp__plugin_mime_mime__…` (you may have to load them
   with your tool search). If they're missing or failed to start:
   - if you have a tool that reconnects MCP servers / connectors, reconnect
     `plugin:mime:mime`, and check again
   - otherwise, ✋ ask the person: *"Please type `/mcp`, choose
     **plugin:mime:mime**, then **Reconnect**, and tell me
     when it's done."*
2. **Run the setup check again:**
   `& "$env:LOCALAPPDATA\mime\bin\mime-1.4.0.exe" check`. Server should
   say *"Already running in a Claude Code session"*, and the result should be
   *ready*.
3. **Call `list_windows`.** If it's empty, that's normal after answer **A**. Otherwise the allowed apps aren't open.
   That's fine. On this first start, its note lists the apps from step 4 as
   "new since the last start", and the PC plays a short sound. That is
   expected: Mime points out every allow rule it hasn't seen
   before. Tell the person in one line: "Mime noticed the apps you
   named (…) as new rules. That's right, they were just added."
4. **Finish with this message:**

> ✓ Mime is installed.
>
> *(only if they allowed an app; name one they allowed)* **Try it:** open Notepad and say *"Use Mime to write a shopping list in Notepad"*. I'll do it in the background while you keep working.
>
> *(only if they named a project folder)* Games and apps I build there now open on an invisible desktop. Press **Ctrl+Alt+F10** to watch, and **Open on my screen** there to play.
>
> **Your keys:**
> - **Ctrl+Alt+F12**: stop me at once (windows go back to you)
> - **Ctrl+Alt+F10**: show/hide the preview, where you can watch me (it has a Stop button)
> - **Ctrl+Alt+F11**: allow the window in front, until Claude Code closes
>
> **Settings** in the preview shows what I may use. There you add or remove apps and project folders, and press **Resume** after a stop.
>
> Claude Code will ask before each Mime action. To stop the approval questions, just ask me how.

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
& $claude plugin uninstall mime@mime --scope user -y      # the plugin
& $claude plugin marketplace remove mime
# End the running Mime servers (a running program can't be deleted). Their
# watchdogs first put back any window Mime had moved, then end by themselves.
Get-CimInstance Win32_Process -Filter "Name LIKE 'mime-%'" | Where-Object { $_.CommandLine -match ' serve' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
Start-Sleep 5
Remove-Item -Recurse -Force "$env:LOCALAPPDATA\mime"    # mime.exe, settings and the allow-list
# the protective rules from step 4b
$settingsPath = "$env:USERPROFILE\.claude\settings.json"
$rules = 'Edit(~/AppData/Local/mime/**)', 'Edit(~/AppData/Local/Packages/Claude_*/LocalCache/Local/mime/**)'
if (Test-Path $settingsPath) {
  $s = Get-Content $settingsPath -Raw | ConvertFrom-Json
  if ($s.permissions -and $s.permissions.deny) {
    $s.permissions | Add-Member -NotePropertyName deny -NotePropertyValue @($s.permissions.deny | Where-Object { $rules -notcontains $_ }) -Force
    [IO.File]::WriteAllText($settingsPath, ($s | ConvertTo-Json -Depth 20))
  }
  "deny rules left: $((Get-Content $settingsPath -Raw | ConvertFrom-Json).permissions.deny -join ', ')"
}
```

**The display driver** (only if it was installed). ✋ HAND NEEDED, because it needs admin rights. Show this:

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
| Tools answer **STOPPED** | The person pressed the stop key or the STOP button. Only they can go on: Ctrl+Alt+F10 → **Settings** → **Resume**. If there is no Resume button, the window says why, and Claude Code must be restarted. |
| `start_program` says the folder isn't allowed | The person adds it: Ctrl+Alt+F10 → **Settings** → **Add a folder**. It counts at once. |
| `list_windows` is empty | No allowed app is open. Open one, or allow a window with Ctrl+Alt+F11. |
| The plugin's server doesn't start | Run step 2 again: it downloads and checks `mime.exe` (if the download is blocked, e.g. by a company network or an antivirus, tell the person). Then reconnect as in step 7. |
| A screen stays black after a graphics-driver update | Uninstall the virtual driver (Safe Mode if needed), update, reinstall. See the driver doc. |
| Anything else | Report it at https://github.com/ethereal3373/mime/issues with the setup check's output. It contains no window contents. |
