"""
front_lock.py - how long Windows protects the window in front from others that
want to come forward (in milliseconds). Only reads it.

Mime locks the front for a few milliseconds before a click, so this must be the
same before and after its tests.
"""

import ctypes

value = ctypes.c_uint()
ctypes.WinDLL("user32").SystemParametersInfoW(0x2000, 0, ctypes.byref(value), 0)      # SPI_GETFOREGROUNDLOCKTIMEOUT
print("front window protected for", value.value, "ms")
