#import <AppKit/AppKit.h>

void openless_panel_show(void *rawView) {
    NSWindow *window = [(__bridge NSView *)rawView window];
    window.hidesOnDeactivate = NO;
    window.ignoresMouseEvents = YES;
    window.level = NSStatusWindowLevel;
    window.hasShadow = NO;
    window.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                                NSWindowCollectionBehaviorFullScreenAuxiliary;
    [window orderFrontRegardless];
}

void openless_panel_pointer(void *rawView, float *x, float *y) {
    NSView *view = (__bridge NSView *)rawView;
    NSPoint point = [view convertPoint:view.window.mouseLocationOutsideOfEventStream fromView:nil];
    *x = point.x;
    *y = view.isFlipped ? point.y : NSHeight(view.bounds) - point.y;
}

void openless_panel_input(void *rawView, int enabled) {
    NSWindow *window = [(__bridge NSView *)rawView window];
    if (window.ignoresMouseEvents == !!enabled) window.ignoresMouseEvents = !enabled;
}

void openless_order_out(void *rawView) {
    [[(__bridge NSView *)rawView window] orderOut:nil];
}

void openless_panel_screen(float *x, float *y) {
    NSPoint point = NSEvent.mouseLocation;
    *x = point.x;
    *y = NSMaxY(NSScreen.screens.firstObject.frame) - point.y;
}
