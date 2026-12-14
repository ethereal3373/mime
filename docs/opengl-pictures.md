# Pictures of programs that draw with OpenGL

On Mime's invisible desktop a window that draws with OpenGL stays blank in every
picture. Its program runs and gets its keys and clicks, only nobody can see it.

## What was tried (NVIDIA RTX 3060, driver 610.60, Windows 11)

| Way | Result |
|---|---|
| `PrintWindow` in all its modes, `BitBlt` from the window, another size, minimised and back, a layered window | blank |
| Windows Graphics Capture | Windows refuses: "invalid parameter" |
| Godot's `opengl3_angle`, which should turn OpenGL into Direct3D | blank |
| The drawing surface Windows keeps for the window (`DwmGetDxSharedSurface`) | exists, but holds only the window's background. For a Vulkan game too, although `PrintWindow` does show that one |
| Changing the running program from outside (DLL injection) | not tried, on purpose: viruses do that, and Mime doesn't enter other programs |

So Windows never gets these pictures. Only the program has them.

## What Mime does

Claude builds these programs, so it can add a small helper to them. Mime asks,
and the program hands over the picture it has just drawn. This works for
screenshots, for waiting, and in the preview.

- Godot: [`mime_picture.gd`](../skills/run-hidden/mime_picture.gd)
- Python (pygame, moderngl, PyOpenGL, pyglet...): [`mime_picture.py`](../skills/run-hidden/mime_picture.py)

Started in any other way, the helper does nothing. It can stay in the project,
or be taken out before the program is given to others.

## For other languages

Only programs started by Mime have the environment variable `MIME_PICTURES`: the
path of a folder. `<id>` is the program's own process id.

1. At the start: create the empty file `<id>.ready`.
2. Each time a picture has been drawn, **before** the buffers are swapped: look if
   `<id>.want` exists. If not, go on.
3. If it does: delete it. Read the pixels (`glReadPixels`, `GL_RGBA`,
   `GL_UNSIGNED_BYTE`) and write them to `<id>.new`: first the line
   `MIME <width> <height> RGBA up` with a line feed (`\n`) at its end, then the
   pixels, 4 bytes each. `up` means the lowest row comes first, as OpenGL gives
   them; `down` the highest.
4. Rename `<id>.new` to `<id>.picture`. So Mime never reads half a file.

Mime waits one second for it, and takes at most 8192 x 8192 pixels.

## What is on the disk, and for how long

This is the one case in which a picture of a window is in a file: in a folder in
your own temporary folder, for a few milliseconds, until Mime has read it. It is
only ever the picture of a program that Claude started itself. The folder goes
with the last program, and one left by a crash goes at Mime's next start.
