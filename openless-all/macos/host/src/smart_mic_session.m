#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#include <stdbool.h>

// Scoped to one capture. A quick unlock must not revive the same recording.
@interface OLSmartMicSession : NSObject
@property(atomic) BOOL interrupted;
@end

@implementation OLSmartMicSession
- (void)interrupt:(NSNotification *)note {
    self.interrupted = YES;
}
- (void)dealloc {
    [[[NSWorkspace sharedWorkspace] notificationCenter] removeObserver:self];
    [[NSDistributedNotificationCenter defaultCenter] removeObserver:self];
}
@end

void *openless_smart_mic_watch(void) {
    @autoreleasepool {
        OLSmartMicSession *watch = [OLSmartMicSession new];
        NSNotificationCenter *workspace = NSWorkspace.sharedWorkspace.notificationCenter;
        for (NSString *name in @[NSWorkspaceWillSleepNotification, NSWorkspaceSessionDidResignActiveNotification]) {
            [workspace addObserver:watch selector:@selector(interrupt:) name:name object:nil];
        }
        [[NSDistributedNotificationCenter defaultCenter]
            addObserver:watch selector:@selector(interrupt:) name:@"com.apple.screenIsLocked"
            object:nil suspensionBehavior:NSNotificationSuspensionBehaviorDeliverImmediately];
        NSDictionary *session = CFBridgingRelease(CGSessionCopyCurrentDictionary());
        if ([session[@"CGSSessionScreenIsLocked"] boolValue]) {
            watch.interrupted = YES;
        }
        return (__bridge_retained void *)watch;
    }
}

bool openless_smart_mic_interrupted(void *pointer) {
    return ((__bridge OLSmartMicSession *)pointer).interrupted;
}

void openless_smart_mic_unwatch(void *pointer) {
    @autoreleasepool { (void)CFBridgingRelease(pointer); }
}
