#import <AppKit/AppKit.h>

void ol_titlebar_drag(void *view) {
    if (!NSThread.isMainThread || !view) return;
    NSWindow *window = ((__bridge NSView *)view).window;
    NSEvent *event = NSApp.currentEvent;
    if (window && event.window == window && event.type == NSEventTypeLeftMouseDown) {
        [window performWindowDragWithEvent:event];
    }
}
