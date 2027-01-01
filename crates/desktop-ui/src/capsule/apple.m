#import <AppKit/AppKit.h>
#import <objc/runtime.h>

static char inputKey;
static char dockWindowKey;
static char dockObserverKey;

static void ol_sync_dock_policy(void) {
    BOOL hasDockWindow = NO;
    for (NSWindow *window in NSApp.windows) {
        if (!objc_getAssociatedObject(window, &dockWindowKey)) continue;
        if (window.isVisible || window.isMiniaturized) {
            hasDockWindow = YES;
            break;
        }
    }
    NSApplicationActivationPolicy desired = hasDockWindow
        ? NSApplicationActivationPolicyRegular
        : NSApplicationActivationPolicyAccessory;
    if (NSApp.activationPolicy != desired) {
        [NSApp setActivationPolicy:desired];
    }
}

void ol_set_dock_visible(bool visible) {
    NSApplicationActivationPolicy desired = visible
        ? NSApplicationActivationPolicyRegular
        : NSApplicationActivationPolicyAccessory;
    if (NSApp.activationPolicy != desired) {
        [NSApp setActivationPolicy:desired];
    }
    if (visible) {
        [NSApp activateIgnoringOtherApps:YES];
    }
}

void ol_register_dock_window(void *raw) {
    NSView *view = (__bridge NSView *)raw;
    NSWindow *window = view.window;
    if (!window) return;
    objc_setAssociatedObject(window, &dockWindowKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    if (!objc_getAssociatedObject(window, &dockObserverKey)) {
        id token = [NSNotificationCenter.defaultCenter
            addObserverForName:NSWindowWillCloseNotification
                        object:window
                         queue:NSOperationQueue.mainQueue
                    usingBlock:^(NSNotification *note) {
                        NSWindow *closing = note.object;
                        if (closing) {
                            objc_setAssociatedObject(closing, &dockWindowKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
                            id observer = objc_getAssociatedObject(closing, &dockObserverKey);
                            if (observer) {
                                [NSNotificationCenter.defaultCenter removeObserver:observer];
                                objc_setAssociatedObject(closing, &dockObserverKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
                            }
                        }
                        dispatch_async(dispatch_get_main_queue(), ^{
                            ol_sync_dock_policy();
                        });
                    }];
        objc_setAssociatedObject(window, &dockObserverKey, token, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    ol_set_dock_visible(true);
}

bool ol_update_main_minimum(void *raw, double width, double height) {
    NSWindow *window = ((__bridge NSView *)raw).window;
    NSSize minimum = NSMakeSize(width, height);
    if (!window || NSEqualSizes(window.contentMinSize, minimum)) return false;
    window.contentMinSize = minimum;
    return true;
}

void ol_present_main_window(void *raw) {
    NSView *view = (__bridge NSView *)raw;
    NSWindow *window = view.window;
    if (!window) return;
    ol_register_dock_window(raw);
    if (NSApp.isHidden) {
        [NSApp unhide:nil];
    }
    if (window.isMiniaturized) {
        [window deminiaturize:nil];
    }
    [NSApp activateIgnoringOtherApps:YES];
    [window makeKeyAndOrderFront:nil];
    __weak NSWindow *weakWindow = window;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *strong = weakWindow;
        if (!strong || !objc_getAssociatedObject(strong, &dockWindowKey)) return;
        [NSApp activateIgnoringOtherApps:YES];
        [strong makeKeyAndOrderFront:nil];
    });
}

void ol_set_app_appearance(int8_t mode) {
    NSAppearance *appearance = nil;
    if (mode == 1) {
        appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    } else if (mode == 2) {
        appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    }
    BOOL same = (NSApp.appearance == nil && appearance == nil) ||
        (NSApp.appearance != nil && appearance != nil &&
         [NSApp.appearance.name isEqualToString:appearance.name]);
    if (!same) {
        NSApp.appearance = appearance;
    }
}

@interface OLPanelInput : NSObject
@property(nonatomic,weak) NSWindow *window;
@property(nonatomic,strong) id globalMouse;
@property(nonatomic,strong) id localMouse;
@property(nonatomic,strong) NSArray<NSValue *> *regions;
- (void)invalidate;
@end

@implementation OLPanelInput
- (void)update {
    NSWindow *window = self.window;
    if (!window || !window.isVisible || window.alphaValue <= 0.0 || self.regions.count == 0) {
        if (window && !window.ignoresMouseEvents) window.ignoresMouseEvents = YES;
        return;
    }
    NSPoint point = [window convertPointFromScreen:NSEvent.mouseLocation];
    point.y = window.frame.size.height - point.y;
    BOOL accepts = NO;
    for (NSValue *rect in self.regions) {
        if (NSPointInRect(point, rect.rectValue)) { accepts = YES; break; }
    }
    if (window.ignoresMouseEvents == accepts) window.ignoresMouseEvents = !accepts;
}
- (void)invalidate {
    if (_globalMouse) {
        [NSEvent removeMonitor:_globalMouse];
        _globalMouse = nil;
    }
    if (_localMouse) {
        [NSEvent removeMonitor:_localMouse];
        _localMouse = nil;
    }
    _regions = nil;
    _window = nil;
}
- (void)dealloc {
    [self invalidate];
}
@end

static NSScreen *ol_screen_for_display(uint32_t display) {
    for (NSScreen *screen in NSScreen.screens) {
        if ([screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue] == display) {
            return screen;
        }
    }
    return nil;
}

static void ol_panel_configure(NSWindow *window) {
    window.opaque = NO;
    window.backgroundColor = NSColor.clearColor;
    window.hasShadow = NO;
    window.hidesOnDeactivate = NO;
    window.movable = NO;
    window.animationBehavior = NSWindowAnimationBehaviorNone;
    window.ignoresMouseEvents = YES;
    window.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle |
        NSWindowCollectionBehaviorStationary;
    if ([window isKindOfClass:NSPanel.class]) {
        ((NSPanel *)window).becomesKeyOnlyIfNeeded = YES;
    }
}

static void ol_panel_clear_input(NSWindow *window) {
    window.ignoresMouseEvents = YES;
    OLPanelInput *input = objc_getAssociatedObject(window, &inputKey);
    if (input) {
        [input invalidate];
        objc_setAssociatedObject(window, &inputKey, nil, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
}

static BOOL ol_place_window_on_display(NSWindow *window, uint32_t display, double x, double y, double w, double h) {
    if (w <= 0.0 || h <= 0.0) return NO;
    NSScreen *screen = ol_screen_for_display(display);
    if (!screen) return NO;
    NSRect frame = screen.frame;
    NSPoint origin = NSMakePoint(NSMinX(frame) + x, NSMaxY(frame) - y - h);
    NSSize targetSize = NSMakeSize(w, h);
    if (NSEqualSizes(window.frame.size, targetSize)) {
        [window setFrameOrigin:origin];
    } else {
        [window setFrame:NSMakeRect(origin.x, origin.y, targetSize.width, targetSize.height) display:NO];
    }
    return YES;
}

void ol_panel_prepare(void *raw) {
    NSView *view = (__bridge NSView *)raw;
    NSWindow *window = view.window;
    if (!window) return;
    ol_panel_configure(window);
    [window orderFrontRegardless];
}

bool ol_panel_prepare_deferred(void *raw, uint32_t display, double x, double y, double w, double h) {
    NSView *view = (__bridge NSView *)raw;
    NSWindow *window = view.window;
    if (!window) return false;
    ol_panel_configure(window);
    ol_panel_clear_input(window);
    if (!ol_place_window_on_display(window, display, x, y, w, h)) return false;
    // Keep the panel invisible until GPUI draws and presents the fresh frame so neither
    // uninitialized window chrome nor a prior reused drawable can ever flash on screen.
    window.alphaValue = 0.0;
    [window orderFrontRegardless];
    return true;
}

void ol_panel_reveal(void *raw) {
    NSView *view = (__bridge NSView *)raw;
    NSWindow *window = view.window;
    if (!window || !window.isVisible) return;
    window.alphaValue = 1.0;
    OLPanelInput *input = objc_getAssociatedObject(window, &inputKey);
    if (input) [input update];
}

void ol_panel_park(void *raw) {
    NSView *view = (__bridge NSView *)raw;
    NSWindow *window = view.window;
    if (!window) return;
    ol_panel_clear_input(window);
    window.alphaValue = 0.0;
    [window orderOut:nil];
}

double ol_panel_display_scale(uint32_t display) {
    NSScreen *screen = ol_screen_for_display(display);
    return screen ? (double)screen.backingScaleFactor : 0.0;
}

void ol_panel_regions(void *raw, const float *rects, size_t count) {
    NSView *view = (__bridge NSView *)raw;
    NSWindow *window = view.window;
    if (!window) return;
    if (count == 0) {
        ol_panel_clear_input(window);
        return;
    }
    OLPanelInput *input = objc_getAssociatedObject(window, &inputKey);
    if (!input) {
        input = [OLPanelInput new];
        input.window = window;
        __weak OLPanelInput *weak = input;
        input.globalMouse = [NSEvent addGlobalMonitorForEventsMatchingMask:NSEventMaskMouseMoved
            handler:^(NSEvent *event) { (void)event; [weak update]; }];
        input.localMouse = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskMouseMoved
            handler:^NSEvent *(NSEvent *event) { [weak update]; return event; }];
        objc_setAssociatedObject(window, &inputKey, input, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    NSMutableArray *regions = [NSMutableArray arrayWithCapacity:count];
    for (size_t index = 0; index < count; index++) {
        const float *p = rects + index * 4;
        [regions addObject:[NSValue valueWithRect:NSMakeRect(p[0], p[1], p[2], p[3])]];
    }
    input.regions = regions;
    [input update];
}

uint32_t ol_panel_display(bool foreground) {
    if (foreground) {
        pid_t pid = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
        NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
            kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
        for (NSDictionary *info in windows) {
            if ([info[(id)kCGWindowOwnerPID] intValue] != pid ||
                [info[(id)kCGWindowLayer] intValue] != 0) continue;
            CGRect rect;
            if (!CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)info[(id)kCGWindowBounds], &rect)) continue;
            CGDirectDisplayID display;
            uint32_t count = 0;
            if (!CGGetDisplaysWithPoint(CGPointMake(CGRectGetMidX(rect),CGRectGetMidY(rect)),1,&display,&count) && count)
                return display;
        }
    }
    NSPoint cursor = NSEvent.mouseLocation;
    for (NSScreen *screen in NSScreen.screens)
        if (NSPointInRect(cursor,screen.frame)) return [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
    return CGMainDisplayID();
}

bool ol_reduce_motion(void) {
    return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
}

uint64_t ol_modifier_flags(void) {
    return (uint64_t)NSApp.currentEvent.modifierFlags;
}

bool ol_panel_work_area(uint32_t display, double *out) {
    NSScreen *screen = ol_screen_for_display(display);
    if (!screen) return false;
    NSRect frame = screen.frame;
    NSRect work = screen.visibleFrame;
    if (NSIsEmptyRect(work)) return false;
    out[0] = NSMinX(work) - NSMinX(frame);
    out[1] = NSMaxY(frame) - NSMaxY(work);
    out[2] = NSWidth(work);
    out[3] = NSHeight(work);
    return true;
}
