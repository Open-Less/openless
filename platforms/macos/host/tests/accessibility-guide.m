#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <assert.h>
#include <math.h>
#import "../src/accessibility_guide_macos.m"

// A named defaults suite can leave a plist after its last key is removed.
@interface OLMemoryGrantDefaults : NSUserDefaults {
    NSMutableDictionary<NSString *, id> *_entries;
}
@end

@implementation OLMemoryGrantDefaults
- (void)setObject:(id)value forKey:(NSString *)key {
    if (!_entries) _entries = [NSMutableDictionary dictionary];
    _entries[key] = value;
}
- (void)removeObjectForKey:(NSString *)key {
    [_entries removeObjectForKey:key];
}
- (id)objectForKey:(NSString *)key {
    return _entries[key];
}
- (NSData *)dataForKey:(NSString *)key {
    id value = _entries[key];
    return [value isKindOfClass:NSData.class] ? value : nil;
}
@end

static void OLAssertGrantLifecycle(NSData *older, NSData *newer) {
    OLMemoryGrantDefaults *prefs = [OLMemoryGrantDefaults new];
    assert([prefs isMemberOfClass:OLMemoryGrantDefaults.class]);
    __block NSUInteger removals = 0;
    __block BOOL success = NO;
    BOOL (^remove)(void) = ^BOOL{
        removals++;
        return success;
    };
    [prefs setObject:@"2.0.5" forKey:@"OpenLessLastTrustedBuild"];
    assert(!OLReconcileGrant(prefs, newer, NO, NO, remove));
    assert(removals == 0);
    OLRememberGrant(prefs, older);
    assert([[prefs dataForKey:OLGrantKey] isEqualToData:older]);
    assert([prefs objectForKey:@"OpenLessLastTrustedBuild"] == nil);
    assert(!OLReconcileGrant(prefs, newer, NO, YES, remove));
    assert(!OLReconcileGrant(prefs, newer, YES, NO, remove));
    assert(removals == 0);
    assert([[prefs dataForKey:OLGrantKey] isEqualToData:newer]);
    OLRememberGrant(prefs, older);
    assert(!OLReconcileGrant(prefs, newer, NO, NO, remove));
    assert(removals == 1);
    assert([[prefs dataForKey:OLGrantKey] isEqualToData:older]);
    success = YES;
    assert(OLReconcileGrant(prefs, newer, NO, NO, remove));
    assert([prefs dataForKey:OLGrantKey] == nil);
    assert(!OLReconcileGrant(prefs, newer, NO, NO, remove));
    assert(removals == 2);
    puts("PASS grant lifecycle: restored trust, other instance, failed and successful removal, no repeat");
}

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
                                                                   granted:granted stale:YES];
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
        NSRect visible = NSMakeRect(0, 40, 1280, 700);
        NSRect settings = NSMakeRect(300, 70, 680, 630);
        NSRect narrow = [controller placementForSettings:settings visible:visible dialogs:@[]];
        assert(NSWidth(narrow) == 270 && NSContainsRect(visible, narrow));
        assert(OLGuideOverlap(narrow, settings, @[]) == 0);
        assert(NSIsEmptyRect([controller placementForSettings:visible visible:visible dialogs:@[]]));
        for (NSNumber *width in @[@380, @320, @270, @224, @462]) {
            NSSize wanted = [controller layoutForWidth:width.doubleValue apply:NO];
            NSSize actual = [controller layoutForWidth:width.doubleValue apply:YES];
            assert(NSEqualSizes(actual, wanted));
            [controller.window setContentSize:actual];
            for (NSView *view in content.subviews) {
                assert(NSContainsRect(content.bounds, view.frame));
                for (NSView *other in content.subviews) {
                    if (view != other && !view.hidden && !other.hidden) {
                        assert(!NSIntersectsRect(view.frame, other.frame));
                    }
                }
            }
            assert(OLGuideMeasureHeight(controller.titleField, NSWidth(controller.titleField.frame))
                   <= NSHeight(controller.titleField.frame) + 0.5);
            for (NSTextField *field in controller.steps) {
                assert(OLGuideMeasureHeight(field, NSWidth(field.frame)) <= NSHeight(field.frame) + 0.5);
            }
            OLAssertNoticeFits(OLGuideConfirmNotice(chinese), controller.splitNoticeWidth, controller.footerHeight);
            OLAssertNoticeFits(OLGuideResultNotice(chinese, NO), controller.fullNoticeWidth, controller.footerHeight);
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

static void OLAssertGuidePlacement(void) {
    NSRect visible = NSMakeRect(0, 48, 1440, 825);
    NSSize size = NSMakeSize(420, 136);
    NSRect settings = NSMakeRect(100, 400, 700, 400);
    NSRect frame = OLGuideFrame(settings, visible, size, @[]);
    assert(NSMinX(frame) == NSMaxX(settings) + 8 && NSMidY(frame) == NSMidY(settings));
    assert(NSContainsRect(visible, frame));
    settings = NSMakeRect(650, 310, 680, 510);
    frame = OLGuideFrame(settings, visible, size, @[]);
    assert(NSMaxX(frame) + 8 == NSMinX(settings));
    settings = NSMakeRect(300, 400, 840, 400);
    frame = OLGuideFrame(settings, visible, size, @[]);
    assert(NSMaxY(frame) + 8 == NSMinY(settings));
    settings = NSMakeRect(300, 55, 840, 410);
    frame = OLGuideFrame(settings, visible, size, @[]);
    assert(NSMinY(frame) == NSMaxY(settings) + 8);

    settings = NSMakeRect(550, 260, 340, 380);
    NSValue *right = [NSValue valueWithRect:NSMakeRect(910, 320, 420, 230)];
    NSValue *left = [NSValue valueWithRect:NSMakeRect(130, 370, 365, 230)];
    frame = OLGuideFrame(settings, visible, size, @[right]);
    assert(NSMaxX(frame) + 8 == NSMinX(settings));
    frame = OLGuideFrame(settings, visible, size, @[left, right]);
    assert(NSMaxY(frame) + 8 == NSMinY(settings));
    NSValue *below = [NSValue valueWithRect:NSMakeRect(600, 60, 130, 170)];
    NSValue *above = [NSValue valueWithRect:NSMakeRect(620, 695, 90, 125)];
    NSArray *sheets = @[left, right, above, below];
    frame = OLGuideFrame(settings, visible, size, sheets);
    assert(NSContainsRect(visible, frame));
    assert(OLGuideOverlap(frame, settings, sheets) == 0);
    assert(NSMinX(frame) >= NSMaxX(settings) && NSMinY(frame) > NSMaxY(settings));

    // An auth dialog occupying every quadrant must score worse than any
    // collision-free location. The controller hides until space returns.
    NSValue *cover = [NSValue valueWithRect:visible];
    frame = OLGuideFrame(settings, visible, size, @[cover]);
    assert(OLGuideOverlap(frame, settings, @[cover]) == size.width * size.height);
    assert(NSIsEmptyRect(OLGuideFrame(settings, NSMakeRect(0, 0, 250, 100), size, @[])));

    NSRect secondary = NSMakeRect(-1920, -100, 1920, 1080);
    NSRect sideSettings = NSMakeRect(-1750, 250, 800, 700);
    NSArray *screens = @[[NSValue valueWithRect:visible], [NSValue valueWithRect:secondary]];
    assert(NSEqualRects(OLGuideVisibleFrame(sideSettings, screens), secondary));
    assert(NSEqualRects(OLGuideVisibleFrame(NSMakeRect(-70, 200, 700, 470), screens), visible));
    assert(NSContainsRect(secondary, OLGuideFrame(sideSettings, secondary, size, sheets)));
    assert(NSEqualRects(OLGuideAppKitRect(CGRectMake(-1800, -150, 700, 800), 1112),
                        NSMakeRect(-1800, 462, 700, 800)));

    NSMutableArray *others = [NSMutableArray array];
    NSRect chosen = OLGuideSettingsFrame(@[right, [NSValue valueWithRect:sideSettings], below], others);
    assert(NSEqualRects(chosen, sideSettings));
    assert(others.count == 2 && [others containsObject:right] && [others containsObject:below]);
    assert(OLGuideSettingsOwner(@"com.apple.systempreferences"));
    assert(OLGuideSettingsOwner(@"com.apple.systemsettings"));
    for (NSString *agent in @[@"UserNotificationCenter", @"SecurityAgent", @"CoreServicesUIAgent"]) {
        assert(OLGuidePermissionOwner([@"com.apple." stringByAppendingString:agent], nil));
        assert(OLGuidePermissionOwner(nil, agent));
        assert(!OLGuidePermissionOwner(@"com.example.editor", agent));
    }
    assert(OLGuidePermissionOwner(@"com.apple.LocalAuthentication.UIAgent", nil));
    assert(OLGuidePermissionOwner(@"com.apple.appkit.xpc.openAndSavePanelService", nil));
    assert(!OLGuidePermissionOwner(@"com.apple.Finder", @"Finder"));
    assert(!OLGuidePermissionOwner(nil, nil));

    // Exercise dock and menu-bar margins on both sides of the primary screen.
    for (int x = -1950; x <= 1370; x += 83) {
        for (int y = -210; y < 900; y += 71) {
            NSRect moved = NSMakeRect(x, y, 720, 520);
            NSRect screen = OLGuideVisibleFrame(moved, screens);
            if (NSIsEmptyRect(screen)) continue;
            NSRect placed = OLGuideFrame(moved, screen, size, sheets);
            assert(NSContainsRect(NSInsetRect(screen, 8, 8), placed));
            if (OLGuideOverlap(placed, moved, sheets) == 0) {
                assert(!NSIntersectsRect(placed, moved));
                for (NSValue *dialog in sheets) assert(!NSIntersectsRect(placed, dialog.rectValue));
            }
        }
    }
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        OLAssertGuidePlacement();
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
        NSData *older = [@"01234567890123456789" dataUsingEncoding:NSUTF8StringEncoding];
        NSData *newer = [@"98765432109876543210" dataUsingEncoding:NSUTF8StringEncoding];
        NSMutableDictionary *info = [@{
            (__bridge NSString *)kSecCodeInfoFlags: @(kSecCodeSignatureAdhoc),
            (__bridge NSString *)kSecCodeInfoIdentifier: @"com.openless.app",
            (__bridge NSString *)kSecCodeInfoUnique: newer,
        } mutableCopy];
        assert([OLAdHocCDHash(info) isEqualToData:newer]);
        info[(__bridge NSString *)kSecCodeInfoFlags] = @0;
        assert(OLAdHocCDHash(info) == nil);
        info[(__bridge NSString *)kSecCodeInfoFlags] = @(kSecCodeSignatureAdhoc);
        info[(__bridge NSString *)kSecCodeInfoIdentifier] = @"com.openless.test";
        assert(OLAdHocCDHash(info) == nil);
        info[(__bridge NSString *)kSecCodeInfoIdentifier] = @"com.openless.app";
        info[(__bridge NSString *)kSecCodeInfoUnique] = [NSData data];
        assert(OLAdHocCDHash(info) == nil);
        assert(OLAdHocCDHash(@{}) == nil);
        assert(OLCanRemoveGrant(newer, older, NO, NO));
        assert(!OLCanRemoveGrant(newer, newer, NO, NO));
        assert(!OLCanRemoveGrant(newer, older, YES, NO));
        assert(!OLCanRemoveGrant(newer, older, NO, YES));
        assert(!OLCanRemoveGrant(nil, older, NO, NO));
        assert(!OLCanRemoveGrant(newer, nil, NO, NO));
        assert(!OLCanRemoveGrant(newer, [NSData data], NO, NO));
        assert(!OLCanRemoveGrant([NSData data], older, NO, NO));
        OLAssertGrantLifecycle(older, newer);
        assert(OLCurrentCDHash() == nil); // The test executable is not the packaged app.
        if (argc > 1) {
            [NSApplication sharedApplication];
            NSApp.activationPolicy = NSApplicationActivationPolicyAccessory;
            NSURL *appURL = [NSURL fileURLWithPath:@"/Applications/OpenLess.app"];
            OLAccessibilityGuideController *fresh = [[OLAccessibilityGuideController alloc]
                initWithApplicationURL:appURL scoped:YES chinese:YES granted:NO stale:NO];
            assert(fresh.repair.hidden);
            [fresh repairAccess:nil];
            assert(!fresh.armed);
            [fresh close];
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
