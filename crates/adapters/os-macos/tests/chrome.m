// Linked only into the hidden UI kit probe. Compare with AppKit on this OS and display.
#import <AppKit/AppKit.h>

static NSRect buttonRect(NSWindow *window, NSWindowButton kind) {
    NSButton *button = [window standardWindowButton:kind];
    if (!button || button.hidden) exit(2);
    NSRect rect = [button convertRect:button.bounds toView:nil];
    rect.origin.y = NSHeight(window.frame) - NSMaxY(rect);
    return rect;
}

static void inspectChrome(void) {
    for (NSWindow *window in NSApp.windows) {
        if (![window.title isEqualToString:@"OpenLess"]) continue;
        if (window.visible || window.keyWindow) exit(3);
        NSWindowStyleMask mask = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable |
            NSWindowStyleMaskResizable | NSWindowStyleMaskMiniaturizable;
        NSWindow *standard = [[NSWindow alloc] initWithContentRect:window.contentView.bounds
            styleMask:mask backing:NSBackingStoreBuffered defer:NO screen:window.screen];
        [standard.contentView.superview layoutSubtreeIfNeeded];
        [window.contentView.superview layoutSubtreeIfNeeded];
        for (NSUInteger i = NSWindowCloseButton; i <= NSWindowZoomButton; ++i) {
            NSRect actual = buttonRect(window, i), expected = buttonRect(standard, i);
            fprintf(stderr,"button %ld %s (AppKit %s)\n", (long)i,
                NSStringFromRect(actual).UTF8String, NSStringFromRect(expected).UTF8String);
            if (!NSEqualRects(actual, expected)) exit(4);
        }
        CGFloat top = NSHeight(window.frame) - NSMaxY(window.contentLayoutRect);
        CGFloat expected = NSHeight(standard.frame) - NSMaxY(standard.contentLayoutRect);
        if (top <= 0 || top != expected ||
            !NSEqualRects(window.contentView.safeAreaRect, standard.contentView.safeAreaRect)) exit(5);
        for (NSView *view in window.contentView.subviews) {
            if ([view isKindOfClass:NSVisualEffectView.class] && !view.hidden &&
                NSEqualSizes(view.frame.size, window.contentView.bounds.size)) {
                fprintf(stderr,"Native titlebar %.1f pt, safe area matches, vibrancy active\n",top);
                return;
            }
        }
        exit(6);
    }
    exit(7);
}

__attribute__((constructor)) static void scheduleProbe(void) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 100 * NSEC_PER_MSEC),
        dispatch_get_main_queue(), ^{ inspectChrome(); });
}
