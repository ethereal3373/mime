"""picture.py - pictures of windows, made and read without Mime: the tests check
Mime's pictures with this, so a mistake in Mime can't hide itself."""

import ctypes
import struct
import zlib

from tests.support.win32 import gdi32, user32, window_rect


def capture_pixels(hwnd):
    """PrintWindow -> (raw 32-bit BGRA pixels, width, height), in memory only."""
    left, top, right, bottom = window_rect(hwnd)
    width, height = right - left, bottom - top
    screen_dc = user32.GetDC(None)
    memory_dc = gdi32.CreateCompatibleDC(screen_dc)
    bitmap = gdi32.CreateCompatibleBitmap(screen_dc, width, height)
    old = gdi32.SelectObject(memory_dc, bitmap)
    try:
        PW_RENDERFULLCONTENT = 2      # needed for DirectX-drawn apps
        if not user32.PrintWindow(hwnd, memory_dc, PW_RENDERFULLCONTENT):
            raise OSError("PrintWindow failed for this window")
        header = struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
        pixels = ctypes.create_string_buffer(width * height * 4)
        gdi32.GetDIBits(memory_dc, bitmap, 0, height, pixels, header, 0)
    finally:
        gdi32.SelectObject(memory_dc, old)
        gdi32.DeleteObject(bitmap)
        gdi32.DeleteDC(memory_dc)
        user32.ReleaseDC(None, screen_dc)
    return pixels.raw, width, height


def encode_png(bgra, width, height):
    """Turn raw 32-bit BGRA pixels into PNG bytes (pure Python + zlib)."""
    rgb = bytearray(width * height * 3)
    rgb[0::3] = bgra[2::4]   # red
    rgb[1::3] = bgra[1::4]   # green
    rgb[2::3] = bgra[0::4]   # blue
    stride = width * 3
    rows = b"".join(b"\x00" + rgb[i * stride:(i + 1) * stride] for i in range(height))

    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF))

    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 6))
            + chunk(b"IEND", b""))


def unpack_png(png):
    """(width, height, pixel rows) of a PNG made by Mime; None if it isn't one."""
    if not isinstance(png, bytes) or not png.startswith(b"\x89PNG\r\n\x1a\n"):
        return None
    position, chunks = 8, {}
    while position < len(png):
        length, kind = struct.unpack(">I4s", png[position:position + 8])
        data = png[position + 8:position + 8 + length]
        if zlib.crc32(kind + data) != struct.unpack(">I", png[position + 8 + length:position + 12 + length])[0]:
            return None
        chunks[kind] = chunks.get(kind, b"") + data
        position += 12 + length
    width, height = struct.unpack(">II", chunks[b"IHDR"][:8])
    return width, height, zlib.decompress(chunks[b"IDAT"])


def unpack(png):
    """(width, height, colour(x, y)) of a PNG made by Mime."""
    width, height = struct.unpack(">II", png[16:24])
    data, at = b"", 8
    while at < len(png):
        size, kind = struct.unpack(">I4s", png[at:at + 8])
        if kind == b"IDAT":
            data += png[at + 8:at + 8 + size]
        at += size + 12
    rows = zlib.decompress(data)
    return width, height, lambda x, y: tuple(rows[y * (width * 3 + 1) + 1 + x * 3:][:3])


def count_colour(png, wanted):
    width, height, colour = unpack(png)
    return sum(colour(x, y) == wanted for x in range(0, width, 5) for y in range(0, height, 5))
