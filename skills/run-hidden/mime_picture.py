"""Lets Claude see this program's OpenGL window while Mime runs it hidden.

Started in any other way, it does nothing. Needs no package, and works with
everything that draws with OpenGL (pygame, moderngl, PyOpenGL, pyglet, glfw...).

    import mime_picture
    ...
    draw_everything()
    mime_picture.hand_over()        # after drawing, BEFORE the buffers are swapped
    pygame.display.flip()

Call it once for every picture, while the window itself is drawn to (not a
framebuffer of your own). It only copies anything when Mime asks.
"""

import ctypes
import os

_start = os.path.join(os.environ["MIME_PICTURES"], str(os.getpid())) if "MIME_PICTURES" in os.environ else None
if _start:
    open(_start + ".ready", "w").close()


def hand_over():
    if not _start or not os.path.exists(_start + ".want"):
        return
    gl, place, buffer = ctypes.WinDLL("opengl32"), (ctypes.c_int * 4)(), ctypes.c_int()
    gl.glGetIntegerv(0x0BA2, place)                             # GL_VIEWPORT: x, y, width, height
    gl.glGetIntegerv(0x88ED, ctypes.byref(buffer))              # GL_PIXEL_PACK_BUFFER_BINDING: pixels would go there instead
    gl.glGetError()                                             # (very old OpenGL doesn't know that question)
    if buffer.value or not (place[2] and place[3]):
        return
    pixels = (ctypes.c_ubyte * (place[2] * place[3] * 4))()
    gl.glReadPixels(*place, 0x1908, 0x1401, pixels)             # GL_RGBA, GL_UNSIGNED_BYTE; the lowest row comes first
    try:
        os.remove(_start + ".want")
        with open(_start + ".new", "wb") as file:
            file.write(b"MIME %d %d RGBA up\n" % (place[2], place[3]) + bytes(pixels))
        os.replace(_start + ".new", _start + ".picture")        # complete, or not there at all
    except OSError:
        pass                                                    # Mime gave up meanwhile
