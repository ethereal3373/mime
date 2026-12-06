# Plan: a demo video for the front page

**Goal:** a short video (20–30 s) at the top of the README that shows the
whole idea in one look: **you keep typing in your window while Claude works
on its own screen, and your mouse never moves.**

Nothing needs to be installed. This PC already has the two tools:
- **Snipping Tool** (built in) can record a part of the screen as MP4
- **Clipchamp** (built in) can cut, speed up and add captions

## What the video shows

Three windows side by side on your main monitor. Only this area is
recorded, so there is no taskbar, desktop or other windows.

| Left | Middle | Right |
|---|---|---|
| **Claude Code** (a new session, sidebar collapsed) with the prompt *"Use Second Screen to fill in the form in form.txt and save it."* | **"Your work"**: a demo window where you type, with big live counters | **The preview**: the agent's screen, where Notepad with `form.txt` is filled in, with the yellow click ring |

The counters in the middle window are the proof, live on screen:
- key presses you made, and how many arrived in this window
- fake key or mouse events: **0**
- times the mouse cursor moved: **0**
- times another window jumped to the front: **0**

The mouse cursor stays parked, visible, in the middle window the whole time.

**Storyboard (after editing):**
1. 0–3 s: you press Enter on the prompt. Caption: *"Claude, fill in this form."*
2. 3–8 s: Notepad disappears to the agent screen and the preview opens.
   Caption: *"It works on its own virtual monitor."*
3. 8–25 s: you type, and the counters go up. In the preview, Claude clicks
   and types, then saves with Ctrl+S. Caption: *"You keep typing. Nothing
   of yours is touched."*
4. 25–30 s: Notepad comes back, filled in and saved, and Claude says it is
   done. The counters show 0 / 0 / 0. Caption: *"0 fake inputs, 0 mouse
   moves."*

Only made-up data is used: the form asks for a name, an email and an order,
and Claude fills in something like "Ada Lovelace". The text you type is a
neutral passage shown in the demo window.

## Steps

| # | What | Who |
|---|---|---|
| 1 | **Demo window** `tools/demo_window.py`: a text box, a passage to type, and the live counters in big letters. It reuses the watcher from the Done test, so the counts are the same proven ones. Nothing typed is saved. | Claude |
| 2 | **The stage:** `scratch\demo\form.txt` with the empty form, plus a short checklist for placing the three windows. You allow the form window yourself with Ctrl+Alt+F11 (Claude doesn't edit the allow-list outside the install). | Claude, then you |
| 3 | **Rehearsal** without recording, to see how long Claude takes and whether everything fits in the area. | You + Claude |
| 4 | **Recording:** turn on Do Not Disturb so no notifications pop up, then use Snipping Tool → Record → select the area → Start. Press Enter on the prompt and type until Claude is done. About 1–3 minutes raw. | You |
| 5 | **Editing in Clipchamp:** cut the start and end, speed up the waiting parts 2–4×, add the 4 captions, and export as 1080p MP4 under **10 MB** (GitHub's limit for a video). | You (Claude gives the exact clicks) |
| 6 | **Privacy check:** watch it once, slowly. Look for anything other than the three windows, file paths, names or notifications. | You |
| 7 | **Put it online:** on github.com, open a new issue and drag the MP4 into the text box (it doesn't have to be submitted). GitHub uploads it and gives a `user-attachments` link. Paste that link to Claude, and Claude puts it under the title of the README. One frame of it can also become the repo's preview image for shared links (Settings → Social preview). | You, then Claude |

## Why it's hosted on GitHub and not committed

The repo's rule is "no screenshots of the desktop in the repo", and
`.gitignore` blocks image files. An upload to GitHub doesn't go into the
repo's files or history, so the rule stays as it is. The video is still
public, which is why the privacy check in step 6 matters.
