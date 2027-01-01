#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <math.h>

static const NSWindowStyleMask OLGuideStyle = NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel;
static const NSWindowCollectionBehavior OLGuideCollectionBehavior = NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorMoveToActiveSpace;

static BOOL OLGuidePrefersChinese(void) {
    return [[[NSLocale preferredLanguages] firstObject] hasPrefix:@"zh"];
}

static BOOL OLGuideUsesScopedFlow(void) {
    if (@available(macOS 27.3, *)) return YES;
    return NO;
}

static NSString *OLGuideText(BOOL chinese, NSString *zh, NSString *en) {
    return chinese ? zh : en;
}

// Quartz window bounds use the primary display's top-left origin; AppKit uses bottom-left.
static NSRect OLGuideAppKitRect(CGRect bounds, CGFloat primaryTop) {
    return NSMakeRect(bounds.origin.x, primaryTop - CGRectGetMaxY(bounds), bounds.size.width, bounds.size.height);
}

static const CGFloat OLGuideGap = 8;

static CGFloat OLGuideArea(NSRect frame) {
    return NSIsEmptyRect(frame) ? 0 : NSWidth(frame) * NSHeight(frame);
}

static NSRect OLGuideClamped(NSPoint origin, NSRect available, NSSize size) {
    CGFloat x = MAX(NSMinX(available), MIN(origin.x, NSMaxX(available) - size.width));
    CGFloat y = MAX(NSMinY(available), MIN(origin.y, NSMaxY(available) - size.height));
    return NSMakeRect(x, y, size.width, size.height);
}

static CGFloat OLGuideOverlap(NSRect frame, NSRect settings, NSArray<NSValue *> *dialogs) {
    CGFloat area = OLGuideArea(NSIntersectionRect(frame, NSInsetRect(settings, -OLGuideGap, -OLGuideGap)));
    for (NSValue *value in dialogs) {
        NSRect padded = NSInsetRect(value.rectValue, -OLGuideGap, -OLGuideGap);
        area += OLGuideArea(NSIntersectionRect(frame, padded));
    }
    return area;
}

// Return the best candidate for this size. The controller tries narrower,
// wrapped layouts before suppressing a guide with unavoidable overlap.
static NSRect OLGuideFrame(NSRect settings, NSRect visible, NSSize size, NSArray<NSValue *> *dialogs) {
    NSRect available = NSInsetRect(visible, OLGuideGap, OLGuideGap);
    if (size.width <= 0 || size.height <= 0 || size.width > NSWidth(available)
        || size.height > NSHeight(available) || NSIsEmptyRect(settings)) return NSZeroRect;
    CGFloat midX = floor(NSMidX(settings) - size.width / 2);
    CGFloat midY = floor(NSMidY(settings) - size.height / 2);
    CGFloat right = NSMaxX(settings) + OLGuideGap;
    CGFloat left = NSMinX(settings) - OLGuideGap - size.width;
    CGFloat below = NSMinY(settings) - OLGuideGap - size.height;
    CGFloat above = NSMaxY(settings) + OLGuideGap;
    NSPoint anchors[] = { {right, midY}, {left, midY}, {midX, below}, {midX, above} };
    for (NSUInteger i = 0; i < 4; ++i) {
        NSRect frame = OLGuideClamped(anchors[i], available, size);
        if (OLGuideOverlap(frame, settings, dialogs) == 0) return frame;
    }

    // Test the four screen corners first, then every edge of a free slot.
    // Two sheets can leave a valid gap that no screen corner can reach.
    NSMutableArray<NSNumber *> *xs = [@[@(NSMaxX(available) - size.width), @(NSMinX(available)), @(right), @(left)] mutableCopy];
    NSMutableArray<NSNumber *> *ys = [@[@(NSMaxY(available) - size.height), @(NSMinY(available)), @(below), @(above)] mutableCopy];
    for (NSValue *value in dialogs) {
        NSRect rect = value.rectValue;
        if (!NSIntersectsRect(visible, rect)) continue;
        [xs addObject:@(NSMinX(rect) - OLGuideGap - size.width)];
        [xs addObject:@(NSMaxX(rect) + OLGuideGap)];
        [ys addObject:@(NSMinY(rect) - OLGuideGap - size.height)];
        [ys addObject:@(NSMaxY(rect) + OLGuideGap)];
    }
    NSRect best = NSZeroRect;
    CGFloat least = CGFLOAT_MAX;
    for (NSNumber *x in xs) {
        for (NSNumber *y in ys) {
            NSRect frame = OLGuideClamped(NSMakePoint(x.doubleValue, y.doubleValue), available, size);
            CGFloat overlap = OLGuideOverlap(frame, settings, dialogs);
            if (overlap == 0) return frame;
            if (overlap < least) { best = frame; least = overlap; }
        }
    }
    return best;
}

static BOOL OLGuideSettingsOwner(NSString *bundle) {
    return [bundle isEqualToString:@"com.apple.systempreferences"]
        || [bundle isEqualToString:@"com.apple.systemsettings"];
}

static BOOL OLGuidePermissionOwner(NSString *bundle, NSString *name) {
    static NSSet<NSString *> *agents;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        agents = [NSSet setWithArray:@[@"usernotificationcenter", @"securityagent",
            @"coreservicesuiagent", @"authorizationhost", @"localauthenticationremoteservice",
            @"authenticationservicesagent", @"securityagentservice", @"usernotificationcenterui",
            @"openandsavepanelservice"]];
    });
    NSString *identifier = bundle.lowercaseString;
    if (identifier.length && ![identifier hasPrefix:@"com.apple."]) return NO;
    return [identifier isEqualToString:@"com.apple.localauthentication.uiagent"]
        || [identifier isEqualToString:@"com.apple.security.agent"]
        || [agents containsObject:name.lowercaseString]
        || [agents containsObject:[identifier componentsSeparatedByString:@"."].lastObject];
}

// Prefer the largest Settings window, even when its own modal sheet is the
// frontmost layer-zero window. All other Settings windows are obstacles too.
static NSRect OLGuideSettingsFrame(NSArray<NSValue *> *windows, NSMutableArray<NSValue *> *dialogs) {
    NSRect main = NSZeroRect;
    for (NSValue *window in windows) {
        NSRect frame = window.rectValue;
        if (NSWidth(frame) >= 200 && NSHeight(frame) >= 150 && OLGuideArea(frame) > OLGuideArea(main)) {
            if (!NSIsEmptyRect(main)) [dialogs addObject:[NSValue valueWithRect:main]];
            main = frame;
        } else {
            [dialogs addObject:window];
        }
    }
    return main;
}

static NSRect OLGuideLiveWindows(NSMutableArray<NSValue *> *dialogs) {
    // Only process identity, layer, opacity and bounds. No titles, pixels,
    // Accessibility grant or Screen Recording prompt are needed for placement.
    NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    CGFloat primaryTop = NSMaxY(NSScreen.screens.firstObject.frame);
    NSMutableDictionary<NSNumber *, NSString *> *owners = [NSMutableDictionary dictionary];
    NSMutableArray<NSValue *> *settings = [NSMutableArray array];
    for (NSDictionary *window in windows) {
        NSNumber *pid = window[(id)kCGWindowOwnerPID];
        if (!pid || pid.intValue == NSProcessInfo.processInfo.processIdentifier) continue;
        NSNumber *alpha = window[(id)kCGWindowAlpha];
        if (alpha && alpha.doubleValue <= 0) continue;
        NSString *bundle = owners[pid];
        if (!bundle) {
            NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid.intValue];
            owners[pid] = bundle = app.bundleIdentifier ?: @"";
        }
        BOOL isSettings = OLGuideSettingsOwner(bundle);
        if (!isSettings && !OLGuidePermissionOwner(bundle, window[(id)kCGWindowOwnerName])) continue;
        NSDictionary *raw = window[(id)kCGWindowBounds];
        CGRect bounds;
        if (!raw || !CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)raw, &bounds)
            || CGRectIsEmpty(bounds) || CGRectIsInfinite(bounds)) continue;
        NSValue *rect = [NSValue valueWithRect:OLGuideAppKitRect(bounds, primaryTop)];
        if (isSettings && [window[(id)kCGWindowLayer] integerValue] == 0) {
            [settings addObject:rect];
        } else {
            [dialogs addObject:rect];
        }
    }
    return OLGuideSettingsFrame(settings, dialogs);
}

static NSRect OLGuideVisibleFrame(NSRect settings, NSArray<NSValue *> *screens) {
    NSRect best = NSZeroRect;
    CGFloat largest = 0;
    for (NSValue *screen in screens) {
        CGFloat area = OLGuideArea(NSIntersectionRect(screen.rectValue, settings));
        if (area > largest) { largest = area; best = screen.rectValue; }
    }
    return best;
}

#import "../../src/accessibility_grants.h"

@interface OLAccessibilityGuidePanel : NSPanel
@end
@implementation OLAccessibilityGuidePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface OLGuideBackground : NSView
@end
@implementation OLGuideBackground
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    [[NSColor.windowBackgroundColor colorWithAlphaComponent:1] setFill];
    [[NSBezierPath bezierPathWithRoundedRect:self.bounds xRadius:16 yRadius:16] fill];
}
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    self.needsDisplay = YES;
}
@end

static NSArray<NSString *> *OLGuideSteps(BOOL scoped, BOOL chinese) {
    if (scoped) {
        return @[
            OLGuideText(chinese, @"在「系统与 App 保护覆盖」中点 ＋，选取 OpenLess。", @"In System & App Protection Override, click + and select OpenLess."),
            OLGuideText(chinese, @"点「选取 App」，添加需要听写的应用并允许访问。", @"Choose Apps, add the apps you dictate into and allow access."),
            OLGuideText(chinese, @"如果已有 OpenLess，点 ⓘ 检查允许的 App。", @"Already listed? Use ⓘ to check which apps are allowed.")
        ];
    }
    return @[
        OLGuideText(chinese, @"打开「隐私与安全性」中的「辅助功能」。", @"Open Accessibility in Privacy & Security."),
        OLGuideText(chinese, @"点 ＋，在「应用程序」中选取 OpenLess。", @"Click + and select OpenLess in Applications."),
        OLGuideText(chinese, @"打开 OpenLess 旁的开关，按系统提示确认。", @"Turn on OpenLess and confirm the system prompt.")
    ];
}

static NSString *OLGuideRepairTitle(BOOL chinese, BOOL armed) {
    return armed
        ? OLGuideText(chinese, @"确认移除", @"Confirm removal")
        : OLGuideText(chinese, @"移除旧授权…", @"Remove old access…");
}

static NSString *OLGuideConfirmNotice(BOOL chinese) {
    return OLGuideText(chinese, @"仅重置 OpenLess 的辅助功能权限。之后需要重新授权。", @"Reset only OpenLess access. You will need to grant access again.");
}

static NSString *OLGuideCheckingNotice(BOOL chinese) {
    return OLGuideText(chinese, @"正在检查旧授权…", @"Checking previous access…");
}

static NSString *OLGuideResultNotice(BOOL chinese, BOOL removed) {
    return removed
        ? OLGuideText(chinese, @"已重置。请点 ＋ 重新添加当前 OpenLess。", @"Access reset. Click + to add this copy of OpenLess.")
        : OLGuideText(chinese, @"未重置。请检查其他 OpenLess 是否正在运行，或在设置中移除旧条目。", @"Access unchanged. Check for another running copy or remove the old entry in Settings.");
}

static CGFloat OLGuideMeasureHeight(NSTextField *field, CGFloat width) {
    return ceil([field.cell cellSizeForBounds:NSMakeRect(0.0, 0.0, width, CGFLOAT_MAX)].height);
}

static void OLGuideConfigureNotice(NSTextField *field, BOOL singleLine) {
    field.usesSingleLineMode = singleLine;
    field.cell.wraps = !singleLine;
    field.cell.scrollable = NO;
    field.cell.truncatesLastVisibleLine = NO;
    field.lineBreakMode = singleLine ? NSLineBreakByTruncatingMiddle : NSLineBreakByWordWrapping;
    field.maximumNumberOfLines = singleLine ? 1 : 0;
}

@interface OLAccessibilityGuideController : NSObject <NSWindowDelegate>
@property(nonatomic, strong) OLAccessibilityGuidePanel *window;
@property(nonatomic, strong) NSTimer *timer;
@property(nonatomic, strong) NSButton *repair;
@property(nonatomic, strong) NSTextField *notice;
@property(nonatomic, strong) NSTextField *titleField;
@property(nonatomic, strong) NSButton *closeButton;
@property(nonatomic, copy) NSArray<NSTextField *> *steps;
@property(nonatomic, copy) NSArray<NSTextField *> *indices;
@property(nonatomic, strong) NSMutableDictionary<NSNumber *, NSValue *> *sizes;
@property(nonatomic) NSSize repairSize;
@property(nonatomic) NSTimeInterval startedAt;
@property(nonatomic) CGFloat footerY;
@property(nonatomic) CGFloat footerHeight;
@property(nonatomic) CGFloat splitNoticeWidth;
@property(nonatomic) CGFloat fullNoticeWidth;
@property(nonatomic) BOOL chinese;
@property(nonatomic) BOOL shown;
@property(nonatomic) BOOL closing;
@property(nonatomic) BOOL armed;
@property(nonatomic) BOOL scopedAtStart;
@property(nonatomic) BOOL hadPermissionSheet;
- (instancetype)initWithApplicationURL:(NSURL *)url;
- (instancetype)initWithApplicationURL:(NSURL *)url scoped:(BOOL)scoped chinese:(BOOL)chinese granted:(BOOL)granted stale:(BOOL)stale;
- (void)applyApplicationAppearance;
- (void)close;
- (void)refresh;
@end

static OLAccessibilityGuideController *guideController;

@implementation OLAccessibilityGuideController
- (instancetype)initWithApplicationURL:(NSURL *)url {
    BOOL granted = OLRecordAccess(AXIsProcessTrusted());
    BOOL stale = !granted && OLGrantIdentityChanged(OLCurrentCDHash(),
        [NSUserDefaults.standardUserDefaults dataForKey:OLGrantKey]);
    return [self initWithApplicationURL:url
                                 scoped:OLGuideUsesScopedFlow()
                                chinese:OLGuidePrefersChinese()
                                granted:granted stale:stale];
}
- (instancetype)initWithApplicationURL:(NSURL *)url scoped:(BOOL)scoped chinese:(BOOL)chinese granted:(BOOL)granted stale:(BOOL)stale {
    self = [super init];
    if (!self) return nil;
    _startedAt = NSProcessInfo.processInfo.systemUptime;
    _scopedAtStart = granted;
    _chinese = chinese;
    NSString *windowTitle = OLGuideText(chinese, @"允许 OpenLess 输入文字", @"Allow OpenLess to insert text");
    NSTextField *title = [NSTextField wrappingLabelWithString:windowTitle];
    OLGuideConfigureNotice(title, NO);
    title.textColor = NSColor.labelColor;
    title.font = [NSFont systemFontOfSize:15 weight:NSFontWeightSemibold];
    NSButton *close = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:@"xmark"
        accessibilityDescription:OLGuideText(chinese, @"关闭", @"Close")] target:self action:@selector(close)];
    close.bordered = NO;
    NSArray<NSString *> *steps = OLGuideSteps(scoped, chinese);
    NSMutableArray<NSTextField *> *indices = [NSMutableArray arrayWithCapacity:steps.count];
    NSMutableArray<NSTextField *> *stepFields = [NSMutableArray arrayWithCapacity:steps.count];
    for (NSUInteger i = 0; i < steps.count; i++) {
        NSTextField *index = [NSTextField labelWithString:[NSString stringWithFormat:@"%lu", (unsigned long)i + 1]];
        index.font = [NSFont monospacedDigitSystemFontOfSize:13 weight:NSFontWeightSemibold];
        index.textColor = NSColor.controlAccentColor;
        [indices addObject:index];
        NSTextField *step = [NSTextField wrappingLabelWithString:steps[i]];
        step.textColor = NSColor.labelColor;
        step.font = [NSFont systemFontOfSize:13];
        OLGuideConfigureNotice(step, NO);
        [stepFields addObject:step];
    }
    _notice = [NSTextField wrappingLabelWithString:url.path];
    _notice.toolTip = url.path;
    _notice.textColor = NSColor.secondaryLabelColor;
    _notice.font = [NSFont systemFontOfSize:12];
    NSString *normalRepairTitle = OLGuideRepairTitle(chinese, NO);
    NSString *confirmRepairTitle = OLGuideRepairTitle(chinese, YES);
    _repair = [NSButton buttonWithTitle:normalRepairTitle target:self action:@selector(repairAccess:)];
    _repair.bordered = YES;
    _repair.bezelStyle = NSBezelStyleRounded;
    _repair.font = [NSFont systemFontOfSize:12 weight:NSFontWeightMedium];
    _repair.keyEquivalent = @"";
    [_repair sizeToFit];
    NSSize normalSize = _repair.frame.size;
    _repair.title = confirmRepairTitle;
    [_repair sizeToFit];
    NSSize confirmSize = _repair.frame.size;
    _repair.title = normalRepairTitle;
    CGFloat repairWidth = ceil(MAX(normalSize.width, confirmSize.width));
    CGFloat repairHeight = ceil(MAX(normalSize.height, confirmSize.height));
    NSRect frame = NSMakeRect(0, 0, 462, 205);
    _window = [[OLAccessibilityGuidePanel alloc] initWithContentRect:frame
        styleMask:OLGuideStyle backing:NSBackingStoreBuffered defer:NO];
    _window.hidesOnDeactivate = NO;
    _window.title = windowTitle;
    _window.level = NSFloatingWindowLevel;
    _window.releasedWhenClosed = NO;
    _window.excludedFromWindowsMenu = YES;
    _window.collectionBehavior = OLGuideCollectionBehavior;
    _window.delegate = self;
    _window.opaque = NO;
    _window.backgroundColor = NSColor.clearColor;
    _window.hasShadow = YES;
    _window.movable = NO;
    NSView *content = [[OLGuideBackground alloc] initWithFrame:frame];
    _window.contentView = content;
    [self applyApplicationAppearance];
    [content addSubview:title];
    [content addSubview:close];
    for (NSUInteger i = 0; i < steps.count; ++i) {
        [content addSubview:indices[i]];
        [content addSubview:stepFields[i]];
    }
    _repair.hidden = granted || !stale;
    [content addSubview:_notice];
    [content addSubview:_repair];
    _titleField = title;
    _closeButton = close;
    _steps = [stepFields copy];
    _indices = [indices copy];
    _sizes = [NSMutableDictionary dictionary];
    _repairSize = NSMakeSize(repairWidth, repairHeight);
    OLGuideConfigureNotice(_notice, YES);
    NSSize size = [self layoutForWidth:462 apply:YES];
    [_window setContentSize:size];
    return self;
}

// Reflow instead of clipping the steps or shrinking the type. The notice and
// repair button stack on narrow screens. Measure every possible notice so
// changing the authorization state cannot move the user's click target.
- (NSSize)layoutForWidth:(CGFloat)width apply:(BOOL)apply {
    NSValue *cached = self.sizes[@(width)];
    if (!apply && cached) return cached.sizeValue;
    CGFloat margin = 20;
    CGFloat stepWidth = width - 62;
    CGFloat titleWidth = width - 86;
    CGFloat titleHeight = MAX(24, OLGuideMeasureHeight(self.titleField, titleWidth) + 2);
    CGFloat topArea = MAX(48, titleHeight + 24);
    CGFloat stepsContent = 0;
    CGFloat stepHeights[3] = {0};
    for (NSUInteger i = 0; i < self.steps.count; ++i) {
        stepHeights[i] = OLGuideMeasureHeight(self.steps[i], stepWidth) + 2;
        stepsContent += stepHeights[i];
    }
    BOOL stacked = width < 400;
    CGFloat full = width - 2 * margin;
    CGFloat split = stacked ? full : full - self.repairSize.width - 12;
    CGFloat footerY = 12 + (stacked ? self.repairSize.height + 6 : 0);
    NSTextField *probe = [NSTextField wrappingLabelWithString:@""];
    probe.font = self.notice.font;
    OLGuideConfigureNotice(probe, NO);
    CGFloat footerHeight = MAX(36, self.repairSize.height);
    for (NSString *message in @[OLGuideConfirmNotice(self.chinese), OLGuideCheckingNotice(self.chinese)]) {
        probe.stringValue = message;
        footerHeight = MAX(footerHeight, OLGuideMeasureHeight(probe, split));
    }
    for (NSString *message in @[OLGuideResultNotice(self.chinese, YES), OLGuideResultNotice(self.chinese, NO)]) {
        probe.stringValue = message;
        footerHeight = MAX(footerHeight, OLGuideMeasureHeight(probe, full));
    }
    CGFloat bottom = footerY + footerHeight + 8;
    CGFloat gaps = self.steps.count - 1;
    CGFloat height = MAX(205, ceil(topArea + stepsContent + 8 * gaps + bottom));
    NSSize size = NSMakeSize(width, height);
    self.sizes[@(width)] = [NSValue valueWithSize:size];
    if (!apply) return size;

    self.fullNoticeWidth = full;
    self.splitNoticeWidth = split;
    self.footerY = footerY;
    self.footerHeight = footerHeight;
    self.titleField.preferredMaxLayoutWidth = titleWidth;
    self.titleField.frame = NSMakeRect(margin, height - 14 - titleHeight, titleWidth, titleHeight);
    self.closeButton.frame = NSMakeRect(width - 46, height - 40, 28, 28);
    CGFloat available = height - topArea - bottom;
    CGFloat stepGap = MAX(8, MIN(11, floor((available - stepsContent) / gaps)));
    CGFloat cursorTop = height - topArea - floor(MAX(0, available - stepsContent - stepGap * gaps) / 2);
    for (NSUInteger i = 0; i < self.steps.count; ++i) {
        NSTextField *step = self.steps[i];
        step.preferredMaxLayoutWidth = stepWidth;
        step.frame = NSMakeRect(42, cursorTop - stepHeights[i], stepWidth, stepHeights[i]);
        NSTextField *index = self.indices[i];
        CGFloat indexHeight = OLGuideMeasureHeight(index, 18);
        index.frame = NSMakeRect(margin, cursorTop - indexHeight, 18, indexHeight);
        cursorTop = NSMinY(step.frame) - stepGap;
    }
    CGFloat repairY = stacked ? 12 : footerY + floor((footerHeight - self.repairSize.height) / 2);
    self.repair.frame = NSMakeRect(width - margin - self.repairSize.width, repairY,
                                  self.repairSize.width, self.repairSize.height);
    [self updateNoticeText:self.notice.stringValue singleLineMiddle:self.notice.usesSingleLineMode];
    return size;
}

- (NSRect)placementForSettings:(NSRect)settings visible:(NSRect)visible dialogs:(NSArray<NSValue *> *)dialogs {
    for (NSNumber *width in @[@462, @380, @320, @270, @224]) {
        NSSize size = [self layoutForWidth:width.doubleValue apply:NO];
        NSRect frame = OLGuideFrame(settings, visible, size, dialogs);
        if (!NSIsEmptyRect(frame) && OLGuideOverlap(frame, settings, dialogs) == 0) return frame;
    }
    // No screen quadrant can safely hold even the narrowest readable panel.
    // Stay subscribed so moving Settings or dismissing an alert restores it.
    return NSZeroRect;
}
- (void)updateNoticeText:(NSString *)text singleLineMiddle:(BOOL)singleLine {
    CGFloat width = self.repair.hidden ? self.fullNoticeWidth : self.splitNoticeWidth;
    self.notice.stringValue = text;
    OLGuideConfigureNotice(self.notice, singleLine);
    self.notice.preferredMaxLayoutWidth = singleLine ? 0.0 : width;
    CGFloat textHeight = MIN(self.footerHeight, MAX(1.0, OLGuideMeasureHeight(self.notice, width)));
    CGFloat y = self.footerY + floor((self.footerHeight - textHeight) / 2.0);
    self.notice.frame = NSMakeRect(20.0, y, width, textHeight);
}
- (void)repairAccess:(id)sender {
    (void)sender;
    if (self.closing || self.repair.hidden || !self.repair.enabled) return;
    if (OLRecordAccess(AXIsProcessTrusted())) {
        [self close];
        return;
    }
    if (!self.armed) {
        self.armed = YES;
        [self updateNoticeText:OLGuideConfirmNotice(self.chinese) singleLineMiddle:NO];
        self.repair.title = OLGuideRepairTitle(self.chinese, YES);
        self.repair.hasDestructiveAction = YES;
        self.repair.bezelColor = NSColor.systemRedColor;
        return;
    }
    self.repair.enabled = NO;
    [self updateNoticeText:OLGuideCheckingNotice(self.chinese) singleLineMiddle:NO];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        BOOL removed = OLRemovePreviousGrant();
        dispatch_async(dispatch_get_main_queue(), ^{
            if (self.closing) return;
            self.repair.hidden = YES;
            [self updateNoticeText:OLGuideResultNotice(self.chinese, removed) singleLineMiddle:NO];
        });
    });
}
- (void)applyApplicationAppearance {
    self.window.appearance = NSApp.appearance;
}
- (void)refresh {
    if (self.closing) return;
    [self applyApplicationAppearance];
    NSTimeInterval elapsed = NSProcessInfo.processInfo.systemUptime - self.startedAt;
    if (elapsed > 180) {
        [self close];
        return;
    }
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (!front) {
        // The workspace can briefly have no front app during authorization.
        [self.window orderOut:nil];
        self.shown = NO;
        return;
    }
    BOOL permission = OLGuidePermissionOwner(front.bundleIdentifier, front.localizedName);
    if (!permission && !OLGuideSettingsOwner(front.bundleIdentifier)) {
        if (self.shown || elapsed > 10) [self close];
        return;
    }
    NSMutableArray<NSValue *> *dialogs = [NSMutableArray array];
    NSRect settings = OLGuideLiveWindows(dialogs);
    // The layout timer follows Settings. Check consent only when a sheet closes.
    BOOL hasSheet = permission || dialogs.count > 0;
    BOOL dismissed = self.hadPermissionSheet && !hasSheet;
    self.hadPermissionSheet = hasSheet;
    if (dismissed && !self.scopedAtStart && OLRecordAccess(AXIsProcessTrusted())) {
        [self close];
        return;
    }
    NSMutableArray<NSValue *> *screens = [NSMutableArray array];
    for (NSScreen *screen in NSScreen.screens) {
        [screens addObject:[NSValue valueWithRect:screen.visibleFrame]];
    }
    NSRect visible = OLGuideVisibleFrame(settings, screens);
    NSRect final = [self placementForSettings:settings visible:visible dialogs:dialogs];
    if (NSIsEmptyRect(final)) {
        if (self.shown) [self.window orderOut:nil];
        self.shown = NO;
        return;
    }
    BOOL reduce = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    NSRect old = self.window.frame;
    if (self.shown && NSEqualRects(final, old)) return;
    // An animation across a sheet would briefly obscure its controls. Move
    // directly when switching sides/displays or escaping a new obstacle.
    NSRect path = NSUnionRect(old, final);
    BOOL slide = self.shown && !reduce && NSEqualSizes(old.size, final.size)
        && NSContainsRect(visible, path) && OLGuideOverlap(path, settings, dialogs) == 0;
    if (slide) {
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
            context.duration = 0.10;
            [[self.window animator] setFrame:final display:YES];
        } completionHandler:nil];
        return;
    }
    if (!NSEqualSizes(old.size, final.size)) [self layoutForWidth:NSWidth(final) apply:YES];
    [self.window setFrame:final display:YES];
    if (self.shown) return;
    self.shown = YES;
    self.window.alphaValue = reduce ? 1 : 0;
    [self.window orderFrontRegardless];
    if (!reduce) {
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
            context.duration = 0.16;
            [[self.window animator] setAlphaValue:1];
        } completionHandler:nil];
    }
}
- (void)environmentChanged:(NSNotification *)notification {
    (void)notification;
    __weak OLAccessibilityGuideController *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{ [weakSelf refresh]; });
}
- (void)stopObserving {
    [self.timer invalidate];
    self.timer = nil;
    [NSWorkspace.sharedWorkspace.notificationCenter removeObserver:self];
    [NSNotificationCenter.defaultCenter removeObserver:self];
}
- (void)start {
    [NSWorkspace.sharedWorkspace.notificationCenter addObserver:self selector:@selector(environmentChanged:)
        name:NSWorkspaceDidActivateApplicationNotification object:nil];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(environmentChanged:)
        name:NSApplicationDidChangeScreenParametersNotification object:nil];
    __weak OLAccessibilityGuideController *weakSelf = self;
    self.timer = [NSTimer timerWithTimeInterval:0.12 repeats:YES block:^(NSTimer *timer) {
        (void)timer;
        [weakSelf refresh];
    }];
    self.timer.tolerance = 0.02;
    [NSRunLoop.mainRunLoop addTimer:self.timer forMode:NSRunLoopCommonModes];
    [self refresh];
}
- (void)finishClosing {
    self.window.delegate = nil;
    [self.window orderOut:nil];
    [self.window close];
    self.window = nil;
    if (guideController == self) guideController = nil;
}
- (void)close {
    if (self.closing) return;
    self.closing = YES;
    [self stopObserving];
    self.window.ignoresMouseEvents = YES;
    if (!self.shown || NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion) {
        [self finishClosing];
        return;
    }
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
        context.duration = 0.12;
        [[self.window animator] setAlphaValue:0];
    } completionHandler:^{ [self finishClosing]; }];
}
- (void)windowWillClose:(NSNotification *)notification {
    if (notification.object != self.window) return;
    self.closing = YES;
    [self stopObserving];
    self.window.delegate = nil;
    self.window = nil;
    if (guideController == self) guideController = nil;
}
@end

void openless_show_accessibility_guide(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NSURL *url = NSBundle.mainBundle.bundleURL;
        if (![url.pathExtension.lowercaseString isEqualToString:@"app"]) return;
        if (guideController && !guideController.closing) { [guideController refresh]; return; }
        guideController = [[OLAccessibilityGuideController alloc] initWithApplicationURL:url];
        [guideController start];
    });
}
