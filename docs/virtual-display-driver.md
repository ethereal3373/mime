# Virtual Display Driver – install and uninstall

**This is optional.** Mime works without it: see step 3 in [INSTALL.md](../INSTALL.md).

Mime does **not** contain a display driver. For the virtual monitor it
uses the existing, signed, MIT-licensed **Virtual Display Driver**
(github.com/VirtualDrivers/Virtual-Display-Driver).

> Installing it needs **administrator rights** (a Windows UAC prompt).
> We do it **together**; nothing here runs unattended.

Facts below are from the project's README, releases page and wiki (read on
2026-12-06). Latest release then: **26.12.3** (IddCx 1.11), paired with the
**Virtual Driver Control 2.0.1** app. The wiki pages are older than the
Control app, so where they disagree the README wins.

**The tested version is pinned.** INSTALL.md downloads exactly
`VirtualDriverControl-2.0.1-x64.exe` from release 26.12.3, and checks its
SHA-256:
`875b905fdc1b4b589f99bf96cdfa31cb3b813e7755738645326cee80e275f1cc`
(as published by GitHub). It also checks that the signature is valid, from
SignPath Foundation. If you download it by hand, compare the checksum with
`Get-FileHash <file> -Algorithm SHA256`.

---

## 1. Uninstall – read this first

Use the first way that works:

**A. With the Virtual Driver Control app** (the app that installed it)
Open the app → Dashboard → "Display driver lifecycle" → uninstall.
(Older Control versions documented install *and* uninstall from the app; the
2.0 docs don't spell out the button name, so we check it on the day.)

**B. With Device Manager** (always available)
1. Right-click Start → **Device Manager** → expand **Display adapters**.
2. Right-click **Virtual Display Driver** → **Uninstall device**.
3. Tick **"Attempt to remove the driver for this device"** (or "Delete the driver
   software") if it is shown → **Uninstall**. Restart Windows.

**C. With the command line** (generic Windows tool, admin PowerShell)
```powershell
pnputil /enum-devices /class Display
```
Note the "Instance ID" of the Virtual Display Driver, then:
```powershell
pnputil /remove-device "<Instance ID>"
pnputil /enum-drivers
```
Find the "Published Name" (like `oem42.inf`) whose original name is the
virtual display driver's .inf, then:
```powershell
pnputil /delete-driver oem42.inf /uninstall
```

**Cleanup afterwards (optional)**
- Delete the folder `C:\VirtualDisplayDriver` (it holds `vdd_settings.xml`).
- Registry (wiki; back up first): key `HKLM\SOFTWARE\MikeTheTech\VirtualDisplayDriver`.
- Old versions only (wiki, marked deprecated): a "Virtual Display Driver"
  certificate under Trusted Root Certification Authorities and Trusted Publishers.

**If a screen stays black** (e.g. after a graphics-driver update)
Start Windows in **Safe Mode** (Settings → System → Recovery → Advanced startup
→ Restart now → Troubleshoot → Advanced options → Startup Settings → 4), then
remove **Virtual Display Driver** under Display adapters as in B, and restart.

**Before updating your graphics (GPU) driver**: the README says to uninstall the
virtual driver first, update, then reinstall.

## 2. Turn it off without uninstalling

Device Manager → Display adapters → right-click **Virtual Display Driver** →
**Disable device**. "Enable device" brings the virtual monitor back. The
Control app also has enable/disable and "restart driver".

## 3. Install (together, with UAC)

1. Download the **Virtual Driver Control** portable `.exe` from the project's
   GitHub **Releases** page (x64). It is signed.
2. Run it → Dashboard → "Display driver lifecycle" → **Download & install** →
   approve the Windows prompt.
3. When it shows **"Driver online"**, set the virtual display count to **1**.
4. Windows Settings → System → Display: the new screen appears. Put it
   somewhere out of the way (e.g. to the right of your monitors) and choose a
   resolution such as 1920 × 1080.
5. If Windows says `VCRUNTIME140.dll` is missing, install the Microsoft Visual
   C++ Redistributable (x64).

Settings live in `C:\VirtualDisplayDriver\vdd_settings.xml`
(`<monitors><count>1</count></monitors>`, `<resolutions>...`); after editing,
restart the driver (Control app) or Windows.

## 4. How Mime uses it

Nothing driver-specific: the virtual screen is just another monitor to
Windows. Stage 3 moves allowed windows onto that monitor and back (without
activating them), and puts every window back where it was if the tool stops
or crashes. Until the driver is installed, the same code is tested with the
real second monitor.
