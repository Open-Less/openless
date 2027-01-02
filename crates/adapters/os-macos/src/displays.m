#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>

typedef struct {
    uint32_t id;
    bool cursor;
    double bounds[4];
} OLScreen;

static void copy_bounds(CGRect rect, double *out) {
    out[0] = CGRectGetMinX(rect);
    out[1] = CGRectGetMinY(rect);
    out[2] = CGRectGetMaxX(rect);
    out[3] = CGRectGetMaxY(rect);
}

size_t ol_screens(OLScreen *out, size_t capacity, bool cursor) {
    if (!NSThread.isMainThread) return 0;
    NSArray<NSScreen *> *screens = NSScreen.screens;
    if (!out) return screens.count;
    NSPoint point = cursor ? NSEvent.mouseLocation : NSZeroPoint;
    size_t count = MIN(screens.count, capacity);
    for (size_t i = 0; i < count; ++i) {
        NSScreen *screen = screens[i];
        out[i].id = [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
        out[i].cursor = cursor && NSPointInRect(point, screen.frame);
        copy_bounds(CGDisplayBounds(out[i].id), out[i].bounds);
    }
    return count;
}

int32_t ol_frontmost_pid(void) {
    return NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
}

// Only inspect geometry. Window names, pixels and AX access are unnecessary.
bool ol_foreground_bounds(int32_t pid, double *out) {
    @autoreleasepool {
        NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
            kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
            kCGNullWindowID));
        for (NSDictionary *entry in windows) {
            if ([entry[(id)kCGWindowOwnerPID] intValue] != pid ||
                [entry[(id)kCGWindowLayer] intValue] != 0) continue;
            CGRect rect;
            if (CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)entry[(id)kCGWindowBounds], &rect)
                && !CGRectIsEmpty(rect)) {
                copy_bounds(rect, out);
                return true;
            }
        }
    }
    return false;
}
