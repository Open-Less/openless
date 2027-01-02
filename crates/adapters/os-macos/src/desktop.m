#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>

static NSCalendar *calendar(void) {
    NSCalendar *c = [[NSCalendar alloc] initWithCalendarIdentifier:NSCalendarIdentifierGregorian];
    c.timeZone = NSTimeZone.localTimeZone;
    return c;
}
static NSDate *date(int64_t ms) {
    return [NSDate dateWithTimeIntervalSince1970:(NSTimeInterval)ms / 1000];
}
int32_t ol_ordinal(int64_t ms) {
    @autoreleasepool {
        NSDate *d = date(ms);
        return 719163 + (int32_t)floor((d.timeIntervalSince1970 + [NSTimeZone.localTimeZone secondsFromGMTForDate:d]) / 86400);
    }
}
void ol_days(int64_t ms, int64_t *output, size_t count) {
    @autoreleasepool {
        NSCalendar *c = calendar();
        NSDate *d = [c startOfDayForDate:date(ms)];
        for (NSInteger i = count; i > 0; --i) {
            NSDate *boundary = [c dateByAddingUnit:NSCalendarUnitDay value:i-(NSInteger)count+1 toDate:d options:0];
            output[i-1] = llround([c startOfDayForDate:boundary].timeIntervalSince1970 * 1000);
        }
    }
}
void ol_year(int64_t ms, int64_t *start, int32_t *weekday, int32_t *count) {
    @autoreleasepool {
        NSCalendar *c = calendar();
        NSDate *jan = nil;
        [c rangeOfUnit:NSCalendarUnitYear startDate:&jan interval:NULL forDate:date(ms)];
        *start = llround(jan.timeIntervalSince1970 * 1000);
        *weekday = (int32_t)[c component:NSCalendarUnitWeekday fromDate:jan] - 1;
        *count = (int32_t)[c rangeOfUnit:NSCalendarUnitDay inUnit:NSCalendarUnitYear forDate:jan].length;
    }
}
char *ol_format(int64_t ms, const char *locale, const char *format) {
    @autoreleasepool {
        NSMutableDictionary *cache = NSThread.currentThread.threadDictionary;
        NSString *key = [NSString stringWithFormat:@"openless.date.%s.%s", locale, format];
        NSDateFormatter *f = cache[key];
        if (!f) {
            f = [NSDateFormatter new];
            f.locale = [NSLocale localeWithLocaleIdentifier:@(locale)];
            f.calendar = calendar();
            [f setLocalizedDateFormatFromTemplate:@(format)];
            cache[key] = f;
        }
        f.timeZone = NSTimeZone.localTimeZone;
        return strdup([f stringFromDate:date(ms)].UTF8String);
    }
}
char *ol_decimal(double value, const char *locale) {
    @autoreleasepool {
        NSNumberFormatter *f = [NSNumberFormatter new];
        f.locale = [NSLocale localeWithLocaleIdentifier:@(locale)];
        f.numberStyle = NSNumberFormatterDecimalStyle;
        f.minimumFractionDigits = f.maximumFractionDigits = 1;
        return strdup([f stringFromNumber:@(value)].UTF8String);
    }
}
char *ol_language(void) {
    @autoreleasepool { return strdup((NSLocale.preferredLanguages.firstObject ?: @"en").UTF8String); }
}
bool ol_reduced_motion(void) { return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion; }
bool ol_dark(void) {
    return [[NSApp.effectiveAppearance bestMatchFromAppearancesWithNames:@[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]] isEqual:NSAppearanceNameDarkAqua];
}

char *ol_picker(int kind, const char *suggested) {
    @autoreleasepool {
        if (!NSThread.isMainThread) return NULL;
        NSSavePanel *panel;
        if (kind == 2) {
            panel = NSSavePanel.savePanel;
            panel.nameFieldStringValue = @(suggested);
        } else {
            NSOpenPanel *open = NSOpenPanel.openPanel;
            open.canChooseFiles = kind == 0;
            open.canChooseDirectories = kind == 1;
            open.canCreateDirectories = kind == 1;
            panel = open;
        }
        if ([panel runModal] != NSModalResponseOK || !panel.URL.isFileURL) return NULL;
        return strdup(panel.URL.fileSystemRepresentation);
    }
}
bool ol_tutorial(const char *lesson, uint64_t ms) {
    static AVAudioPlayer *audio;
    [audio stop]; audio = nil;
    if (!lesson) return true;
    NSURL *url = [NSBundle.mainBundle URLForResource:@(lesson) withExtension:@"wav" subdirectory:@"guide"];
    if (!url) return false;
    audio = [[AVAudioPlayer alloc] initWithContentsOfURL:url error:nil];
    audio.currentTime = (double)ms / 1000;
    return [audio play];
}
void ol_cue(void) {
    dispatch_async(dispatch_get_main_queue(), ^{ [[NSSound soundNamed:@"Tink"] play]; });
}
char *ol_applications(void) {
    @autoreleasepool {
        NSMutableDictionary *available = [NSMutableDictionary new];
        for (NSString *root in @[@"/Applications", @"/System/Applications", @"/System/Applications/Utilities"]) {
            for (NSString *item in [NSFileManager.defaultManager contentsOfDirectoryAtPath:root error:nil]) {
                if (![item.pathExtension.lowercaseString isEqual:@"app"]) continue;
                NSString *path = [root stringByAppendingPathComponent:item];
                NSString *identifier = [NSBundle bundleWithPath:path].bundleIdentifier;
                if (identifier.length) available[identifier] = [NSFileManager.defaultManager displayNameAtPath:path].stringByDeletingPathExtension;
            }
        }
        for (NSRunningApplication *app in NSWorkspace.sharedWorkspace.runningApplications) {
            if (app.activationPolicy == NSApplicationActivationPolicyRegular && app.bundleIdentifier.length && app.localizedName.length)
                available[app.bundleIdentifier] = app.localizedName;
        }
        NSData *data = [NSJSONSerialization dataWithJSONObject:available options:0 error:nil];
        return data ? strndup(data.bytes, data.length) : NULL;
    }
}
void *ol_application_icon(const char *bundle, size_t *length) {
    @autoreleasepool {
        NSURL *url = [NSWorkspace.sharedWorkspace URLForApplicationWithBundleIdentifier:@(bundle)];
        if (!url) return NULL;
        NSImage *image = [NSWorkspace.sharedWorkspace iconForFile:url.path];
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:64 pixelsHigh:64 bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
        if (!rep || !image) return NULL;
        [NSGraphicsContext saveGraphicsState];
        NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
        [image drawInRect:NSMakeRect(0, 0, 64, 64)];
        [NSGraphicsContext restoreGraphicsState];
        NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        if (!png.length) return NULL;
        void *bytes = malloc(png.length);
        if (bytes) { memcpy(bytes, png.bytes, png.length); *length = png.length; }
        return bytes;
    }
}

#import <CoreAudio/CoreAudio.h>
// Only a successful change gives the session ownership of a device to restore.
static AudioDeviceID changeMute(AudioDeviceID restore) {
    AudioDeviceID device = restore;
    UInt32 size = sizeof(device);
    if (!restore) {
        AudioObjectPropertyAddress output = {kAudioHardwarePropertyDefaultOutputDevice,kAudioObjectPropertyScopeGlobal,kAudioObjectPropertyElementMain};
        if (AudioObjectGetPropertyData(kAudioObjectSystemObject,&output,0,NULL,&size,&device) ||
            device == kAudioObjectUnknown) return 0;
    }
    AudioObjectPropertyAddress property = {kAudioDevicePropertyMute,kAudioObjectPropertyScopeOutput,kAudioObjectPropertyElementMain};
    Boolean settable = false;
    if (!AudioObjectHasProperty(device,&property) ||
        AudioObjectIsPropertySettable(device,&property,&settable) || !settable) return 0;
    UInt32 muted = 0;
    size = sizeof(muted);
    if (AudioObjectGetPropertyData(device,&property,0,NULL,&size,&muted) ||
        size != sizeof(muted) || (muted != 0) == !restore) return 0;
    muted = !restore;
    return AudioObjectSetPropertyData(device,&property,0,NULL,size,&muted) ? 0 : device;
}

@interface OLCaptureOutput : NSObject <NSSoundDelegate>
@end
@implementation OLCaptureOutput {
    NSSound *cue;
    AudioDeviceID device;
    BOOL ended;
}
- (void)mute {
    @synchronized(self) {
        if (!ended && !device) device = changeMute(0);
    }
}
- (void)play {
    @synchronized(self) {
        if (ended) return;
        cue = [[NSSound soundNamed:@"Tink"] copy];
        cue.delegate = self;
        if (![cue play]) [self mute];
    }
}
- (void)sound:(NSSound *)sound didFinishPlaying:(BOOL)success {
    [self mute];
}
- (void)end {
    // Recording can finish on a worker before the main queue plays the cue.
    @synchronized(self) {
        ended = YES;
        if (device) changeMute(device);
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        self->cue.delegate = nil;
        [self->cue stop];
    });
}
@end

void *ol_capture_output(bool cue) {
    OLCaptureOutput *output = [OLCaptureOutput new];
    if (cue) dispatch_async(dispatch_get_main_queue(), ^{ [output play]; });
    else [output mute];
    return (__bridge_retained void *)output;
}
void ol_end_output(void *handle) {
    OLCaptureOutput *output = (__bridge_transfer OLCaptureOutput *)handle;
    [output end];
}
