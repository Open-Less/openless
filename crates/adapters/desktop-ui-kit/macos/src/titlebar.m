#import <AppKit/AppKit.h>

bool ol_window_visible(void *view, bool visible) {
    if (!NSThread.isMainThread || !view) return false;
    NSWindow *window = ((__bridge NSView *)view).window;
    if (!window) return false;
    if (visible) [window orderFront:nil];
    else [window orderOut:nil];
    return true;
}

void ol_titlebar_drag(void *view) {
    if (!NSThread.isMainThread || !view) return;
    NSWindow *window = ((__bridge NSView *)view).window;
    NSEvent *event = NSApp.currentEvent;
    if (window && event.window == window && event.type == NSEventTypeLeftMouseDown) {
        [window performWindowDragWithEvent:event];
    }
}

void ol_application_menu(void) {
    if (!NSThread.isMainThread || !NSApp) return;
    NSMenu *bar = [[NSMenu alloc] init];
    NSMenu *app = [[NSMenu alloc] initWithTitle:@"OpenLess"];
    [bar addItemWithTitle:@"OpenLess" action:nil keyEquivalent:@""].submenu = app;
    [app addItemWithTitle:@"About OpenLess" action:@selector(orderFrontStandardAboutPanel:) keyEquivalent:@""];
    [app addItem:NSMenuItem.separatorItem];
    [app addItemWithTitle:@"Hide OpenLess" action:@selector(hide:) keyEquivalent:@"h"];
    [app addItemWithTitle:@"Hide Others" action:@selector(hideOtherApplications:) keyEquivalent:@"h"].keyEquivalentModifierMask =
        NSEventModifierFlagOption | NSEventModifierFlagCommand;
    [app addItemWithTitle:@"Show All" action:@selector(unhideAllApplications:) keyEquivalent:@""];
    [app addItem:NSMenuItem.separatorItem];
    [app addItemWithTitle:@"Quit OpenLess" action:@selector(terminate:) keyEquivalent:@"q"];
    NSMenu *window = [[NSMenu alloc] initWithTitle:@"Window"];
    [bar addItemWithTitle:@"Window" action:nil keyEquivalent:@""].submenu = window;
    [window addItemWithTitle:@"Close" action:@selector(performClose:) keyEquivalent:@"w"];
    [window addItemWithTitle:@"Minimize" action:@selector(performMiniaturize:) keyEquivalent:@"m"];
    [window addItemWithTitle:@"Zoom" action:@selector(performZoom:) keyEquivalent:@""];
    NSApp.mainMenu = bar;
    NSApp.windowsMenu = window;
}
