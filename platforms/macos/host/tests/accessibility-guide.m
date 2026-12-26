#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <assert.h>
#include <math.h>
#import "../src/accessibility_guide_macos.m"

static void OLAssertNoticeFits(NSString *text, CGFloat width, CGFloat maxHeight) {
    NSTextField *probe = [NSTextField wrappingLabelWithString:text];
    probe.font = [NSFont systemFontOfSize:12];
    OLGuideConfigureNotice(probe, NO);
    probe.preferredMaxLayoutWidth = width;
    assert(OLGuideMeasureHeight(probe, width) <= maxHeight + 0.5);
}

static void OLAssertRepairFits(NSButton *repair, NSString *title) {
    NSButton *probe = [NSButton buttonWithTitle:title target:nil action:NULL];
    probe.bordered = repair.bordered;
    probe.bezelStyle = repair.bezelStyle;
    probe.controlSize = repair.controlSize;
    probe.font = repair.font;
    [probe sizeToFit];
    assert(repair.frame.size.width + 0.5 >= probe.frame.size.width);
    assert(repair.frame.size.height + 0.5 >= probe.frame.size.height);
}

static void OLAssertControllerCase(NSURL *appURL, BOOL scoped, BOOL chinese, BOOL granted,
                                   NSString *prefix, NSString *outputDir) {
    __weak NSWindow *closed = nil;
    @autoreleasepool {
        OLAccessibilityGuideController *controller =
            [[OLAccessibilityGuideController alloc] initWithApplicationURL:appURL
                                                                    scoped:scoped
                                                                   chinese:chinese
                                                                   granted:granted];
        closed = controller.window;
        NSView *content = controller.window.contentView;
        assert((controller.window.styleMask & NSWindowStyleMaskNonactivatingPanel) != 0);
        assert(![controller.window canBecomeKeyWindow] && ![controller.window canBecomeMainWindow]);
        assert([content isKindOfClass:OLGuideBackground.class]);
        assert(controller.window.frame.size.width == 462.0);
        if (!scoped && !chinese) {
            assert(controller.window.frame.size.height == 205.0);
        } else {
            assert(controller.window.frame.size.height >= 205.0);
        }
        assert([controller.window standardWindowButton:NSWindowCloseButton] == nil);
        assert(content.subviews.count == 10);
        assert(controller.repair.action == @selector(repairAccess:));
        assert(controller.repair.target == controller);
        assert(controller.repair.bordered == YES);
        assert(controller.repair.enabled == YES);
        assert(controller.repair.hidden == granted);
        assert(!controller.armed && !controller.closing);

        NSUInteger repairButtons = 0;
        for (NSView *subview in content.subviews) {
            assert(NSContainsRect(content.bounds, subview.frame));
            if ([subview isKindOfClass:NSButton.class] &&
                ((NSButton *)subview).action == @selector(repairAccess:)) {
                repairButtons += 1;
            }
        }
        assert(repairButtons == 1);

        for (NSUInteger i = 0; i < content.subviews.count; i++) {
            NSView *first = content.subviews[i];
            if (first.hidden) continue;
            for (NSUInteger j = i + 1; j < content.subviews.count; j++) {
                NSView *second = content.subviews[j];
                if (second.hidden) continue;
                assert(!NSIntersectsRect(first.frame, second.frame));
            }
        }

        NSTextField *title = (NSTextField *)content.subviews[0];
        NSButton *close = (NSButton *)content.subviews[1];
        assert([title isKindOfClass:NSTextField.class] && [close isKindOfClass:NSButton.class]);
        assert([title.stringValue containsString:@"OpenLess"]);
        NSSize titleNeed = [title.cell cellSizeForBounds:NSMakeRect(0.0, 0.0, CGFLOAT_MAX, CGFLOAT_MAX)];
        assert(titleNeed.width <= title.frame.size.width + 0.5);
        assert(titleNeed.height <= title.frame.size.height + 0.5);

        NSMutableString *joinedSteps = [NSMutableString string];
        CGFloat previousBottom = MIN(NSMinY(title.frame), NSMinY(close.frame));
        for (NSUInteger i = 0; i < 3; i++) {
            NSTextField *index = (NSTextField *)content.subviews[2 + i * 2];
            NSTextField *step = (NSTextField *)content.subviews[3 + i * 2];
            assert([index isKindOfClass:NSTextField.class] && [step isKindOfClass:NSTextField.class]);
            NSString *expectedNumber = [NSString stringWithFormat:@"%lu", (unsigned long)i + 1];
            assert([index.stringValue isEqualToString:expectedNumber]);
            assert(!step.usesSingleLineMode && step.cell.wraps && !step.cell.scrollable && !step.cell.truncatesLastVisibleLine);
            assert(step.lineBreakMode == NSLineBreakByWordWrapping && step.maximumNumberOfLines == 0);
            assert(OLGuideMeasureHeight(step, step.frame.size.width) <= step.frame.size.height + 0.5);
            assert(fabs(NSMaxY(index.frame) - NSMaxY(step.frame)) < 0.5);
            assert(NSMaxY(step.frame) <= previousBottom - 7.5);
            previousBottom = NSMinY(step.frame);
            [joinedSteps appendString:step.stringValue];
            [joinedSteps appendString:@"\n"];
        }
        assert([joinedSteps containsString:@"OpenLess"]);
        assert(![joinedSteps.lowercaseString containsString:@"drag"] && ![joinedSteps containsString:@"拖"]);
        assert(![joinedSteps.lowercaseString containsString:@"remove"] && ![joinedSteps containsString:@"移除"]);
        assert(![joinedSteps.lowercaseString containsString:@"reset"] && ![joinedSteps containsString:@"重置"]);
        if (scoped) {
            if (chinese) {
                assert([joinedSteps containsString:@"系统与 App 保护覆盖"]);
                assert([joinedSteps containsString:@"＋"]);
                assert([joinedSteps containsString:@"选取 App"]);
                assert([joinedSteps containsString:@"ⓘ"]);
                assert(![joinedSteps containsString:@"辅助功能"]);
            } else {
                assert([joinedSteps containsString:@"System & App Protection Override"]);
                assert([joinedSteps containsString:@"+"]);
                assert([joinedSteps containsString:@"Choose Apps"]);
                assert([joinedSteps containsString:@"ⓘ"]);
                assert(![joinedSteps containsString:@"Accessibility"]);
            }
        } else {
            if (chinese) {
                assert([joinedSteps containsString:@"隐私与安全性"]);
                assert([joinedSteps containsString:@"辅助功能"]);
                assert([joinedSteps containsString:@"＋"]);
                assert(![joinedSteps containsString:@"系统与 App 保护覆盖"]);
            } else {
                assert([joinedSteps containsString:@"Privacy & Security"]);
                assert([joinedSteps containsString:@"Accessibility"]);
                assert([joinedSteps containsString:@"+"]);
                assert(![joinedSteps containsString:@"System & App Protection Override"]);
            }
        }

        assert(controller.notice.usesSingleLineMode);
        assert(controller.notice.lineBreakMode == NSLineBreakByTruncatingMiddle);
        assert([controller.notice.stringValue isEqualToString:appURL.path]);
        assert(controller.footerY + controller.footerHeight <= previousBottom - 7.5);
        assert(OLGuideMeasureHeight(controller.notice, controller.notice.frame.size.width) <= controller.notice.frame.size.height + 0.5);
        NSSize pathNeed = [controller.notice.cell cellSizeForBounds:NSMakeRect(0.0, 0.0, CGFLOAT_MAX, CGFLOAT_MAX)];
        assert(pathNeed.width <= controller.notice.frame.size.width + 0.5);
        if (granted) {
            assert(fabs(controller.notice.frame.size.width - controller.fullNoticeWidth) < 0.5);
            assert(controller.notice.frame.size.width > controller.splitNoticeWidth + 50.0);
        } else {
            assert(fabs(controller.notice.frame.size.width - controller.splitNoticeWidth) < 0.5);
            assert(NSMaxX(controller.notice.frame) + 11.5 <= NSMinX(controller.repair.frame));
        }

        NSString *normalTitle = OLGuideRepairTitle(chinese, NO);
        NSString *confirmTitle = OLGuideRepairTitle(chinese, YES);
        assert(normalTitle.length > 0 && confirmTitle.length > 0 && ![normalTitle isEqualToString:confirmTitle]);
        assert([controller.repair.title isEqualToString:normalTitle]);
        assert([confirmTitle containsString:chinese ? @"确认" : @"Confirm"]);
        OLAssertRepairFits(controller.repair, normalTitle);
        OLAssertRepairFits(controller.repair, confirmTitle);
        OLAssertNoticeFits(OLGuideConfirmNotice(chinese), controller.splitNoticeWidth, controller.footerHeight);
        OLAssertNoticeFits(OLGuideCheckingNotice(chinese), controller.splitNoticeWidth, controller.footerHeight);
        OLAssertNoticeFits(OLGuideResultNotice(chinese, YES), controller.fullNoticeWidth, controller.footerHeight);
        OLAssertNoticeFits(OLGuideResultNotice(chinese, NO), controller.fullNoticeWidth, controller.footerHeight);

        NSTextField *firstStep = (NSTextField *)content.subviews[3];
        for (NSAppearanceName name in @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) {
            NSApp.appearance = [NSAppearance appearanceNamed:name];
            [controller applyApplicationAppearance];
            assert([controller.window.appearance.name isEqualToString:name]);
            [content layoutSubtreeIfNeeded];
            [controller.window.effectiveAppearance performAsCurrentDrawingAppearance:^{
                NSColor *background = [NSColor.windowBackgroundColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                NSColor *titleText = [title.textColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                NSColor *stepText = [firstStep.textColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
                assert(fabs(titleText.redComponent - background.redComponent) > .5);
                assert(fabs(stepText.redComponent - background.redComponent) > .5);
                NSBitmapImageRep *bitmap = [content bitmapImageRepForCachingDisplayInRect:content.bounds];
                [content cacheDisplayInRect:content.bounds toBitmapImageRep:bitmap];
                assert([bitmap colorAtX:100 y:100].alphaComponent > .98);
                NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                if (!granted) {
                    NSString *file = [outputDir stringByAppendingPathComponent:[NSString stringWithFormat:@"%@-%@.png", prefix, name]];
                    assert([png writeToFile:file atomically:YES]);
                    if (!scoped && !chinese) {
                        NSString *legacyFile = [outputDir stringByAppendingPathComponent:[name stringByAppendingString:@".png"]];
                        assert([png writeToFile:legacyFile atomically:YES]);
                    }
                } else if (scoped && chinese) {
                    NSString *grantedFile = [outputDir stringByAppendingPathComponent:[NSString stringWithFormat:@"%@-granted-%@.png", prefix, name]];
                    assert([png writeToFile:grantedFile atomically:YES]);
                }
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
        NSArray<NSArray *> *stepSets = @[
            OLGuideSteps(YES, NO),
            OLGuideSteps(YES, YES),
            OLGuideSteps(NO, NO),
            OLGuideSteps(NO, YES),
        ];
        for (NSArray<NSString *> *steps in stepSets) {
            assert(steps.count == 3);
            for (NSString *step in steps) {
                assert(![step.lowercaseString containsString:@"drag"] && ![step containsString:@"拖"]);
            }
        }
        NSString *older = OLGrantBuildIdentity(@"2.0.5", @"2.0.5-Beta.3");
        NSString *newer = OLGrantBuildIdentity(@"2.0.5", @"2.0.5-Beta.4");
        assert(OLGrantBuildIdentity(nil, @"2.0.5-Beta.4") == nil);
        assert([OLGrantBuildIdentity(@"42", nil) isEqualToString:@"42"]);
        assert([OLGrantBuildIdentity(@"42", @"42") isEqualToString:@"42"]);
        assert(OLCanRemoveGrant(newer, older, NO, NO, NO));
        assert(!OLCanRemoveGrant(newer, newer, NO, NO, NO));
        assert(!OLCanRemoveGrant(newer, older, YES, NO, NO));
        assert(!OLCanRemoveGrant(newer, older, NO, YES, NO));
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
            NSURL *appURL = [NSURL fileURLWithPath:@"/Applications/OpenLess.app"];
            NSString *outputDir = [NSString stringWithUTF8String:argv[1]];
            NSArray<NSDictionary *> *cases = @[
                @{@"scoped": @NO, @"chinese": @NO, @"prefix": @"legacy-en"},
                @{@"scoped": @NO, @"chinese": @YES, @"prefix": @"legacy-zh"},
                @{@"scoped": @YES, @"chinese": @NO, @"prefix": @"scoped-en"},
                @{@"scoped": @YES, @"chinese": @YES, @"prefix": @"scoped-zh"},
            ];
            for (NSDictionary *entry in cases) {
                BOOL scoped = [entry[@"scoped"] boolValue];
                BOOL chinese = [entry[@"chinese"] boolValue];
                NSString *prefix = entry[@"prefix"];
                OLAssertControllerCase(appURL, scoped, chinese, NO, prefix, outputDir);
                OLAssertControllerCase(appURL, scoped, chinese, YES, prefix, outputDir);
            }
        }
        puts(argc > 1 ? "Accessibility guide: geometry, app appearance, bilingual legacy/scoped instructions, wrapping layout, safe repair policy and window/timer cleanup passed" : "Accessibility guide: anchoring, display bounds and window flags passed");
    }
    return 0;
}
