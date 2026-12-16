#import <AppKit/AppKit.h>
#import <objc/runtime.h>

// GPUI's text input view is already the first responder. Give AccessKit
// its own unobserved view before it is attached to the window.
@interface OLAccessibilityView : NSView
@end

@implementation OLAccessibilityView
- (NSView *)hitTest:(NSPoint)point { return nil; }
- (BOOL)acceptsFirstResponder { return NO; }
- (BOOL)isFlipped { return YES; }
@end

void *ol_access_create(void *parent) {
    NSView *view = (__bridge NSView *)parent;
    NSView *surface = [[OLAccessibilityView alloc] initWithFrame:view.bounds];
    surface.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    return (__bridge_retained void *)surface;
}

// AppKit asks its first responder for the focused accessibility element.
// Keep the text input responder and route only that query to our subtree.
static id ol_focused_element(NSView *view, SEL selector) {
    for (NSView *child in view.subviews) {
        if ([child isKindOfClass:OLAccessibilityView.class]) {
            id focused = child.accessibilityFocusedUIElement;
            if (focused) return focused;
        }
    }
    IMP inherited = class_getMethodImplementation(NSView.class, selector);
    return ((id (*)(id, SEL))inherited)(view, selector);
}

void ol_access_attach(void *parent, void *surface) {
    NSView *view = (__bridge NSView *)parent;
    Class gpui = NSClassFromString(@"GPUIView");
    if (gpui && [view isKindOfClass:gpui]) {
        SEL selector = @selector(accessibilityFocusedUIElement);
        Method inherited = class_getInstanceMethod(NSView.class, selector);
        if (inherited) {
            class_addMethod(gpui, selector, (IMP)ol_focused_element, method_getTypeEncoding(inherited));
        }
    }
    [view addSubview:(__bridge_transfer NSView *)surface];
}
