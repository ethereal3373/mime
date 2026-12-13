# Plan: a new look for both windows

Written on 2026-12-13, built the same day (not released yet). The direction, from the user: **premium minimalist, Swiss, graphite**.
Only the look changes. What the windows do, what is saved, and who may press what stays
exactly as it is in 1.2.0.

## How the windows work today

| | Main window (`preview.rs`) | Settings (`settings_window.rs`) |
|---|---|---|
| **Built with** | Windows' own window functions and GDI drawing, no interface library | the same |
| **Frame** | Windows' own: title bar, buttons, dragging, resizing | the same, plus Windows' scroll bar |
| **Content** | Drawn by Mime: live picture, ring, strip with buttons | Drawn by Mime from a list of lines |
| **Settings** | – | `settings.rs` writes `config.json`; this file isn't touched by the redesign |
| **Look** | Its own colours, fonts and drawing functions | Its own copy of them |

## What stays, because it already works

- Windows' own frame, and that neither window ever takes the keyboard focus.
- The live picture fills the main window. It is the point of that window.
- One scrolling page in Settings, with the same entries, texts and actions.
- The **yellow ring** where Claude acted. It has to stand out on any picture, so it keeps
  the only bright colour.
- Only real clicks count, and STOP takes any click.

## What gets better, and why

| Today | Problem | New |
|---|---|---|
| White title bar over a dark window | The brightest part is the least important one | The same Windows title bar, in graphite |
| Bright red and blue blocks in the strip | They pull the eye away from the picture | Quiet buttons; red only as a hint on Stop, and full red under the mouse |
| The picture touches the window's edge | It looks unfinished, and black bars appear at random | An even margin, a thin border, slightly round corners |
| The strip's text: one long sentence | State and last action look the same | A small dot, the state, then the action in a softer grey |
| The ring's label is drawn straight onto the picture | Unreadable on a light app | A small dark label |
| Settings: one long list | The categories run into each other | One card per category, its "Add" button in the card's title |
| Nothing reacts to the mouse | Buttons look like labels | Soft hover and press effects |
| The main window has fixed pixels | Tiny on screens with scaling | It scales, like Settings already does |
| After resizing, the strip is wrong for up to a second | Nothing asked for a new drawing | It is drawn again at once |

## How it is built

A new file, `rust/src/look.rs`, holds the design system both windows share: colours, fonts,
sizes, rounded shapes with smooth edges, buttons, and the small transitions. No new library:
the smooth edges are computed by Mime itself.

**Transitions** last about an eighth of a second and only run while something changes, so
an idle window still uses no CPU. If the user switched off animations in Windows, there are none.

## Checks

Build, all tests that touch the windows, pictures of every page at several sizes and at
150 % scaling, and the idle CPU and memory compared with 1.2.0.

## Results

| What | Result |
|---|---|
| **Tests** | 42 Rust tests (6 new ones for the look) and the test files that touch the windows pass. The settings test finds the buttons by their text now, so a new layout doesn't break it. |
| **Windows' frame** | Title bar, its buttons and the edges answer exactly as in 1.2.0 and in a plain Windows window. Minimizing and coming back works. |
| **Sizes** | Looked at pictures of both windows: normal, smallest, very wide, 100 % and 150 % scaling. |
| **CPU** | Main window open and idle: 1.1 % of one core (1.2.0: 1.6 %). Settings open and idle: 0. Closed: 0. |
| **Memory** | The same as 1.2.0 |

**Small things found on the way**
- A long path could be cut off without "...". Mime shortens paths itself now and keeps the name.
- Both windows have a smallest size now, so the buttons never overlap.
- A program or folder you are asked to allow is shown with its whole path, never shortened.

**Not tested yet**
- The hover effects with a real mouse, and how the transitions feel.
- A real screen with scaling, and moving a window between two such screens. (150 % was only
  simulated, in the tests' own build.)
- Windows 10. There the title bar is dark, but can't have exactly Mime's colour.
- The hands-off tests (Notepad, Word, Excel, a real game).
