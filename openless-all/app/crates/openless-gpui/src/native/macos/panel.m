#import <AppKit/AppKit.h>

void openless_panel_show(void *rawView) {
    NSWindow *window = [(__bridge NSView *)rawView window];
    window.hidesOnDeactivate = NO;
    window.canHide = NO;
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

void openless_drag_titlebar(void *rawView) {
    NSWindow *window = [(__bridge NSView *)rawView window];
    NSEvent *event = NSApp.currentEvent;
    if (event.type == NSEventTypeLeftMouseDown && event.window == window && event.clickCount == 1) {
        [window performWindowDragWithEvent:event];
    }
}

#import <ServiceManagement/ServiceManagement.h>

// Return the effective state, including changes made in System Settings.
int openless_login_item(const char *identity, int requested) {
    @autoreleasepool {
        NSString *expected = [NSString stringWithUTF8String:identity];
        if (![NSBundle.mainBundle.bundleIdentifier isEqualToString:expected]) return -1;
        if (@available(macOS 13.0, *)) {
            SMAppService *service = SMAppService.mainAppService;
            NSError *error = nil;
            if (requested == 1 && service.status == SMAppServiceStatusNotRegistered) {
                if (![service registerAndReturnError:&error]) return -2;
            } else if (requested == 0 && (service.status == SMAppServiceStatusEnabled ||
                                         service.status == SMAppServiceStatusRequiresApproval)) {
                if (![service unregisterAndReturnError:&error]) return -2;
            }
            switch (service.status) {
                case SMAppServiceStatusEnabled: return 1;
                case SMAppServiceStatusNotRegistered: return 0;
                case SMAppServiceStatusRequiresApproval: return requested < 0 ? 0 : -3;
                case SMAppServiceStatusNotFound: return requested <= 0 ? 0 : -1;
                default: return -1;
            }
        }
        return -1;
    }
}
