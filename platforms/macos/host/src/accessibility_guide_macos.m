#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <math.h>

static const NSWindowStyleMask OLGuideStyle = NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel;
static const NSWindowCollectionBehavior OLGuideCollectionBehavior = NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorMoveToActiveSpace;

static NSString *OLGuideText(NSString *zh, NSString *en) {
    return [[[NSLocale preferredLanguages] firstObject] hasPrefix:@"zh"] ? zh : en;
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

static NSArray<NSString *> *OLGuideSteps(BOOL scoped) {
    if (scoped) {
        return @[
            OLGuideText(@"在「系统与 App 保护覆盖」中点 ＋，选取 OpenLess。", @"In System & App Protection Override, click + and select OpenLess."),
            OLGuideText(@"点「选取 App」，添加需要听写的应用并允许访问。", @"Choose Apps, add the editors you dictate into and allow access."),
            OLGuideText(@"如果已有 OpenLess，点 ⓘ 检查允许的 App。", @"Already listed? Use ⓘ to check which apps are allowed.")
        ];
    }
    return @[
        OLGuideText(@"打开「隐私与安全性」中的「辅助功能」。", @"Open Accessibility in Privacy & Security."),
        OLGuideText(@"点 ＋，在「应用程序」中选取 OpenLess。", @"Click + and select OpenLess in Applications."),
        OLGuideText(@"打开 OpenLess 旁的开关，按系统提示确认。", @"Turn on OpenLess and confirm the system prompt.")
    ];
}

@interface OLAccessibilityGuideController : NSObject <NSWindowDelegate>
@property(nonatomic, strong) OLAccessibilityGuidePanel *window;
@property(nonatomic, strong) NSTimer *timer;
@property(nonatomic, strong) NSButton *repair;
@property(nonatomic, strong) NSTextField *notice;
@property(nonatomic) NSTimeInterval startedAt;
@property(nonatomic) BOOL shown;
@property(nonatomic) BOOL closing;
@property(nonatomic) BOOL armed;
@property(nonatomic) BOOL scopedAtStart;
- (void)applyApplicationAppearance;
- (void)close;
- (void)refresh;
@end

static OLAccessibilityGuideController *guideController;

@implementation OLAccessibilityGuideController
- (instancetype)initWithApplicationURL:(NSURL *)url {
    self = [super init];
    if (!self) return nil;
    _startedAt = NSProcessInfo.processInfo.systemUptime;
    _scopedAtStart = AXIsProcessTrusted();
    NSRect frame = NSMakeRect(0, 0, 462, 205);
    _window = [[OLAccessibilityGuidePanel alloc] initWithContentRect:frame
        styleMask:OLGuideStyle backing:NSBackingStoreBuffered defer:NO];
    _window.hidesOnDeactivate = NO;
    _window.title = OLGuideText(@"允许 OpenLess 输入文字", @"Allow OpenLess to insert text");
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
    NSTextField *title = [NSTextField labelWithString:_window.title];
    title.font = [NSFont systemFontOfSize:15 weight:NSFontWeightSemibold];
    title.frame = NSMakeRect(20, 167, 376, 22);
    [content addSubview:title];
    NSButton *close = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:@"xmark"
        accessibilityDescription:OLGuideText(@"关闭", @"Close")] target:self action:@selector(close)];
    close.bordered = NO;
    close.frame = NSMakeRect(416, 164, 28, 28);
    [content addSubview:close];
    BOOL scoped = NO;
    if (@available(macOS 27.3, *)) scoped = YES;
    NSArray<NSString *> *steps = OLGuideSteps(scoped);
    for (NSUInteger i = 0; i < steps.count; i++) {
        CGFloat y = 131 - i * 36;
        NSTextField *index = [NSTextField labelWithString:[NSString stringWithFormat:@"%lu", (unsigned long)i + 1]];
        index.font = [NSFont monospacedDigitSystemFontOfSize:13 weight:NSFontWeightSemibold];
        index.textColor = NSColor.controlAccentColor;
        index.frame = NSMakeRect(20, y + 9, 18, 18);
        [content addSubview:index];
        NSTextField *step = [NSTextField wrappingLabelWithString:steps[i]];
        step.textColor = NSColor.labelColor;
        step.font = [NSFont systemFontOfSize:13];
        step.frame = NSMakeRect(42, y - 5, 400, 33);
        [content addSubview:step];
    }
    _notice = [NSTextField wrappingLabelWithString:url.path];
    _notice.toolTip = url.path;
    _notice.lineBreakMode = NSLineBreakByTruncatingMiddle;
    _notice.textColor = NSColor.secondaryLabelColor;
    _notice.font = [NSFont systemFontOfSize:12];
    _notice.frame = NSMakeRect(20, 10, 262, 34);
    [content addSubview:_notice];
    _repair = [NSButton buttonWithTitle:OLGuideText(@"移除旧授权…", @"Remove old access…")
        target:self action:@selector(repairAccess:)];
    _repair.bordered = NO;
    _repair.contentTintColor = NSColor.controlAccentColor;
    _repair.frame = NSMakeRect(282, 14, 164, 28);
    _repair.hidden = _scopedAtStart;
    [content addSubview:_repair];
    return self;
}
- (void)repairAccess:(id)sender {
    (void)sender;
    if (self.closing || !self.repair.enabled || self.scopedAtStart || AXIsProcessTrusted()) return;
    if (!self.armed) {
        self.armed = YES;
        self.notice.stringValue = OLGuideText(@"仅重置 OpenLess 的辅助功能权限。之后需要重新授权。", @"Reset only OpenLess access. You will need to grant access again.");
        self.repair.title = OLGuideText(@"确认移除", @"Confirm removal");
        return;
    }
    self.repair.enabled = NO;
    self.notice.stringValue = OLGuideText(@"正在检查旧授权…", @"Checking previous access…");
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        BOOL removed = OLRemovePreviousGrant(YES);
        dispatch_async(dispatch_get_main_queue(), ^{
            if (self.closing) return;
            self.repair.hidden = YES;
            self.notice.frame = NSMakeRect(20, 10, 418, 34);
            self.notice.stringValue = removed
                ? OLGuideText(@"已重置。请点 ＋ 重新添加当前 OpenLess。", @"Access reset. Click + to add this copy of OpenLess.")
                : OLGuideText(@"未重置。请检查其他 OpenLess 是否正在运行，或在设置中移除旧条目。", @"Access unchanged. Check for another running copy or remove the old entry in Settings.");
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
    NSRect final = OLGuideFrame(settings, target.visibleFrame, NSMakeSize(462, 205));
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
