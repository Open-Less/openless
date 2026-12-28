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

static NSRect OLGuideFrame(NSRect settings, NSRect visible, NSSize size) {
    CGFloat margin = 8;
    size.width = MIN(size.width, MAX(1, visible.size.width - 2 * margin));
    size.height = MIN(size.height, MAX(1, visible.size.height - 2 * margin));
    CGFloat x = NSMidX(settings) - size.width / 2;
    CGFloat y = NSMinY(settings) - margin - size.height;
    // Keep the helper reachable on small displays, preferring the free space above Settings.
    if (y < NSMinY(visible) + margin && NSMaxY(settings) + margin + size.height <= NSMaxY(visible) - margin) {
        y = NSMaxY(settings) + margin;
    }
    x = MAX(NSMinX(visible) + margin, MIN(x, NSMaxX(visible) - margin - size.width));
    y = MAX(NSMinY(visible) + margin, MIN(y, NSMaxY(visible) - margin - size.height));
    return NSMakeRect(x, y, size.width, size.height);
}

static BOOL OLSettingsWindowFrame(NSRect *frame) {
    NSArray<NSRunningApplication *> *apps = [NSRunningApplication runningApplicationsWithBundleIdentifier:@"com.apple.systempreferences"];
    if (apps.count == 0) return NO;
    // Required metadata (PID, layer and bounds) works without requesting screen recording.
    NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
    CGFloat primaryTop = NSScreen.screens.firstObject.frame.size.height;
    for (NSDictionary *window in windows) {
        pid_t pid = [window[(id)kCGWindowOwnerPID] intValue];
        BOOL settings = NO;
        for (NSRunningApplication *app in apps) if (app.processIdentifier == pid) settings = YES;
        if (!settings || [window[(id)kCGWindowLayer] integerValue] != 0) continue;
        CGRect bounds;
        if (!CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)window[(id)kCGWindowBounds], &bounds)) continue;
        if (bounds.size.width < 200 || bounds.size.height < 150) continue;
        *frame = OLGuideAppKitRect(bounds, primaryTop);
        return YES;
    }
    return NO;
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
- (instancetype)initWithApplicationURL:(NSURL *)url;
- (instancetype)initWithApplicationURL:(NSURL *)url scoped:(BOOL)scoped chinese:(BOOL)chinese granted:(BOOL)granted;
- (void)applyApplicationAppearance;
- (void)close;
- (void)refresh;
@end

static OLAccessibilityGuideController *guideController;

@implementation OLAccessibilityGuideController
- (instancetype)initWithApplicationURL:(NSURL *)url {
    return [self initWithApplicationURL:url
                                 scoped:OLGuideUsesScopedFlow()
                                chinese:OLGuidePrefersChinese()
                                granted:AXIsProcessTrusted()];
}
- (instancetype)initWithApplicationURL:(NSURL *)url scoped:(BOOL)scoped chinese:(BOOL)chinese granted:(BOOL)granted {
    self = [super init];
    if (!self) return nil;
    _startedAt = NSProcessInfo.processInfo.systemUptime;
    _scopedAtStart = granted;
    _chinese = chinese;
    CGFloat width = 462.0;
    CGFloat margin = 20.0;
    CGFloat stepWidth = width - 62.0;
    NSString *windowTitle = OLGuideText(chinese, @"允许 OpenLess 输入文字", @"Allow OpenLess to insert text");
    NSTextField *title = [NSTextField labelWithString:windowTitle];
    title.textColor = NSColor.labelColor;
    title.font = [NSFont systemFontOfSize:15 weight:NSFontWeightSemibold];
    NSButton *close = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:@"xmark"
        accessibilityDescription:OLGuideText(chinese, @"关闭", @"Close")] target:self action:@selector(close)];
    close.bordered = NO;
    NSArray<NSString *> *steps = OLGuideSteps(scoped, chinese);
    NSMutableArray<NSTextField *> *indices = [NSMutableArray arrayWithCapacity:steps.count];
    NSMutableArray<NSTextField *> *stepFields = [NSMutableArray arrayWithCapacity:steps.count];
    CGFloat indexHeights[3] = {0.0, 0.0, 0.0};
    CGFloat stepHeights[3] = {0.0, 0.0, 0.0};
    CGFloat stepsContent = 0.0;
    for (NSUInteger i = 0; i < steps.count; i++) {
        NSTextField *index = [NSTextField labelWithString:[NSString stringWithFormat:@"%lu", (unsigned long)i + 1]];
        index.font = [NSFont monospacedDigitSystemFontOfSize:13 weight:NSFontWeightSemibold];
        index.textColor = NSColor.controlAccentColor;
        [indices addObject:index];
        NSTextField *step = [NSTextField wrappingLabelWithString:steps[i]];
        step.textColor = NSColor.labelColor;
        step.font = [NSFont systemFontOfSize:13];
        OLGuideConfigureNotice(step, NO);
        step.preferredMaxLayoutWidth = stepWidth;
        [stepFields addObject:step];
        if (i < 3) {
            indexHeights[i] = OLGuideMeasureHeight(index, 18.0);
            stepHeights[i] = OLGuideMeasureHeight(step, stepWidth) + 2.0;
            stepsContent += stepHeights[i];
        }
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
    _fullNoticeWidth = width - 2.0 * margin;
    _splitNoticeWidth = _fullNoticeWidth - repairWidth - 12.0;
    _footerY = 12.0;
    OLGuideConfigureNotice(_notice, NO);
    CGFloat noticeHeight = MAX(36.0, repairHeight);
    _notice.stringValue = OLGuideConfirmNotice(chinese);
    noticeHeight = MAX(noticeHeight, OLGuideMeasureHeight(_notice, _splitNoticeWidth));
    _notice.stringValue = OLGuideCheckingNotice(chinese);
    noticeHeight = MAX(noticeHeight, OLGuideMeasureHeight(_notice, _splitNoticeWidth));
    _notice.stringValue = OLGuideResultNotice(chinese, YES);
    noticeHeight = MAX(noticeHeight, OLGuideMeasureHeight(_notice, _fullNoticeWidth));
    _notice.stringValue = OLGuideResultNotice(chinese, NO);
    noticeHeight = MAX(noticeHeight, OLGuideMeasureHeight(_notice, _fullNoticeWidth));
    _footerHeight = ceil(noticeHeight);
    CGFloat minStepGap = 8.0;
    CGFloat topArea = 48.0;
    CGFloat stepsBottom = _footerY + _footerHeight + 8.0;
    CGFloat gapCount = steps.count > 1 ? (CGFloat)(steps.count - 1) : 0.0;
    CGFloat requiredHeight = topArea + stepsContent + minStepGap * gapCount + stepsBottom;
    CGFloat height = MAX(205.0, ceil(requiredHeight));
    NSRect frame = NSMakeRect(0.0, 0.0, width, height);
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
    title.frame = NSMakeRect(margin, height - 38.0, 376.0, 24.0);
    [content addSubview:title];
    close.frame = NSMakeRect(416.0, height - 40.0, 28.0, 28.0);
    [content addSubview:close];
    CGFloat stepsTop = height - topArea;
    CGFloat available = stepsTop - stepsBottom;
    CGFloat stepGap = gapCount > 0.0 ? MAX(minStepGap, MIN(11.0, floor((available - stepsContent) / gapCount))) : 0.0;
    CGFloat blockHeight = stepsContent + stepGap * gapCount;
    CGFloat cursorTop = stepsTop - floor(MAX(0.0, available - blockHeight) / 2.0);
    for (NSUInteger i = 0; i < steps.count && i < 3; i++) {
        CGFloat stepY = cursorTop - stepHeights[i];
        NSTextField *step = stepFields[i];
        step.frame = NSMakeRect(42.0, stepY, stepWidth, stepHeights[i]);
        NSTextField *index = indices[i];
        index.frame = NSMakeRect(margin, NSMaxY(step.frame) - indexHeights[i], 18.0, indexHeights[i]);
        [content addSubview:index];
        [content addSubview:step];
        cursorTop = stepY - stepGap;
    }
    _repair.frame = NSMakeRect(width - margin - repairWidth, _footerY + floor((_footerHeight - repairHeight) / 2.0), repairWidth, repairHeight);
    _repair.hidden = _scopedAtStart;
    [content addSubview:_notice];
    [content addSubview:_repair];
    [self updateNoticeText:url.path singleLineMiddle:YES];
    return self;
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
    if (self.closing || !self.repair.enabled || self.scopedAtStart || AXIsProcessTrusted()) return;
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
        BOOL removed = OLRemovePreviousGrant(YES);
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
    if (elapsed > 180 || (!self.scopedAtStart && AXIsProcessTrusted())) {
        if (AXIsProcessTrusted()) OLNoteTrustedBuild();
        [self close];
        return;
    }
    NSRect settings;
    if (!OLSettingsWindowFrame(&settings)) {
        if (self.shown || elapsed > 10) [self close];
        return;
    }
    NSString *front = NSWorkspace.sharedWorkspace.frontmostApplication.bundleIdentifier;
    if (![front isEqualToString:@"com.apple.systempreferences"]) {
        if (self.shown) [self close];
        return;
    }
    NSScreen *target = nil;
    CGFloat largest = 0;
    for (NSScreen *screen in NSScreen.screens) {
        NSRect overlap = NSIntersectionRect(screen.frame, settings);
        CGFloat area = overlap.size.width * overlap.size.height;
        if (area > largest) { largest = area; target = screen; }
    }
    if (!target) { [self close]; return; }
    NSRect final = OLGuideFrame(settings, target.visibleFrame, self.window.frame.size);
    if (self.shown) {
        if (!NSEqualRects(final, self.window.frame)) [self.window setFrame:final display:YES];
        return;
    }
    self.shown = YES;
    BOOL reduce = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    [self.window setFrame:reduce ? final : NSOffsetRect(final, 0, -5) display:NO];
    self.window.alphaValue = reduce ? 1 : 0;
    [self.window orderFrontRegardless];
    if (!reduce) {
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
            context.duration = 0.16;
            [[self.window animator] setFrame:final display:YES];
            [[self.window animator] setAlphaValue:1];
        } completionHandler:nil];
    }
}
- (void)start {
    __weak OLAccessibilityGuideController *weakSelf = self;
    self.timer = [NSTimer scheduledTimerWithTimeInterval:0.4 repeats:YES block:^(NSTimer *timer) {
        (void)timer;
        [weakSelf refresh];
    }];
    self.timer.tolerance = 0.1;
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
    [self.timer invalidate];
    self.timer = nil;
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
    [self.timer invalidate];
    self.timer = nil;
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
