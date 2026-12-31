#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#include <math.h>

// Skydive-style external frosted permission guide. Fully self-contained: the
// contract test compiles this file alone with only AppKit and
// ApplicationServices, so every helper lives here and nothing may call
// symbols from `accessibility.m`, Security, ServiceManagement, or tccutil.
// Host-side reactions (granted refresh, snapshots) arrive through the C
// callback pointers registered by the desktop binary; they default to NULL
// and are simply skipped in the standalone test binary.

static const NSWindowStyleMask OLGuideStyle = NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel;
static const NSWindowCollectionBehavior OLGuideCollectionBehavior = NSWindowCollectionBehaviorTransient | NSWindowCollectionBehaviorMoveToActiveSpace;

static const CGFloat OLGuideWidth = 356.0;
static const CGFloat OLGuideGap = 8;            // clearance around dialogs and file panels
static const CGFloat OLGuideSettingsGap = 12;   // clearance around the System Settings window
static const NSTimeInterval OLGuideTimeout = 180;
static const NSTimeInterval OLGuidePollInterval = 0.5;

// Fixed permission kinds shared with the desktop host. Screen recording is
// intentionally not a kind.
static const int OLGuideKindLegacyAccessibility = 0;
static const int OLGuideKindScopedAccessibility = 1;
static const int OLGuideKindInputMonitoring = 2;
static const int OLGuideKindMicrophone = 3;

typedef void (*OLGuideGrantedCallback)(void);
typedef int (*OLGuideCheckCallback)(int kind);

static OLGuideGrantedCallback olGuideGrantedCallback = NULL;
static OLGuideCheckCallback olGuideCheckCallback = NULL;

void openless_set_permission_guide_granted_callback(OLGuideGrantedCallback callback) {
    olGuideGrantedCallback = callback;
}

void openless_set_permission_guide_check_callback(OLGuideCheckCallback callback) {
    olGuideCheckCallback = callback;
}

static BOOL OLGuidePrefersChinese(void) {
    return [[[NSLocale preferredLanguages] firstObject] hasPrefix:@"zh"];
}

static NSString *OLGuideText(BOOL chinese, NSString *zh, NSString *en) {
    return chinese ? zh : en;
}

// Quartz window bounds use the primary display's top-left origin; AppKit uses bottom-left.
static NSRect OLGuideAppKitRect(CGRect bounds, CGFloat primaryTop) {
    return NSMakeRect(bounds.origin.x, primaryTop - CGRectGetMaxY(bounds), bounds.size.width, bounds.size.height);
}

static CGFloat OLGuideArea(NSRect frame) {
    return NSIsEmptyRect(frame) ? 0 : NSWidth(frame) * NSHeight(frame);
}

// Positive-area intersection only: shared edges are not an overlap.
static BOOL OLGuideRectsOverlap(NSRect a, NSRect b) {
    return !NSIsEmptyRect(NSIntersectionRect(a, b));
}

static NSRect OLGuideClamped(NSPoint origin, NSRect available, NSSize size) {
    CGFloat x = MAX(NSMinX(available), MIN(origin.x, NSMaxX(available) - size.width));
    CGFloat y = MAX(NSMinY(available), MIN(origin.y, NSMaxY(available) - size.height));
    return NSMakeRect(x, y, size.width, size.height);
}

static CGFloat OLGuideOverlap(NSRect frame, NSRect settings, NSArray<NSValue *> *dialogs) {
    CGFloat area = OLGuideArea(NSIntersectionRect(frame, NSInsetRect(settings, -OLGuideSettingsGap, -OLGuideSettingsGap)));
    for (NSValue *value in dialogs) {
        NSRect padded = NSInsetRect(value.rectValue, -OLGuideGap, -OLGuideGap);
        area += OLGuideArea(NSIntersectionRect(frame, padded));
    }
    return area;
}

// Boolean version used on hot paths where only "is it clear" matters.
static BOOL OLGuidePathIsClear(NSRect frame, NSRect settings, NSArray<NSValue *> *dialogs) {
    if (OLGuideRectsOverlap(frame, NSInsetRect(settings, -OLGuideSettingsGap, -OLGuideSettingsGap))) return NO;
    for (NSValue *value in dialogs) {
        if (OLGuideRectsOverlap(frame, NSInsetRect(value.rectValue, -OLGuideGap, -OLGuideGap))) return NO;
    }
    return YES;
}

// Return the best candidate for this size. The controller tries narrower,
// wrapped layouts before suppressing a guide with unavoidable overlap.
static NSRect OLGuideFrame(NSRect settings, NSRect visible, NSSize size, NSArray<NSValue *> *dialogs) {
    NSRect available = NSInsetRect(visible, OLGuideGap, OLGuideGap);
    if (size.width <= 0 || size.height <= 0 || size.width > NSWidth(available)
        || size.height > NSHeight(available) || NSIsEmptyRect(settings)) return NSZeroRect;
    CGFloat midX = floor(NSMidX(settings) - size.width / 2);
    CGFloat midY = floor(NSMidY(settings) - size.height / 2);
    CGFloat right = NSMaxX(settings) + OLGuideSettingsGap;
    CGFloat left = NSMinX(settings) - OLGuideSettingsGap - size.width;
    CGFloat below = NSMinY(settings) - OLGuideSettingsGap - size.height;
    CGFloat above = NSMaxY(settings) + OLGuideSettingsGap;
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

// Touch ID / password and other security agents only. A narrower set than the
// obstacle list: user notification dialogs are not authentication steps.
static BOOL OLGuideAuthAgentOwner(NSString *bundle, NSString *name) {
    static NSSet<NSString *> *agents;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        agents = [NSSet setWithArray:@[@"securityagent", @"localauthentication",
            @"localauthenticationremoteservice", @"authorizationhost",
            @"authenticationservicesagent", @"securityagentservice",
            @"coreautha", @"coreauthd", @"coreauthui"]];
    });
    NSString *identifier = bundle.lowercaseString;
    if (identifier.length && ![identifier hasPrefix:@"com.apple."]) return NO;
    return [identifier isEqualToString:@"com.apple.security.agent"]
        || [identifier isEqualToString:@"com.apple.localauthentication.uiagent"]
        || [agents containsObject:name.lowercaseString]
        || [agents containsObject:[identifier componentsSeparatedByString:@"."].lastObject];
}

static BOOL OLGuideFilePanelOwner(NSString *bundle, NSString *name) {
    return [name.lowercaseString containsString:@"openandsavepanel"]
        || [bundle.lowercaseString containsString:@"openandsavepanel"];
}

// The guide closes only when the user deliberately returns to OpenLess itself.
// System Settings, security agents and file pickers activating never close it,
// and there is no time-based grace window to misjudge.
static BOOL OLGuideShouldCloseForForeground(NSString *frontBundle, NSString *ownBundle) {
    return frontBundle.length && ownBundle.length && [frontBundle isEqualToString:ownBundle];
}

// Observed, purely external signals. No Accessibility tree of other apps is
// read; only window ownership, layer, bounds and the frontmost app matter.
typedef struct OLGuideObservedSignals {
    int settings_frontmost;      // System Settings is the frontmost app
    int settings_rect_valid;     // a System Settings main window was observed
    int auth_dialog_visible;     // Touch ID / password or security agent dialog
    int warning_sheet_visible;   // a large modal warning sheet is up
    int file_panel_visible;      // the openAndSavePanelService picker is up
    int permission_granted;      // handled by the granted callback, not steps
} OLGuideObservedSignals;

static int OLGuideStepCount(int kind) {
    switch (kind) {
        case OLGuideKindScopedAccessibility: return 5;
        case OLGuideKindLegacyAccessibility:
        case OLGuideKindInputMonitoring: return 4;
        case OLGuideKindMicrophone: return 3;
        default: return 0;
    }
}

// The step that guides choosing (or dragging) OpenLess in the picker. Kind 3
// has no picker, so its file step is "none".
static int OLGuideFileStep(int kind) {
    switch (kind) {
        case OLGuideKindLegacyAccessibility:
        case OLGuideKindScopedAccessibility:
        case OLGuideKindInputMonitoring: return 1;
        default: return -1;
    }
}

static int OLGuideAuthStep(int kind) {
    switch (kind) {
        case OLGuideKindScopedAccessibility: return 4;
        case OLGuideKindLegacyAccessibility: return 3;
        case OLGuideKindInputMonitoring:
        case OLGuideKindMicrophone: return 2;
        default: return -1;
    }
}

static int OLGuideWarningStep(int kind) {
    return kind == OLGuideKindScopedAccessibility ? 3 : -1;
}

// Pure step machine: signals in, next highlighted step out. Without signals
// the current step is kept (no guessing, no flicker). Steps only move forward
// except for the file picker, which intentionally rewinds to the choose step
// so the draggable card can guide the user.
static int OLGuideNextStep(int kind, int current_step, OLGuideObservedSignals signals) {
    int count = OLGuideStepCount(kind);
    if (count == 0) return current_step;
    current_step = MIN(MAX(current_step, 0), count - 1);
    int target = current_step;
    int fileStep = OLGuideFileStep(kind);
    if (signals.file_panel_visible && fileStep >= 0) {
        target = fileStep;
    } else if (signals.auth_dialog_visible && OLGuideAuthStep(kind) >= 0) {
        target = OLGuideAuthStep(kind);
    } else if (signals.warning_sheet_visible && OLGuideWarningStep(kind) >= 0) {
        target = OLGuideWarningStep(kind);
    }
    if (!signals.file_panel_visible && target < current_step) target = current_step;
    return MIN(MAX(target, 0), count - 1);
}

static NSString *OLGuideTitle(int kind, BOOL chinese) {
    switch (kind) {
        case OLGuideKindScopedAccessibility:
            return OLGuideText(chinese, @"设备控制与数据访问", @"Device Control and Data Access");
        case OLGuideKindInputMonitoring:
            return OLGuideText(chinese, @"输入监控", @"Input Monitoring");
        case OLGuideKindMicrophone:
            return OLGuideText(chinese, @"麦克风", @"Microphone");
        default:
            return OLGuideText(chinese, @"辅助功能", @"Accessibility");
    }
}

static NSArray<NSString *> *OLGuideSteps(int kind, BOOL chinese) {
    switch (kind) {
        case OLGuideKindScopedAccessibility:
            return @[
                OLGuideText(chinese, @"点列表下方的「＋」。", @"Click + below the app list."),
                OLGuideText(chinese, @"在「最近请求」或「应用程序」中选取 OpenLess，或将下方 OpenLess 卡片拖入列表。",
                    @"Choose OpenLess under Recently Requested, or drag the OpenLess card below into the list."),
                OLGuideText(chinese, @"点「覆盖系统保护」，允许 OpenLess 控制你的 Mac。",
                    @"Click Override System Protections to let OpenLess control your Mac."),
                OLGuideText(chinese, @"阅读每条警告并点「好」，然后点「允许系统与 App 保护覆盖」。",
                    @"Read and click OK for each warning, then click Allow System & App Protection Override."),
                OLGuideText(chinese, @"使用触控 ID，或点「使用密码…」输入密码并点「修改设置」。",
                    @"Use Touch ID, or click Use Password…, enter your password and click Modify Settings."),
            ];
        case OLGuideKindInputMonitoring:
            return @[
                OLGuideText(chinese, @"在「输入监控」中点 ＋。", @"Click + in Input Monitoring."),
                OLGuideText(chinese, @"在「应用程序」中选取 OpenLess，或将下方 OpenLess 卡片拖入列表。",
                    @"Select OpenLess in Applications, or drag the OpenLess card below into the list."),
                OLGuideText(chinese, @"用触控 ID 或密码确认修改。", @"Confirm the change with Touch ID or your password."),
                OLGuideText(chinese, @"按系统提示允许后返回 OpenLess。", @"Allow it in the system prompt, then return to OpenLess."),
            ];
        case OLGuideKindMicrophone:
            return @[
                OLGuideText(chinese, @"在「麦克风」列表中找到 OpenLess。", @"Find OpenLess in the Microphone list."),
                OLGuideText(chinese, @"打开 OpenLess 右侧的开关。", @"Turn on the switch next to OpenLess."),
                OLGuideText(chinese, @"在系统确认框点「允许」，随后自动返回。",
                    @"Click Allow in the system confirmation dialog; you will return automatically."),
            ];
        default:
            return @[
                OLGuideText(chinese, @"在「隐私与安全性」的「辅助功能」中点 ＋。",
                    @"Click + in Accessibility under Privacy & Security."),
                OLGuideText(chinese, @"在「应用程序」中选取 OpenLess，或将下方 OpenLess 卡片拖入列表。",
                    @"Select OpenLess in Applications, or drag the OpenLess card below into the list."),
                OLGuideText(chinese, @"打开 OpenLess 旁的开关。", @"Turn on the OpenLess switch."),
                OLGuideText(chinese, @"按系统提示用触控 ID 或密码确认。",
                    @"Confirm with Touch ID or your password when prompted."),
            ];
    }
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

static OLGuideObservedSignals OLGuideObserveWindows(NSRect *settingsFrame, NSMutableArray<NSValue *> *dialogs) {
    OLGuideObservedSignals signals = {0, 0, 0, 0, 0, 0};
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
            NSString *name = window[(id)kCGWindowOwnerName];
            if (OLGuideFilePanelOwner(bundle, name)) {
                signals.file_panel_visible = 1;
            } else if (OLGuideAuthAgentOwner(bundle, name)) {
                signals.auth_dialog_visible = 1;
            } else if (NSWidth(rect.rectValue) >= 420 && NSHeight(rect.rectValue) >= 320) {
                signals.warning_sheet_visible = 1;
            }
        }
    }
    *settingsFrame = OLGuideSettingsFrame(settings, dialogs);
    signals.settings_rect_valid = NSIsEmptyRect(*settingsFrame) ? 0 : 1;
    return signals;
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

static NSVisualEffectView *OLGuideEffectView(NSRect frame) {
    NSVisualEffectView *effect = [[NSVisualEffectView alloc] initWithFrame:frame];
    effect.material = NSVisualEffectMaterialPopover;
    effect.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    effect.state = NSVisualEffectStateActive;
    effect.wantsLayer = YES;
    effect.layer.cornerRadius = 16;
    effect.layer.borderWidth = 1;
    effect.layer.masksToBounds = YES;
    effect.layer.borderColor = [NSColor.labelColor colorWithAlphaComponent:0.12].CGColor;
    return effect;
}

@interface OLGuideHairline : NSView
@end
@implementation OLGuideHairline
- (instancetype)initWithFrame:(NSRect)frameRect {
    self = [super initWithFrame:frameRect];
    if (self) self.wantsLayer = YES;
    return self;
}
- (BOOL)wantsUpdateLayer { return YES; }
- (void)updateLayer {
    self.layer.backgroundColor = NSColor.separatorColor.CGColor;
}
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    [self.layer setNeedsDisplay];
}
@end

// Step number circle. Tag 1001 so tests can identify badges precisely.
@interface OLGuideBadge : NSView
@property(nonatomic) NSInteger olTag;
@property(nonatomic) BOOL active;
@property(nonatomic, copy) NSString *number;
@end
@implementation OLGuideBadge
- (void)drawRect:(NSRect)dirty {
    (void)dirty;
    NSRect circleRect = NSInsetRect(self.bounds, 1, 1);
    [[NSBezierPath bezierPathWithOvalInRect:circleRect] addClip];
    if (self.active) {
        [NSColor.controlAccentColor setFill];
    } else {
        [[NSColor.grayColor colorWithAlphaComponent:0.18] setFill];
    }
    [[NSBezierPath bezierPathWithOvalInRect:circleRect] fill];
    NSString *text = self.number ?: @"";
    NSDictionary *attributes = @{
        NSFontAttributeName: [NSFont monospacedDigitSystemFontOfSize:13 weight:NSFontWeightSemibold],
        NSForegroundColorAttributeName: self.active ? NSColor.whiteColor : NSColor.secondaryLabelColor,
    };
    NSSize textSize = [text sizeWithAttributes:attributes];
    NSPoint origin = NSMakePoint(NSMidX(circleRect) - textSize.width / 2,
        NSMidY(circleRect) - textSize.height / 2);
    [text drawAtPoint:origin withAttributes:attributes];
}
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    self.needsDisplay = YES;
}
@end

// Step row container. olTag identifies rows precisely in tests; the
// highlighted row carries the light accent background like the reference.
@class OLGuideAppCardView;

@interface OLGuideStepRow : NSView
@property(nonatomic) NSInteger olTag;
@property(nonatomic, strong) OLGuideBadge *badge;
@property(nonatomic, strong) NSTextField *label;
@property(nonatomic, strong) OLGuideAppCardView *card;
@property(nonatomic, getter=isHighlightedRow) BOOL highlightedRow;
@end
@implementation OLGuideStepRow
- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.olTag = 2001;
        self.wantsLayer = YES;
        self.layer.cornerRadius = 10;
    }
    return self;
}
- (void)setHighlightedRow:(BOOL)highlightedRow {
    _highlightedRow = highlightedRow;
    self.layer.backgroundColor = highlightedRow
        ? [NSColor.controlAccentColor colorWithAlphaComponent:0.13].CGColor
        : NULL;
}
@end

// The draggable OpenLess card shown inside the highlighted file step while the
// system open panel is up. Carries the app bundle URL as a pasteboard writer
// so the user can drag it into the file list.
@interface OLGuideAppCardView : NSView <NSDraggingSource>
@property(nonatomic) NSInteger olTag;
@property(nonatomic, strong) NSURL *appURL;
@property(nonatomic, strong) NSImageView *iconView;
@property(nonatomic, strong) NSTextField *nameField;
@end
@implementation OLGuideAppCardView
- (instancetype)initWithFrame:(NSRect)frame appURL:(NSURL *)url {
    self = [super initWithFrame:frame];
    if (self) {
        self.olTag = 3001;
        self.appURL = url;
        self.wantsLayer = YES;
        self.layer.cornerRadius = 8;
        self.layer.borderWidth = 1;
        [self refreshCardColors];
        NSImage *icon = [[NSWorkspace.sharedWorkspace iconForFile:url.path] copy];
        if (!icon) icon = [NSImage imageNamed:NSImageNameApplicationIcon];
        [icon setSize:NSMakeSize(20, 20)];
        self.iconView = [NSImageView imageViewWithImage:icon];
        NSString *name = [[NSFileManager defaultManager] displayNameAtPath:url.path];
        if ([name.pathExtension.lowercaseString isEqualToString:@"app"]) {
            name = [name stringByDeletingPathExtension];
        }
        if (!name.length) name = @"OpenLess";
        self.nameField = [NSTextField labelWithString:name];
        self.nameField.font = [NSFont systemFontOfSize:12];
        self.nameField.textColor = NSColor.labelColor;
        self.nameField.lineBreakMode = NSLineBreakByTruncatingTail;
        [self addSubview:self.iconView];
        [self addSubview:self.nameField];
        self.accessibilityLabel = name;
    }
    return self;
}
- (void)refreshCardColors {
    self.layer.backgroundColor = NSColor.controlBackgroundColor.CGColor;
    self.layer.borderColor = [NSColor.labelColor colorWithAlphaComponent:0.10].CGColor;
}
- (void)viewDidChangeEffectiveAppearance {
    [super viewDidChangeEffectiveAppearance];
    [self refreshCardColors];
}
- (void)layout {
    [super layout];
    NSRect bounds = self.bounds;
    CGFloat inset = 8;
    CGFloat iconSize = 20;
    self.iconView.frame = NSMakeRect(inset, floor((NSHeight(bounds) - iconSize) / 2), iconSize, iconSize);
    CGFloat nameX = inset + iconSize + 8;
    self.nameField.frame = NSMakeRect(nameX, floor((NSHeight(bounds) - 16) / 2),
        MAX(0, NSWidth(bounds) - nameX - inset), 16);
}
- (void)mouseDown:(NSEvent *)event {
    if (!self.appURL) return;
    NSDraggingItem *item = [[NSDraggingItem alloc] initWithPasteboardWriter:self.appURL];
    NSImage *icon = [[NSWorkspace.sharedWorkspace iconForFile:self.appURL.path] copy];
    if (!icon) icon = [NSImage imageNamed:NSImageNameApplicationIcon];
    [icon setSize:NSMakeSize(24, 24)];
    [item setDraggingFrame:NSInsetRect(self.bounds, 2, 2) contents:icon];
    [self beginDraggingSessionWithItems:@[item] event:event source:self];
}
- (NSDragOperation)draggingSession:(NSDraggingSession *)session
    sourceOperationMaskForDraggingContext:(NSDraggingContext)context {
    (void)session;
    (void)context;
    return NSDragOperationCopy;
}
@end

@interface OLAccessibilityGuidePanel : NSPanel
@end
@implementation OLAccessibilityGuidePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface OLAccessibilityGuideController : NSObject <NSWindowDelegate>
@property(nonatomic, strong) OLAccessibilityGuidePanel *window;
@property(nonatomic, strong) NSTimer *timer;
@property(nonatomic) int kind;
@property(nonatomic) int currentStep;
@property(nonatomic, strong) NSTextField *titleField;
@property(nonatomic, strong) NSButton *closeButton;
@property(nonatomic, strong) OLGuideHairline *hairline;
@property(nonatomic, strong) NSTextField *footer;
@property(nonatomic, strong) OLGuideAppCardView *card;
@property(nonatomic, copy) NSArray<OLGuideStepRow *> *rows;
@property(nonatomic, strong) NSMutableDictionary<NSNumber *, NSValue *> *sizes;
@property(nonatomic) NSTimeInterval startedAt;
@property(nonatomic) BOOL shown;
@property(nonatomic) BOOL closing;
@property(nonatomic) BOOL grantedFired;
- (instancetype)initWithApplicationURL:(NSURL *)url kind:(int)kind chinese:(BOOL)chinese granted:(BOOL)granted;
- (void)applyApplicationAppearance;
- (void)applySignals:(OLGuideObservedSignals)signals;
- (void)evaluatePermissionAndAdvance;
- (void)refresh;
- (void)start;
- (void)close;
@end

static OLAccessibilityGuideController *guideController;

@implementation OLAccessibilityGuideController
- (instancetype)initWithApplicationURL:(NSURL *)url kind:(int)kind chinese:(BOOL)chinese granted:(BOOL)granted {
    if (OLGuideStepCount(kind) == 0) return nil;
    self = [super init];
    if (!self) return nil;
    _kind = kind;
    _startedAt = NSProcessInfo.processInfo.systemUptime;
    NSString *title = OLGuideTitle(kind, chinese);
    NSTextField *titleField = [NSTextField wrappingLabelWithString:title];
    OLGuideConfigureNotice(titleField, NO);
    titleField.textColor = NSColor.labelColor;
    titleField.font = [NSFont systemFontOfSize:14 weight:NSFontWeightSemibold];
    titleField.wantsLayer = YES;
    NSButton *close = [NSButton buttonWithImage:[NSImage imageWithSystemSymbolName:@"chevron.left"
        accessibilityDescription:OLGuideText(chinese, @"返回", @"Back")]
        target:self action:@selector(close)];
    close.title = @"";
    close.accessibilityLabel = OLGuideText(chinese, @"返回", @"Back");
    close.bordered = NO;
    close.bezelStyle = NSBezelStyleCircular;
    close.wantsLayer = YES;
    close.layer.cornerRadius = 13;
    close.layer.backgroundColor = [NSColor.labelColor colorWithAlphaComponent:0.08].CGColor;
    OLGuideHairline *hairline = [OLGuideHairline new];
    NSTextField *footer = [NSTextField wrappingLabelWithString:OLGuideText(chinese,
        @"授权完成后此面板会自动关闭。", @"This guide closes automatically once access is granted.")];
    OLGuideConfigureNotice(footer, NO);
    footer.textColor = NSColor.secondaryLabelColor;
    footer.font = [NSFont systemFontOfSize:11];
    footer.wantsLayer = YES;

    NSArray<NSString *> *steps = OLGuideSteps(kind, chinese);
    int fileStep = OLGuideFileStep(kind);
    NSMutableArray<OLGuideStepRow *> *rows = [NSMutableArray arrayWithCapacity:steps.count];
    for (NSUInteger i = 0; i < steps.count; i++) {
        OLGuideBadge *badge = [[OLGuideBadge alloc] initWithFrame:NSZeroRect];
        badge.olTag = 1001;
        badge.number = [NSString stringWithFormat:@"%lu", (unsigned long)i + 1];
        NSTextField *label = [NSTextField wrappingLabelWithString:steps[i]];
        OLGuideConfigureNotice(label, NO);
        label.textColor = NSColor.labelColor;
        label.font = [NSFont systemFontOfSize:13];
        label.wantsLayer = YES;
        OLGuideStepRow *row = [[OLGuideStepRow alloc] initWithFrame:NSZeroRect];
        [row addSubview:badge];
        [row addSubview:label];
        row.badge = badge;
        row.label = label;
        if ((int)i == fileStep && url.path.length) {
            OLGuideAppCardView *card = [[OLGuideAppCardView alloc] initWithFrame:NSZeroRect appURL:url];
            card.hidden = YES;
            [row addSubview:card];
            row.card = card;
            _card = card;
        }
        [rows addObject:row];
    }

    NSRect frame = NSMakeRect(0, 0, OLGuideWidth, 240);
    _window = [[OLAccessibilityGuidePanel alloc] initWithContentRect:frame
        styleMask:OLGuideStyle backing:NSBackingStoreBuffered defer:NO];
    _window.hidesOnDeactivate = NO;
    _window.title = title;
    _window.level = NSFloatingWindowLevel;
    _window.releasedWhenClosed = NO;
    _window.excludedFromWindowsMenu = YES;
    _window.collectionBehavior = OLGuideCollectionBehavior;
    _window.delegate = self;
    _window.opaque = NO;
    _window.backgroundColor = NSColor.clearColor;
    _window.hasShadow = YES;
    _window.movable = NO;
    NSVisualEffectView *content = OLGuideEffectView(frame);
    _window.contentView = content;
    [content addSubview:titleField];
    [content addSubview:close];
    [content addSubview:hairline];
    for (OLGuideStepRow *row in rows) [content addSubview:row];
    [content addSubview:footer];
    _titleField = titleField;
    _closeButton = close;
    _hairline = hairline;
    _footer = footer;
    _rows = [rows copy];
    _sizes = [NSMutableDictionary dictionary];
    // A granted test fixture highlights the completed last step; production
    // never constructs a granted panel (the host checks before showing).
    _currentStep = granted ? (int)steps.count - 1 : 0;
    [self updateRowStates];
    [self applyApplicationAppearance];
    NSSize size = [self layoutForWidth:OLGuideWidth apply:YES];
    [_window setContentSize:size];
    return self;
}

- (void)updateRowStates {
    [self.rows enumerateObjectsUsingBlock:^(OLGuideStepRow *row, NSUInteger index, BOOL *stop) {
        (void)stop;
        BOOL active = (int)index == self.currentStep;
        row.highlightedRow = active;
        row.badge.active = active;
        row.badge.needsDisplay = YES;
    }];
}

- (void)applyApplicationAppearance {
    self.window.appearance = NSApp.appearance;
    NSVisualEffectView *effect = (NSVisualEffectView *)self.window.contentView;
    effect.layer.borderColor = [NSColor.labelColor colorWithAlphaComponent:0.12].CGColor;
    [self updateRowStates];
}

// Reflow instead of clipping the steps or shrinking the type. Height adapts
// to the step content; nothing is pinned to a legacy fixed height.
- (NSSize)layoutForWidth:(CGFloat)width apply:(BOOL)apply {
    NSValue *cached = self.sizes[@(width)];
    if (!apply && cached) return cached.sizeValue;
    CGFloat margin = 16;
    CGFloat contentWidth = width - 2 * margin;
    CGFloat chevronSize = 26;
    CGFloat titleWidth = contentWidth - chevronSize - 10;
    CGFloat titleHeight = MAX(20, OLGuideMeasureHeight(self.titleField, titleWidth));
    CGFloat headerHeight = MAX(chevronSize, titleHeight);
    CGFloat hairlineTop = 14 + headerHeight + 10;
    CGFloat rowWidth = contentWidth;
    CGFloat labelWidth = rowWidth - 42 - 10;
    CGFloat rowsHeight = 0;
    CGFloat rowHeights[8] = {0};
    int fileStep = OLGuideFileStep(self.kind);
    for (NSUInteger i = 0; i < self.rows.count && i < 8; ++i) {
        OLGuideStepRow *row = self.rows[i];
        CGFloat textHeight = MAX(18, OLGuideMeasureHeight(row.label, labelWidth));
        CGFloat height = textHeight + 12;
        if ((int)i == fileStep && row.card && !row.card.hidden) height += 8 + 34;
        rowHeights[i] = height;
        rowsHeight += height;
    }
    if (self.rows.count > 1) rowsHeight += 6 * (self.rows.count - 1);
    CGFloat hintHeight = MAX(14, OLGuideMeasureHeight(self.footer, contentWidth));
    CGFloat height = hairlineTop + 1 + 10 + rowsHeight + 8 + hintHeight + 12;
    NSSize size = NSMakeSize(width, ceil(height));
    self.sizes[@(width)] = [NSValue valueWithSize:size];
    if (!apply) return size;

    CGFloat contentHeight = size.height;
    CGFloat headerCenterY = contentHeight - 14 - headerHeight / 2;
    self.closeButton.frame = NSMakeRect(margin, headerCenterY - chevronSize / 2, chevronSize, chevronSize);
    self.titleField.preferredMaxLayoutWidth = titleWidth;
    self.titleField.frame = NSMakeRect(margin + chevronSize + 10, headerCenterY - titleHeight / 2,
        titleWidth, titleHeight);
    self.closeButton.layer.backgroundColor = [NSColor.labelColor colorWithAlphaComponent:0.08].CGColor;
    CGFloat hairlineY = floor(contentHeight - hairlineTop - 1);
    self.hairline.frame = NSMakeRect(margin, hairlineY, contentWidth, 1);
    CGFloat nextRowTop = hairlineY - 10;
    for (NSUInteger i = 0; i < self.rows.count && i < 8; ++i) {
        OLGuideStepRow *row = self.rows[i];
        CGFloat rowHeight = rowHeights[i];
        CGFloat rowY = floor(nextRowTop - rowHeight);
        row.frame = NSMakeRect(margin, rowY, rowWidth, rowHeight);
        CGFloat textHeight = rowHeight - 12;
        BOOL cardOn = row.card && !row.card.hidden;
        if (cardOn) textHeight = rowHeight - 12 - 8 - 34;
        CGFloat labelY = cardOn ? 6 + 34 + 8 : 6;
        row.label.preferredMaxLayoutWidth = labelWidth;
        row.label.frame = NSMakeRect(42, labelY, labelWidth, textHeight);
        CGFloat firstLineHeight = MIN(textHeight, 19.0);
        CGFloat firstLineCenter = labelY + textHeight - firstLineHeight / 2.0;
        row.badge.frame = NSMakeRect(10, floor(firstLineCenter - 11), 22, 22);
        if (row.card) row.card.frame = NSMakeRect(10, 6, rowWidth - 20, 34);
        nextRowTop = rowY - 6;
    }
    self.footer.preferredMaxLayoutWidth = contentWidth;
    self.footer.frame = NSMakeRect(margin, 12, contentWidth, hintHeight);
    return size;
}

- (void)applySignals:(OLGuideObservedSignals)signals {
    int next = OLGuideNextStep(self.kind, self.currentStep, signals);
    BOOL cardShown = signals.file_panel_visible && self.card != nil;
    BOOL cardVisibleNow = self.card != nil && !self.card.hidden;
    if (next == self.currentStep && cardShown == cardVisibleNow) return;
    self.currentStep = next;
    if (self.card) self.card.hidden = !cardShown;
    [self updateRowStates];
    [self.sizes removeAllObjects];
    NSSize fitted = [self layoutForWidth:NSWidth(self.window.frame) apply:YES];
    [self.window setContentSize:fitted];
}

- (BOOL)permissionGrantedNow {
    // The desktop host installs a check callback so the panel and the Rust
    // permission layer agree on one source of truth. The fallbacks keep the
    // standalone test binary free of external symbols.
    OLGuideCheckCallback check = olGuideCheckCallback;
    if (check) return check(self.kind) != 0;
    switch (self.kind) {
        case OLGuideKindLegacyAccessibility:
        case OLGuideKindScopedAccessibility:
            return AXIsProcessTrusted();
        case OLGuideKindInputMonitoring:
            return CGPreflightListenEventAccess();
        default:
            return NO;
    }
}

- (void)evaluatePermissionAndAdvance {
    if (self.closing || self.grantedFired) return;
    if (![self permissionGrantedNow]) return;
    // Fire exactly once per panel, then tear down. The host refreshes its
    // permission snapshot from this callback.
    self.grantedFired = YES;
    OLGuideGrantedCallback callback = olGuideGrantedCallback;
    if (callback) callback();
    [self close];
}

- (void)refresh {
    if (self.closing) return;
    [self applyApplicationAppearance];
    NSTimeInterval elapsed = NSProcessInfo.processInfo.systemUptime - self.startedAt;
    if (elapsed > OLGuideTimeout) {
        [self close];
        return;
    }
    [self evaluatePermissionAndAdvance];
    if (self.closing) return;
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (front && OLGuideShouldCloseForForeground(front.bundleIdentifier,
        NSBundle.mainBundle.bundleIdentifier)) {
        [self close];
        return;
    }
    NSMutableArray<NSValue *> *dialogs = [NSMutableArray array];
    NSRect settings = NSZeroRect;
    OLGuideObservedSignals signals = OLGuideObserveWindows(&settings, dialogs);
    signals.settings_frontmost = (front && OLGuideSettingsOwner(front.bundleIdentifier)) ? 1 : 0;
    [self applySignals:signals];
    if (self.closing) return;
    NSMutableArray<NSValue *> *screens = [NSMutableArray array];
    for (NSScreen *screen in NSScreen.screens) {
        [screens addObject:[NSValue valueWithRect:screen.visibleFrame]];
    }
    [self placeWithSettings:settings visible:OLGuideVisibleFrame(settings, screens) dialogs:dialogs];
}

- (void)placeWithSettings:(NSRect)settings visible:(NSRect)visible dialogs:(NSArray<NSValue *> *)dialogs {
    NSRect final = NSZeroRect;
    for (NSNumber *width in @[@(OLGuideWidth), @320, @272, @240]) {
        NSSize size = [self layoutForWidth:width.doubleValue apply:NO];
        NSRect frame = OLGuideFrame(settings, visible, size, dialogs);
        if (!NSIsEmptyRect(frame) && OLGuideOverlap(frame, settings, dialogs) == 0) {
            final = frame;
            break;
        }
    }
    if (NSIsEmptyRect(final)) {
        // No screen quadrant can safely hold even the narrowest readable
        // panel. Stay subscribed so moving Settings or dismissing an alert
        // restores it.
        if (self.shown) [self.window orderOut:nil];
        self.shown = NO;
        return;
    }
    BOOL reduce = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    NSRect old = self.window.frame;
    if (self.shown && NSEqualRects(final, old)) return;
    NSRect path = NSUnionRect(old, final);
    BOOL slide = self.shown && !reduce && NSEqualSizes(old.size, final.size)
        && NSContainsRect(visible, path) && OLGuidePathIsClear(path, settings, dialogs);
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
    self.timer = [NSTimer timerWithTimeInterval:OLGuidePollInterval repeats:YES block:^(NSTimer *timer) {
        (void)timer;
        [weakSelf refresh];
    }];
    self.timer.tolerance = 0.1;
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

void openless_show_permission_guide_for_kind(int kind) {
    // Kinds are fixed: 0 legacy accessibility, 1 macOS 27.3 scoped
    // accessibility (Device Control and Data Access), 2 input monitoring,
    // 3 microphone. Anything else is ignored. All window and timer work
    // happens on the main thread.
    if (kind < OLGuideKindLegacyAccessibility || kind > OLGuideKindMicrophone) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSURL *url = NSBundle.mainBundle.bundleURL;
        if (![url.pathExtension.lowercaseString isEqualToString:@"app"]) return;
        if (guideController && !guideController.closing) {
            if (guideController.kind == kind) {
                [guideController refresh];
                return;
            }
            [guideController close];
        }
        guideController = [[OLAccessibilityGuideController alloc]
            initWithApplicationURL:url kind:kind chinese:OLGuidePrefersChinese() granted:NO];
        [guideController start];
    });
}
