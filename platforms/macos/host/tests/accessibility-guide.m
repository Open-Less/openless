#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <assert.h>
#include <math.h>
#import "../src/accessibility_guide_macos.m"

int main(int argc, const char **argv) {
    @autoreleasepool {
        NSRect visible = NSMakeRect(0, 0, 1440, 900);
        NSRect settings = NSMakeRect(100, 400, 700, 400);
        NSSize size = NSMakeSize(420, 136);
        NSRect frame = OLGuideFrame(settings, visible, size);
        assert(fabs(NSMidX(frame) - NSMidX(settings)) < .01);
        assert(fabs(NSMaxY(frame) + 8 - NSMinY(settings)) < .01);
        assert(NSContainsRect(visible, frame));
        frame = OLGuideFrame(NSMakeRect(10, 10, 700, 500), visible, size);
        assert(NSContainsRect(visible, frame));
        assert(NSMinY(frame) == 518);
        NSRect secondary = NSMakeRect(-1920, -100, 1920, 1080);
        assert(NSContainsRect(secondary, OLGuideFrame(NSMakeRect(-1800, 250, 800, 700), secondary, size)));
        NSRect converted = OLGuideAppKitRect(CGRectMake(200, 100, 700, 800), 1112);
        assert(converted.origin.y == 212);
        assert((OLGuideStyle & NSWindowStyleMaskNonactivatingPanel) != 0);
        assert((OLGuideStyle & (NSWindowStyleMaskClosable | NSWindowStyleMaskTitled)) == 0);
        assert((OLGuideCollectionBehavior & NSWindowCollectionBehaviorCanJoinAllSpaces) == 0);
        assert((OLGuideCollectionBehavior & NSWindowCollectionBehaviorFullScreenAuxiliary) == 0);
        assert(OLGuideSteps(YES).count == 3 && OLGuideSteps(NO).count == 3);
        for (NSArray *steps in @[OLGuideSteps(YES), OLGuideSteps(NO)]) {
            for (NSString *step in steps) {
                assert(![step.lowercaseString containsString:@"drag"] && ![step containsString:@"拖"]);
            }
        }
        assert(!OLCanRemoveGrant(nil, @"old", NO, NO, YES));
        assert(!OLCanRemoveGrant(@"new", @"old", YES, NO, YES));
        assert(!OLCanRemoveGrant(@"new", @"old", NO, YES, YES));
        assert(!OLCanRemoveGrant(@"new", nil, NO, NO, NO));
        assert(!OLCanRemoveGrant(@"same", @"same", NO, NO, NO));
        assert(OLCanRemoveGrant(@"new", @"old", NO, NO, NO));
        assert(OLCanRemoveGrant(@"new", nil, NO, NO, YES));
        if (argc > 1) {
            [NSApplication sharedApplication];
            NSApp.activationPolicy = NSApplicationActivationPolicyAccessory;
            __weak NSWindow *closed;
            @autoreleasepool {
                OLAccessibilityGuideController *controller = [[OLAccessibilityGuideController alloc] initWithApplicationURL:[NSURL fileURLWithPath:@"/Applications/OpenLess.app"]];
                closed = controller.window;
                assert((controller.window.styleMask & NSWindowStyleMaskNonactivatingPanel) != 0);
                assert(![controller.window canBecomeKeyWindow] && ![controller.window canBecomeMainWindow]);
                assert([controller.window.contentView isKindOfClass:OLGuideBackground.class]);
                assert(controller.window.frame.size.width == 462 && controller.window.frame.size.height == 205);
                assert([controller.window standardWindowButton:NSWindowCloseButton] == nil);
                assert(controller.window.contentView.subviews.count == 10);
                assert(controller.repair.action == @selector(repairAccess:));
                assert(!controller.armed && !controller.closing);
                for (NSAppearanceName name in @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) {
                    NSApp.appearance = [NSAppearance appearanceNamed:name];
                    [controller applyApplicationAppearance];
                    assert([controller.window.appearance.name isEqualToString:name]);
                    [controller.window.contentView layoutSubtreeIfNeeded];
                    [controller.window.effectiveAppearance performAsCurrentDrawingAppearance:^{
                        NSTextField *label = (NSTextField *)controller.window.contentView.subviews.firstObject;
                        NSColor *text = [label.textColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                        NSColor *background = [NSColor.windowBackgroundColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                        assert(fabs(text.redComponent - background.redComponent) > .5);
                        NSView *view = controller.window.contentView;
                        NSBitmapImageRep *bitmap = [view bitmapImageRepForCachingDisplayInRect:view.bounds];
                        [view cacheDisplayInRect:view.bounds toBitmapImageRep:bitmap];
                        assert([bitmap colorAtX:100 y:100].alphaComponent > .98);
                        NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                        NSString *file = [[NSString stringWithUTF8String:argv[1]] stringByAppendingPathComponent:[name stringByAppendingString:@".png"]];
                        assert([png writeToFile:file atomically:YES]);
                    }];
                }
                NSApp.appearance = nil;
                [controller applyApplicationAppearance];
                assert(controller.window.appearance == nil);
                NSTimer *timer = [NSTimer scheduledTimerWithTimeInterval:1 repeats:YES block:^(NSTimer *value) { (void)value; }];
                controller.timer = timer;
                [controller close];
                [controller close];
                assert(controller.closing);
                assert(!timer.valid && controller.window == nil && controller.timer == nil);
            }
            assert(closed == nil);
        }
        puts(argc > 1 ? "Accessibility guide: geometry, app appearance, scoped instructions, safe repair policy and window/timer cleanup passed" : "Accessibility guide: anchoring, display bounds and window flags passed");
    }
    return 0;
}
