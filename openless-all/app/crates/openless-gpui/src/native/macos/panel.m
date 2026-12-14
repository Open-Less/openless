#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>

void openless_panel_show(void *rawView) {
    NSWindow *window = [(__bridge NSView *)rawView window];
    if (!window) return;
    NSWindowStyleMask mask = (window.styleMask & ~NSWindowStyleMaskTitled) | NSWindowStyleMaskBorderless;
    if ([window isKindOfClass:[NSPanel class]]) {
        mask |= NSWindowStyleMaskNonactivatingPanel;
        NSPanel *panel = (NSPanel *)window;
        panel.floatingPanel = YES;
        panel.becomesKeyOnlyIfNeeded = YES;
    }
    if (window.styleMask != mask) {
        window.styleMask = mask;
    }
    window.backgroundColor = [NSColor clearColor];
    window.animationBehavior = NSWindowAnimationBehaviorNone;
    window.hidesOnDeactivate = NO;
    window.canHide = NO;
    if (!window.isVisible) {
        window.ignoresMouseEvents = YES;
    }
    window.level = NSStatusWindowLevel;
    window.hasShadow = NO;
    window.opaque = NO;
    window.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                                NSWindowCollectionBehaviorStationary |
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

static CGDirectDisplayID screen_id(NSScreen *screen) {
    NSNumber *number = screen.deviceDescription[@"NSScreenNumber"];
    return number.unsignedIntValue;
}

static CGDirectDisplayID foreground_display(NSArray<NSScreen *> *screens) {
    pid_t pid = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
    if (pid <= 0) return 0;
    NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    // WindowServer returns front-to-back order. Use the largest overlap of
    // the frontmost normal window, in Quartz coordinates on both sides.
    for (NSDictionary *info in windows) {
        if ([info[(__bridge NSString *)kCGWindowOwnerPID] intValue] != pid ||
            [info[(__bridge NSString *)kCGWindowLayer] intValue] != 0) continue;
        NSDictionary *bounds = info[(__bridge NSString *)kCGWindowBounds];
        CGRect frame;
        if (!bounds || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)bounds, &frame)) continue;
        CGFloat largest = 0;
        CGDirectDisplayID best = 0;
        for (NSScreen *screen in screens) {
            CGDirectDisplayID display = screen_id(screen);
            CGRect overlap = CGRectIntersection(frame, CGDisplayBounds(display));
            CGFloat area = overlap.size.width * overlap.size.height;
            if (area > largest) {
                largest = area;
                best = display;
            }
        }
        if (best) return best;
    }
    return 0;
}

uint32_t openless_panel_display(int foreground) {
    NSArray<NSScreen *> *screens = NSScreen.screens;
    if (foreground) {
        CGDirectDisplayID display = foreground_display(screens);
        if (display) return display;
    }
    NSPoint point = NSEvent.mouseLocation;
    for (NSScreen *screen in screens) {
        if (NSPointInRect(point, screen.frame)) return screen_id(screen);
    }
    return screen_id(NSScreen.mainScreen);
}

// Returns the display-local top-left work area (visibleFrame excluding Dock & menu bar),
// matching GPUI's display-local top-left coordinate space for WindowOptions::window_bounds.
int openless_panel_work_area(uint32_t display_id, float *x, float *y, float *w, float *h) {
    NSScreen *target = nil;
    for (NSScreen *screen in NSScreen.screens) {
        if (screen_id(screen) == display_id) {
            target = screen;
            break;
        }
    }
    if (!target) target = NSScreen.mainScreen;
    if (!target) return 0;
    NSRect frame = target.frame;
    NSRect visible = target.visibleFrame;
    *x = (float)(visible.origin.x - frame.origin.x);
    *y = (float)((frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height));
    *w = (float)visible.size.width;
    *h = (float)visible.size.height;
    return 1;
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
