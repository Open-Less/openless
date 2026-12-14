#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <stdint.h>
#include <ShellScalingApi.h>
#pragma comment(lib, "Shcore.lib")

// GPUI 0.2.2 assigns zero-based IDs in EnumDisplayMonitors callback order.
// Resolve either direction without comparing overlapping logical rectangles.
typedef struct {
    HMONITOR handle;
    uint32_t id;
    uint32_t next;
} PanelMonitor;

static BOOL CALLBACK find_panel_monitor(HMONITOR monitor, HDC dc, LPRECT rect, LPARAM data) {
    PanelMonitor *query = (PanelMonitor *)data;
    uint32_t id = query->next++;
    (void)dc;
    (void)rect;
    if (monitor != query->handle && id != query->id) return TRUE;
    query->handle = monitor;
    query->id = id;
    return FALSE;
}

uint32_t openless_panel_display(int foreground) {
    PanelMonitor query = { NULL, UINT32_MAX, 0 };
    HWND window = foreground ? GetForegroundWindow() : NULL;
    if (window) query.handle = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
    if (!query.handle) {
        POINT point;
        if (!GetCursorPos(&point)) return UINT32_MAX;
        query.handle = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
    }
    EnumDisplayMonitors(NULL, NULL, find_panel_monitor, (LPARAM)&query);
    return query.id;
}

float openless_panel_scale(uint32_t id) {
    PanelMonitor query = { NULL, id, 0 };
    UINT x, y;
    EnumDisplayMonitors(NULL, NULL, find_panel_monitor, (LPARAM)&query);
    if (!query.handle || FAILED(GetDpiForMonitor(query.handle, MDT_EFFECTIVE_DPI, &x, &y))) {
        return 0.0f;
    }
    return (float)x / USER_DEFAULT_SCREEN_DPI;
}

int openless_panel_work_area(uint32_t id, float *x, float *y, float *w, float *h) {
    PanelMonitor query = { NULL, id, 0 };
    EnumDisplayMonitors(NULL, NULL, find_panel_monitor, (LPARAM)&query);
    if (!query.handle) return 0;
    MONITORINFO info;
    info.cbSize = sizeof(info);
    if (!GetMonitorInfoW(query.handle, &info)) return 0;
    UINT dpi_x = 96, dpi_y = 96;
    float scale = 1.0f;
    if (SUCCEEDED(GetDpiForMonitor(query.handle, MDT_EFFECTIVE_DPI, &dpi_x, &dpi_y)) && dpi_x > 0) {
        scale = (float)dpi_x / 96.0f;
    }
    *x = (float)info.rcWork.left / scale;
    *y = (float)info.rcWork.top / scale;
    *w = (float)(info.rcWork.right - info.rcWork.left) / scale;
    *h = (float)(info.rcWork.bottom - info.rcWork.top) / scale;
    return 1;
}

void openless_panel_show_at(HWND window, int x, int y, int width, int height) {
    LONG_PTR style = GetWindowLongPtrW(window, GWL_EXSTYLE);
    SetWindowLongPtrW(window, GWL_EXSTYLE,
        (style | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT) & ~WS_EX_APPWINDOW);
    UINT flags = SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW;
    if (width <= 0 || height <= 0) {
        flags |= SWP_NOMOVE | SWP_NOSIZE;
    } else {
        // Moving a hidden HWND to a different DPI can synchronously cause
        // GPUI to apply WM_DPICHANGED's suggested rect. Settle it before show.
        SetWindowPos(window, NULL, x, y, width, height, SWP_NOACTIVATE | SWP_NOZORDER);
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
