#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#define WIN32_LEAN_AND_MEAN
#include <windows.h>

void openless_panel_show_at(HWND window, int x, int y, int width, int height) {
    LONG_PTR style = GetWindowLongPtrW(window, GWL_EXSTYLE);
    SetWindowLongPtrW(window, GWL_EXSTYLE,
        (style | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT) & ~WS_EX_APPWINDOW);
    UINT flags = SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW;
    if (width <= 0 || height <= 0) {
        flags |= SWP_NOMOVE | SWP_NOSIZE;
    }
    SetWindowPos(window, HWND_TOPMOST, x, y, width, height, flags);
}

void openless_panel_show(HWND window) {
    openless_panel_show_at(window, 0, 0, 0, 0);
}

void openless_panel_pointer(HWND window, float *x, float *y) {
    POINT point;
    if (!GetCursorPos(&point) || !ScreenToClient(window, &point)) return;
    UINT dpi = GetDpiForWindow(window);
    float scale = dpi ? 96.0f / dpi : 1.0f;
    *x = point.x * scale;
    *y = point.y * scale;
}

void openless_panel_input(HWND window, int enabled) {
    LONG_PTR style = GetWindowLongPtrW(window, GWL_EXSTYLE);
    LONG_PTR next = enabled ? (style & ~WS_EX_TRANSPARENT) : (style | WS_EX_TRANSPARENT);
    if (next != style) SetWindowLongPtrW(window, GWL_EXSTYLE, next);
}

void openless_order_out(HWND window) {
    ShowWindow(window, SW_HIDE);
}

void openless_panel_screen(float *x, float *y) {
    POINT point;
    if (!GetCursorPos(&point)) return;
    *x = (float)point.x;
    *y = (float)point.y;
}
