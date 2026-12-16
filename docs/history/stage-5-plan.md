# Stage 5 plan: packaging, so other people can use it

Adapted on 2026-12-06 to the two new notes in Protostar:

- the repo's front page becomes a full guide: what Second Screen does once it is
  installed, and how to install it;
- a guide written for Claude Code, so someone can paste the repo link into
  Claude Code and it installs Second Screen for them.

## Decisions

| Question | Decision |
|---|---|
| How is it installed? | A Claude Code **plugin** (registers the server, adds a usage skill), with Python and the packages set up by **uv**. The repo itself is the plugin. |
| Who installs the display driver? | **Claude, after asking**: it shows the uninstall steps first, asks, downloads the official signed installer, checks the signature and runs it. The person clicks Yes on the Windows admin prompt. |
| License | **MIT** (same as the display driver). |
| Who the guide is for | **Claude Code users on Windows**, with one short note that any MCP app can use the server. |

Rules that stay the same for every installer, human or Claude:

- Ask before installing anything that needs admin rights. Show the uninstall
  steps first.
- Never switch on "allow without asking" for the tools on the person's behalf.
  The guide shows the setting, and the person adds it themselves if they want it.
- The allow-list starts empty. The person chooses which apps the agent may touch.

## Steps (one at a time, each committed and pushed on its own)

1. **License.** Add the MIT `LICENSE` file.
2. **Package.** Add `pyproject.toml` so uv can install and run Second Screen
   with one command (it replaces `requirements.txt`). Move `config.json` to the
   user folder (`%LOCALAPPDATA%\second-screen\config.json`), carrying over an
   existing one. `SECOND_SCREEN_CONFIG` still overrides it. All tests still pass.
3. **Setup check.** A `second-screen check` command that reports in plain
   language: Windows version, virtual monitor found or not, config found, the
   three hotkeys free, and the server starting and answering. Both the guide
   and the plugin use it.
4. **Plugin.** Plugin and marketplace files in the repo: the MCP server entry
   (started through uv), a skill with usage tips (look first, coordinates from
   the window's corner, "not possible" means stop). Install it on this PC from
   GitHub and test that a new session gets the tools.
5. **Install guide for Claude Code** (`INSTALL.md`): exact order (check Windows →
   uv → driver with consent → plugin → choose allowed apps → setup check →
   optional auto-allow shown to the person), what to do when a step fails, and
   the uninstall steps.
6. **Front page.** Rewrite `README.md` as the guide: what it does (with the
   hotkeys, preview and STOP button), install by pasting the link into Claude
   Code, install by hand, uninstall, troubleshooting. The stage history moves
   to `docs/`.
7. **Clean-install test and wrap-up.** Remove the dev setup, then install from
   GitHub using only the guide, the way a stranger would. Run the setup check
   and a short real task. Measure idle CPU and memory, and write
   `docs/stage-5-summary.md`.
