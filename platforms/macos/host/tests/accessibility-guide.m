#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <assert.h>
#include <math.h>
#import "../src/accessibility_guide_macos.m"

// Contract fixture for the frosted permission guide. Everything asserted here
// is independent of the host's real AX/TCC state: the binary is a plain
// command-line tool (never an .app bundle), the permission check callback is
// injected through the C setters, and granted screenshots use the fixture
// constructor instead of a live grant.

static void OLCollectViews(NSView *root, Class klass, NSMutableArray<NSView *> *into) {
    if ([root isKindOfClass:klass]) [into addObject:root];
    for (NSView *child in root.subviews) OLCollectViews(child, klass, into);
}

static NSArray<NSView *> *OLDescendants(NSView *root, Class klass) {
    NSMutableArray<NSView *> *found = [NSMutableArray array];
    OLCollectViews(root, klass, found);
    return found;
}

static int gGrantedCalls = 0;
static int gCheckCalls = 0;
static int gCheckKindSeen = -1;
static int gCheckResult = 0;

static void OLTestGrantedCallback(void) { gGrantedCalls += 1; }

static int OLTestCheckCallback(int kind) {
    gCheckCalls += 1;
    gCheckKindSeen = kind;
    return gCheckResult;
}

static void OLResetCallbacks(void) {
    openless_set_permission_guide_granted_callback(NULL);
    openless_set_permission_guide_check_callback(NULL);
    gGrantedCalls = 0;
    gCheckCalls = 0;
    gCheckKindSeen = -1;
    gCheckResult = 0;
}

static void OLAssertOverlapRules(void) {
    assert(OLGuideRectsOverlap(NSMakeRect(0, 0, 10, 10), NSMakeRect(5, 5, 10, 10)));
    assert(OLGuideRectsOverlap(NSMakeRect(0, 0, 10, 10), NSMakeRect(0, 0, 4, 4)));
    assert(!OLGuideRectsOverlap(NSMakeRect(0, 0, 10, 10), NSMakeRect(10, 0, 10, 10)));
    assert(!OLGuideRectsOverlap(NSMakeRect(0, 0, 10, 10), NSMakeRect(0, 10, 10, 10)));
    assert(!OLGuideRectsOverlap(NSMakeRect(0, 0, 10, 10), NSMakeRect(20, 20, 5, 5)));
    assert(!OLGuideRectsOverlap(NSZeroRect, NSMakeRect(0, 0, 10, 10)));

    NSRect visible = NSMakeRect(0, 48, 1440, 825);
    NSSize size = NSMakeSize(OLGuideWidth, 320);
    NSSize compact = NSMakeSize(OLGuideWidth, 136);
    NSRect settings = NSMakeRect(100, 400, 700, 400);
    NSRect frame = OLGuideFrame(settings, visible, size, @[]);
    assert(NSMinX(frame) == NSMaxX(settings) + OLGuideSettingsGap && NSMidY(frame) == NSMidY(settings));
    assert(NSContainsRect(visible, frame));
    settings = NSMakeRect(650, 310, 680, 510);
    frame = OLGuideFrame(settings, visible, size, @[]);
    assert(NSMaxX(frame) + OLGuideSettingsGap == NSMinX(settings));
    settings = NSMakeRect(300, 400, 840, 400);
    frame = OLGuideFrame(settings, visible, size, @[]);
    assert(NSMaxY(frame) + OLGuideSettingsGap == NSMinY(settings));
    settings = NSMakeRect(300, 55, 840, 410);
    frame = OLGuideFrame(settings, visible, size, @[]);
    assert(NSMinY(frame) == NSMaxY(settings) + OLGuideSettingsGap);

    // A file picker to the right of Settings pushes the guide to the free
    // lower band; it never overlaps the padded Settings or picker rects.
    settings = NSMakeRect(100, 400, 700, 400);
    NSValue *filePanel = [NSValue valueWithRect:NSMakeRect(760, 300, 420, 300)];
    frame = OLGuideFrame(settings, visible, size, @[filePanel]);
    assert(NSContainsRect(visible, frame));
    assert(!OLGuideRectsOverlap(frame, NSInsetRect(settings, -OLGuideSettingsGap, -OLGuideSettingsGap)));
    assert(!OLGuideRectsOverlap(frame, NSInsetRect(filePanel.rectValue, -OLGuideGap, -OLGuideGap)));

    settings = NSMakeRect(550, 260, 340, 380);
    NSValue *right = [NSValue valueWithRect:NSMakeRect(910, 320, 420, 230)];
    NSValue *left = [NSValue valueWithRect:NSMakeRect(130, 370, 365, 230)];
    frame = OLGuideFrame(settings, visible, compact, @[right]);
    assert(NSMaxX(frame) + OLGuideSettingsGap == NSMinX(settings));
    frame = OLGuideFrame(settings, visible, compact, @[left, right]);
    assert(NSMaxY(frame) + OLGuideSettingsGap == NSMinY(settings));
    NSValue *below = [NSValue valueWithRect:NSMakeRect(600, 60, 130, 170)];
    NSValue *above = [NSValue valueWithRect:NSMakeRect(620, 695, 90, 125)];
    NSArray *sheets = @[left, right, above, below];
    frame = OLGuideFrame(settings, visible, compact, sheets);
    assert(NSContainsRect(visible, frame));
    assert(OLGuideOverlap(frame, settings, sheets) == 0);
    assert(NSMinX(frame) >= NSMaxX(settings) && NSMinY(frame) > NSMaxY(settings));
    assert(OLGuidePathIsClear(frame, settings, sheets));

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
    assert(NSContainsRect(secondary, OLGuideFrame(sideSettings, secondary, compact, sheets)));
    assert(NSEqualRects(OLGuideAppKitRect(CGRectMake(-1800, -150, 700, 800), 1112),
                        NSMakeRect(-1800, 462, 700, 800)));

    NSMutableArray *others = [NSMutableArray array];
    NSRect chosen = OLGuideSettingsFrame(@[right, [NSValue valueWithRect:sideSettings], below], others);
    assert(NSEqualRects(chosen, sideSettings));
    assert(others.count == 2 && [others containsObject:right] && [others containsObject:below]);

    // Exercise dock and menu-bar margins on both sides of the primary screen.
    for (int x = -1950; x <= 1370; x += 83) {
        for (int y = -210; y < 900; y += 71) {
            NSRect moved = NSMakeRect(x, y, 720, 520);
            NSRect screen = OLGuideVisibleFrame(moved, screens);
            if (NSIsEmptyRect(screen)) continue;
            NSRect placed = OLGuideFrame(moved, screen, compact, sheets);
            assert(NSContainsRect(NSInsetRect(screen, OLGuideGap, OLGuideGap), placed));
            if (OLGuideOverlap(placed, moved, sheets) == 0) {
                assert(!OLGuideRectsOverlap(placed, moved));
                for (NSValue *dialog in sheets) assert(!OLGuideRectsOverlap(placed, dialog.rectValue));
            }
        }
    }
}

static void OLAssertStepMachine(void) {
    for (int kind = 0; kind <= 3; kind++) {
        int count = OLGuideStepCount(kind);
        assert(count > 0);
        for (int current = 0; current < count; current++) {
            OLGuideObservedSignals none = {0, 0, 0, 0, 0, 0};
            assert(OLGuideNextStep(kind, current, none) == current);
            OLGuideObservedSignals granted = {0, 0, 0, 0, 0, 1};
            assert(OLGuideNextStep(kind, current, granted) == current);
        }
        assert(OLGuideStepCount(kind) == (int)OLGuideSteps(kind, YES).count);
        assert(OLGuideStepCount(kind) == (int)OLGuideSteps(kind, NO).count);
    }
    // Kind 1 (Device Control and Data Access): warnings, auth, picker rewind.
    assert(OLGuideNextStep(1, 2, (OLGuideObservedSignals){0, 0, 0, 1, 0, 0}) == 3);
    assert(OLGuideNextStep(1, 0, (OLGuideObservedSignals){0, 0, 1, 0, 0, 0}) == 4);
    assert(OLGuideNextStep(1, 4, (OLGuideObservedSignals){0, 0, 1, 0, 0, 0}) == 4);
    assert(OLGuideNextStep(1, 3, (OLGuideObservedSignals){0, 0, 0, 1, 0, 0}) == 3);
    assert(OLGuideNextStep(1, 4, (OLGuideObservedSignals){0, 0, 0, 1, 0, 0}) == 4);
    assert(OLGuideNextStep(1, 4, (OLGuideObservedSignals){0, 0, 0, 0, 1, 0}) == 1);
    assert(OLGuideNextStep(1, 0, (OLGuideObservedSignals){0, 0, 0, 0, 1, 0}) == 1);
    // Kind 0 (legacy Accessibility).
    assert(OLGuideNextStep(0, 0, (OLGuideObservedSignals){0, 0, 0, 0, 1, 0}) == 1);
    assert(OLGuideNextStep(0, 2, (OLGuideObservedSignals){0, 0, 1, 0, 0, 0}) == 3);
    assert(OLGuideNextStep(0, 3, (OLGuideObservedSignals){0, 0, 1, 0, 0, 0}) == 3);
    assert(OLGuideNextStep(0, 2, (OLGuideObservedSignals){0, 0, 0, 1, 0, 0}) == 2);
    // Kind 2 (Input Monitoring).
    assert(OLGuideNextStep(2, 0, (OLGuideObservedSignals){0, 0, 0, 0, 1, 0}) == 1);
    assert(OLGuideNextStep(2, 1, (OLGuideObservedSignals){0, 0, 1, 0, 0, 0}) == 2);
    // Kind 3 (Microphone) has no picker step.
    assert(OLGuideNextStep(3, 0, (OLGuideObservedSignals){0, 0, 0, 0, 1, 0}) == 0);
    assert(OLGuideNextStep(3, 1, (OLGuideObservedSignals){0, 0, 1, 0, 0, 0}) == 2);
    assert(OLGuideNextStep(3, 2, (OLGuideObservedSignals){0, 0, 1, 0, 0, 0}) == 2);
    // Clamping and invalid kinds.
    assert(OLGuideNextStep(1, -5, (OLGuideObservedSignals){0, 0, 0, 0, 0, 0}) == 0);
    assert(OLGuideNextStep(1, 99, (OLGuideObservedSignals){0, 0, 0, 0, 0, 0}) == 4);
    assert(OLGuideNextStep(9, 3, (OLGuideObservedSignals){0, 0, 0, 0, 0, 0}) == 3);
    assert(OLGuideStepCount(9) == 0 && OLGuideFileStep(9) == -1 && OLGuideAuthStep(9) == -1);
    assert(OLGuideFileStep(3) == -1 && OLGuideAuthStep(1) == 4 && OLGuideAuthStep(0) == 3);
    assert(OLGuideAuthStep(2) == 2 && OLGuideAuthStep(3) == 2 && OLGuideWarningStep(1) == 3);
    assert(OLGuideWarningStep(0) == -1 && OLGuideWarningStep(2) == -1 && OLGuideWarningStep(3) == -1);
}

static void OLAssertOwnersAndForeground(void) {
    assert(OLGuideSettingsOwner(@"com.apple.systempreferences"));
    assert(OLGuideSettingsOwner(@"com.apple.systemsettings"));
    assert(!OLGuideSettingsOwner(@"com.example.editor"));
    assert(OLGuideAuthAgentOwner(@"com.apple.SecurityAgent", nil));
    assert(OLGuideAuthAgentOwner(nil, @"SecurityAgent"));
    assert(OLGuideAuthAgentOwner(@"com.apple.localauthentication.uiagent", nil));
    assert(OLGuideAuthAgentOwner(@"com.apple.authenticationservicesagent", nil));
    assert(!OLGuideAuthAgentOwner(@"com.apple.appkit.xpc.openAndSavePanelService", @"openAndSavePanelService"));
    assert(!OLGuideAuthAgentOwner(@"com.apple.Finder", @"Finder"));
    assert(!OLGuideAuthAgentOwner(@"com.example.helper", @"SecurityAgent"));
    assert(OLGuideFilePanelOwner(@"com.apple.appkit.xpc.openAndSavePanelService", nil));
    assert(OLGuideFilePanelOwner(nil, @"OpenAndSavePanelService"));
    assert(!OLGuideFilePanelOwner(@"com.apple.Finder", @"Finder"));
    assert(!OLGuideFilePanelOwner(@"com.apple.security.agent", nil));
    assert(OLGuidePermissionOwner(@"com.apple.appkit.xpc.openAndSavePanelService", nil));
    for (NSString *agent in @[@"UserNotificationCenter", @"SecurityAgent", @"CoreServicesUIAgent"]) {
        assert(OLGuidePermissionOwner([@"com.apple." stringByAppendingString:agent], nil));
        assert(OLGuidePermissionOwner(nil, agent));
        assert(!OLGuidePermissionOwner(@"com.example.editor", agent));
    }
    assert(OLGuidePermissionOwner(@"com.apple.LocalAuthentication.UIAgent", nil));
    assert(!OLGuidePermissionOwner(@"com.apple.Finder", @"Finder"));
    assert(!OLGuidePermissionOwner(nil, nil));
    assert(OLGuideShouldCloseForForeground(@"com.openless.app", @"com.openless.app"));
    assert(!OLGuideShouldCloseForForeground(@"com.openless.app", nil));
    assert(!OLGuideShouldCloseForForeground(nil, @"com.openless.app"));
    assert(!OLGuideShouldCloseForForeground(@"", @"com.openless.app"));
    assert(!OLGuideShouldCloseForForeground(@"com.apple.systempreferences", @"com.openless.app"));
    assert(!OLGuideShouldCloseForForeground(@"com.apple.security.agent", @"com.openless.app"));
    assert(!OLGuideShouldCloseForForeground(@"com.apple.appkit.xpc.openAndSavePanelService", @"com.openless.app"));
}

static void OLAssertPureRules(void) {
    assert((OLGuideStyle & NSWindowStyleMaskNonactivatingPanel) != 0);
    assert((OLGuideStyle & (NSWindowStyleMaskClosable | NSWindowStyleMaskTitled)) == 0);
    assert((OLGuideCollectionBehavior & NSWindowCollectionBehaviorCanJoinAllSpaces) == 0);
    assert((OLGuideCollectionBehavior & NSWindowCollectionBehaviorFullScreenAuxiliary) == 0);
    assert(OLGuideWidth >= 348 && OLGuideWidth <= 360);
    assert(OLGuideSettingsGap == 12 && OLGuideGap == 8);
    assert(OLGuideTimeout == 180 && OLGuidePollInterval >= 0.5 && OLGuidePollInterval <= 1.0);
    assert([OLGuideTitle(1, YES) isEqualToString:@"设备控制与数据访问"]);
    assert([OLGuideTitle(1, NO) isEqualToString:@"Device Control and Data Access"]);
    assert([OLGuideTitle(0, YES) isEqualToString:@"辅助功能"]);
    assert([OLGuideTitle(0, NO) isEqualToString:@"Accessibility"]);
    assert([OLGuideTitle(2, YES) isEqualToString:@"输入监控"]);
    assert([OLGuideTitle(2, NO) isEqualToString:@"Input Monitoring"]);
    assert([OLGuideTitle(3, YES) isEqualToString:@"麦克风"]);
    assert([OLGuideTitle(3, NO) isEqualToString:@"Microphone"]);
    for (int kind = 0; kind <= 3; kind++) {
        for (int chinese = 0; chinese <= 1; chinese++) {
            NSString *title = OLGuideTitle(kind, chinese);
            assert(![title.lowercaseString containsString:@"screen"]);
            assert(![title containsString:@"屏幕录制"]);
            NSArray<NSString *> *steps = OLGuideSteps(kind, chinese);
            assert((int)steps.count == OLGuideStepCount(kind));
            for (NSString *step in steps) {
                assert(step.length > 0);
                assert(![step containsString:@"/"]);
                assert(![step.lowercaseString containsString:@"screen"]);
                assert(![step containsString:@"屏幕录制"]);
            }
        }
    }
    OLAssertOverlapRules();
    OLAssertStepMachine();
    OLAssertOwnersAndForeground();
}

static void OLAssertControllerCase(NSURL *appURL, int kind, BOOL chinese, BOOL granted,
                                   NSString *prefix, NSString *outputDir) {
    @autoreleasepool {
        OLAccessibilityGuideController *controller =
            [[OLAccessibilityGuideController alloc] initWithApplicationURL:appURL
                                                                       kind:kind
                                                                    chinese:chinese
                                                                    granted:granted];
        assert(controller != nil);
        NSView *content = controller.window.contentView;
        assert((controller.window.styleMask & NSWindowStyleMaskNonactivatingPanel) != 0);
        assert((controller.window.styleMask & (NSWindowStyleMaskTitled | NSWindowStyleMaskClosable)) == 0);
        assert(![controller.window canBecomeKeyWindow] && ![controller.window canBecomeMainWindow]);
        assert(!controller.window.opaque);
        assert([controller.window.backgroundColor isEqual:NSColor.clearColor]);
        assert(!controller.window.hidesOnDeactivate);
        assert([controller.window standardWindowButton:NSWindowCloseButton] == nil);
        assert(controller.window.level == NSFloatingWindowLevel);
        assert(controller.window.delegate == controller);
        assert(!controller.closing && !controller.grantedFired && !controller.shown);
        assert(controller.kind == kind);

        // One frosted effect view is the whole background.
        NSArray<NSView *> *effects = OLDescendants(content, NSVisualEffectView.class);
        assert(effects.count == 1);
        NSVisualEffectView *effect = (NSVisualEffectView *)effects.firstObject;
        assert(controller.window.contentView == effect);
        assert(effect.material == NSVisualEffectMaterialPopover);
        assert(effect.blendingMode == NSVisualEffectBlendingModeBehindWindow);
        assert(effect.state == NSVisualEffectStateActive);
        assert(effect.layer.cornerRadius == 16);
        assert(effect.layer.borderWidth == 1);
        assert(effect.layer.masksToBounds);

        // Title by kind.
        assert([controller.titleField.stringValue isEqualToString:OLGuideTitle(kind, chinese)]);
        NSSize titleNeed = [controller.titleField.cell cellSizeForBounds:
            NSMakeRect(0.0, 0.0, CGFLOAT_MAX, CGFLOAT_MAX)];
        assert(titleNeed.width <= controller.titleField.frame.size.width + 0.5);
        assert(titleNeed.height <= controller.titleField.frame.size.height + 0.5);
        NSArray<NSView *> *buttons = OLDescendants(content, NSButton.class);
        assert(buttons.count == 1);
        NSButton *chevron = (NSButton *)buttons.firstObject;
        assert(chevron.action == @selector(close));
        assert(chevron.target == controller);
        assert(chevron.title.length == 0);

        // No repair UI and no file-system paths anywhere.
        for (NSView *view in OLDescendants(content, NSButton.class)) {
            NSString *title = ((NSButton *)view).title.lowercaseString;
            assert(![title containsString:@"修复"] && ![title containsString:@"移除"]);
            assert(![title containsString:@"reset"] && ![title containsString:@"重置"]);
        }
        for (NSView *view in OLDescendants(content, NSTextField.class)) {
            NSString *text = ((NSTextField *)view).stringValue;
            assert(text.length > 0);
            assert(![text containsString:@"/"]);
            assert(![text.lowercaseString containsString:@"applicationsupport"]);
            assert(![text containsString:@"~/Library"]);
        }

        // Rows and badges.
        NSUInteger stepCount = controller.rows.count;
        assert(stepCount == (NSUInteger)OLGuideStepCount(kind));
        assert(OLDescendants(content, OLGuideStepRow.class).count == stepCount);
        assert(OLDescendants(content, OLGuideBadge.class).count == stepCount);
        NSUInteger activeBadges = 0;
        NSUInteger highlightedRows = 0;
        for (OLGuideStepRow *row in controller.rows) {
            assert(row.olTag == 2001);
            assert(row.badge.olTag == 1001);
            assert(row.badge.frame.size.width == 22 && row.badge.frame.size.height == 22);
            activeBadges += row.badge.active ? 1 : 0;
            highlightedRows += row.highlightedRow ? 1 : 0;
            assert(row.badge.active == row.highlightedRow);
            assert(row.label.stringValue.length > 0);
            assert(!row.label.usesSingleLineMode && row.label.cell.wraps);
            assert(row.label.lineBreakMode == NSLineBreakByWordWrapping);
            assert(OLGuideMeasureHeight(row.label, NSWidth(row.label.frame))
                   <= NSHeight(row.label.frame) + 0.5);
            if (row.card) assert(row.card.olTag == 3001);
        }
        assert(activeBadges == 1 && highlightedRows == 1);
        assert(controller.rows[(NSUInteger)controller.currentStep].highlightedRow);
        assert(controller.currentStep == (granted ? (int)stepCount - 1 : 0));

        // The draggable OpenLess card only exists on picker kinds, hidden.
        int fileStep = OLGuideFileStep(kind);
        if (fileStep >= 0) {
            assert(controller.card != nil);
            assert(controller.card.hidden);
            assert(controller.card.superview == controller.rows[(NSUInteger)fileStep]);
            assert(controller.card.appURL.path.length > 0);
            assert([controller.card conformsToProtocol:@protocol(NSDraggingSource)]);
            assert(controller.card.nameField.stringValue.length > 0);
        } else {
            assert(controller.card == nil);
        }

        // Steps mention OpenLess; picker steps guide the drag explicitly.
        NSMutableString *joined = [NSMutableString string];
        for (OLGuideStepRow *row in controller.rows) [joined appendFormat:@"%@\n", row.label.stringValue];
        assert([joined containsString:@"OpenLess"]);
        if (fileStep >= 0) {
            NSString *fileText = controller.rows[(NSUInteger)fileStep].label.stringValue;
            assert([fileText containsString:@"OpenLess"]);
            if (chinese) {
                assert([fileText containsString:@"拖"] && [fileText containsString:@"卡片"]);
            } else {
                assert([fileText.lowercaseString containsString:@"drag"]);
                assert([fileText.lowercaseString containsString:@"card"]);
            }
        }
        if (kind == 1) {
            assert([joined containsString:chinese ? @"触控" : @"Touch ID"]);
            assert([joined containsString:chinese ? @"＋" : @"+"]);
            assert([joined containsString:chinese ? @"覆盖系统保护" : @"Override System Protections"]);
        }
        if (kind == 0) assert([joined containsString:chinese ? @"辅助功能" : @"Accessibility"]);
        if (kind == 2) assert([joined containsString:chinese ? @"输入监控" : @"Input Monitoring"]);
        if (kind == 3) assert([joined containsString:chinese ? @"麦克风" : @"Microphone"]);

        // Adaptive height, sane bounds, no sibling overlaps.
        assert(controller.window.frame.size.width == OLGuideWidth);
        CGFloat height = controller.window.frame.size.height;
        assert(height >= 180 && height <= 520);
        for (NSUInteger i = 0; i < content.subviews.count; i++) {
            NSView *first = content.subviews[i];
            assert(NSContainsRect(content.bounds, first.frame));
            for (NSUInteger j = i + 1; j < content.subviews.count; j++) {
                NSView *second = content.subviews[j];
                assert(!NSIntersectsRect(first.frame, second.frame));
            }
        }
        assert(controller.footer.stringValue.length > 0);
        assert(controller.footer.font.pointSize <= 12);
        assert(![controller.footer.textColor isEqual:NSColor.labelColor]);
        assert(controller.hairline.frame.size.height == 1);

        // Both appearances render a fully opaque frosted surface and export a
        // PNG. The granted fixture writes its own suffixed files.
        for (NSAppearanceName name in @[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) {
            NSApp.appearance = [NSAppearance appearanceNamed:name];
            [controller applyApplicationAppearance];
            assert([controller.window.appearance.name isEqualToString:name]);
            [content layoutSubtreeIfNeeded];
            [controller.window.effectiveAppearance performAsCurrentDrawingAppearance:^{
                NSBitmapImageRep *bitmap = [content bitmapImageRepForCachingDisplayInRect:content.bounds];
                [content cacheDisplayInRect:content.bounds toBitmapImageRep:bitmap];
                NSInteger sampleX = (NSInteger)NSMidX(content.bounds);
                NSInteger sampleY = (NSInteger)NSMidY(content.bounds);
                assert([bitmap colorAtX:sampleX y:sampleY].alphaComponent > .98);
                NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
                assert(png.length > 0);
                if (granted) {
                    NSString *file = [NSString stringWithFormat:@"%@-granted-%@.png", prefix, name];
                    assert([png writeToFile:[outputDir stringByAppendingPathComponent:file] atomically:YES]);
                } else {
                    NSString *file = [NSString stringWithFormat:@"%@-%@.png", prefix, name];
                    assert([png writeToFile:[outputDir stringByAppendingPathComponent:file] atomically:YES]);
                    if (kind == 0 && !chinese) {
                        NSString *bare = [outputDir stringByAppendingPathComponent:
                            [name stringByAppendingString:@".png"]];
                        assert([png writeToFile:bare atomically:YES]);
                    }
                }
            }];
        }
        NSApp.appearance = nil;
        [controller applyApplicationAppearance];
        assert(controller.window.appearance == nil);
        [controller close];
        assert(controller.closing && controller.window == nil);
    }
}

static void OLAssertCardFollowsFilePanel(NSURL *appURL) {
    @autoreleasepool {
        OLAccessibilityGuideController *controller =
            [[OLAccessibilityGuideController alloc] initWithApplicationURL:appURL
                                                                       kind:1 chinese:YES granted:NO];
        assert(controller.card.hidden);
        OLGuideObservedSignals signals = {0, 0, 0, 0, 0, 0};
        signals.file_panel_visible = 1;
        [controller applySignals:signals];
        assert(controller.currentStep == OLGuideFileStep(1));
        assert(!controller.card.hidden);
        assert(controller.card.superview == controller.rows[(NSUInteger)OLGuideFileStep(1)]);
        CGFloat heightWithCard = controller.window.frame.size.height;
        assert(heightWithCard >= 180 && heightWithCard <= 520);
        signals.file_panel_visible = 0;
        [controller applySignals:signals];
        assert(controller.card.hidden);
        assert(controller.window.frame.size.height < heightWithCard);
        assert(controller.currentStep == OLGuideFileStep(1));
        [controller close];
        assert(controller.closing && controller.window == nil);
    }
}

static void OLAssertGrantedLifecycle(NSURL *appURL) {
    @autoreleasepool {
        OLResetCallbacks();
        openless_set_permission_guide_granted_callback(OLTestGrantedCallback);
        openless_set_permission_guide_check_callback(OLTestCheckCallback);
        gCheckResult = 0;
        OLAccessibilityGuideController *controller =
            [[OLAccessibilityGuideController alloc] initWithApplicationURL:appURL
                                                                       kind:1 chinese:YES granted:NO];
        NSTimer *timer = [NSTimer scheduledTimerWithTimeInterval:60 repeats:YES
            block:^(NSTimer *value) { (void)value; }];
        controller.timer = timer;
        [controller evaluatePermissionAndAdvance];
        assert(gCheckCalls == 1 && gCheckKindSeen == 1);
        assert(gGrantedCalls == 0);
        assert(!controller.closing && !controller.grantedFired);
        assert(controller.window != nil && timer.valid);
        gCheckResult = 1;
        [controller evaluatePermissionAndAdvance];
        assert(gCheckCalls == 2 && gCheckKindSeen == 1);
        assert(gGrantedCalls == 1);
        assert(controller.closing && controller.grantedFired);
        assert(controller.window == nil);
        assert(!timer.valid && controller.timer == nil);
        [controller evaluatePermissionAndAdvance];
        assert(gCheckCalls == 2 && gGrantedCalls == 1);

        // A later panel fires the surviving global callback exactly once too.
        OLAccessibilityGuideController *second =
            [[OLAccessibilityGuideController alloc] initWithApplicationURL:appURL
                                                                       kind:2 chinese:NO granted:NO];
        [second evaluatePermissionAndAdvance];
        assert(gCheckKindSeen == 2 && gGrantedCalls == 2);
        assert(second.closing && second.window == nil);
        OLResetCallbacks();
    }
}

static void OLAssertCheckFallback(NSURL *appURL) {
    @autoreleasepool {
        OLResetCallbacks();
        if (AXIsProcessTrusted()) return;
        OLAccessibilityGuideController *controller =
            [[OLAccessibilityGuideController alloc] initWithApplicationURL:appURL
                                                                       kind:0 chinese:YES granted:NO];
        [controller evaluatePermissionAndAdvance];
        assert(!controller.closing && gGrantedCalls == 0);
        [controller close];
        assert(controller.closing && controller.window == nil);
        OLResetCallbacks();
    }
}

static void OLAssertShowIgnoresInvalidKinds(void) {
    OLResetCallbacks();
    openless_show_permission_guide_for_kind(9);
    openless_show_permission_guide_for_kind(-2);
    openless_show_permission_guide_for_kind(1);
    // The fixture binary is not an .app bundle, so no guide may appear.
    [NSRunLoop.mainRunLoop runMode:NSDefaultRunLoopMode
        beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
    [NSRunLoop.mainRunLoop runMode:NSDefaultRunLoopMode
        beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
    assert(guideController == nil);
    OLResetCallbacks();
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        OLAssertPureRules();
        if (argc > 1) {
            [NSApplication sharedApplication];
            NSApp.activationPolicy = NSApplicationActivationPolicyAccessory;
            NSURL *appURL = [NSURL fileURLWithPath:@"/Applications/OpenLess.app"];
            NSString *outputDir = [NSString stringWithUTF8String:argv[1]];
            OLAssertControllerCase(appURL, 0, NO, NO, @"legacy-en", outputDir);
            OLAssertControllerCase(appURL, 0, YES, NO, @"legacy-zh", outputDir);
            OLAssertControllerCase(appURL, 1, NO, NO, @"scoped-en", outputDir);
            OLAssertControllerCase(appURL, 1, YES, NO, @"scoped-zh", outputDir);
            OLAssertControllerCase(appURL, 1, YES, YES, @"scoped-zh", outputDir);
            OLAssertControllerCase(appURL, 2, YES, NO, @"input-zh", outputDir);
            OLAssertControllerCase(appURL, 2, NO, NO, @"input-en", outputDir);
            OLAssertControllerCase(appURL, 3, YES, NO, @"mic-zh", outputDir);
            OLAssertControllerCase(appURL, 3, NO, NO, @"mic-en", outputDir);
            OLAssertCardFollowsFilePanel(appURL);
            OLAssertGrantedLifecycle(appURL);
            OLAssertCheckFallback(appURL);
            OLAssertShowIgnoresInvalidKinds();
        }
        puts(argc > 1
            ? "Accessibility guide: frosted panel, badges, step signals, placement, granted lifecycle and bilingual kinds passed"
            : "Accessibility guide: anchoring, overlap rules, step machine and window flags passed");
    }
    return 0;
}
