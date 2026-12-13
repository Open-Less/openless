"""Click the visible native recording capsule on the Windows test desktop."""
import ctypes
from ctypes import wintypes
import sys
import time


user = ctypes.WinDLL("user32", use_last_error=True)
user.SetProcessDPIAware()
user.FindWindowW.restype = wintypes.HWND
window = wintypes.HWND(user.FindWindowW(None, "OpenLess Capsule"))
assert window.value and user.IsWindowVisible(window), "Recording capsule is not visible"
rect = wintypes.RECT()
assert user.GetClientRect(window, ctypes.byref(rect))
scale = user.GetDpiForWindow(window) / 96
point = wintypes.POINT(round(rect.right / 2 + int(sys.argv[1]) * scale), round(rect.bottom - 32 * scale))
assert user.ClientToScreen(window, ctypes.byref(point))
assert user.SetCursorPos(point.x, point.y)
time.sleep(0.12)
user.mouse_event(2, 0, 0, 0, 0)
time.sleep(0.1)
user.mouse_event(4, 0, 0, 0, 0)
