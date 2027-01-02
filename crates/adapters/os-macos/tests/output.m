// Simulate device capabilities, cue completion and foreground delivery in memory.
#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreAudio/CoreAudio.h>
#import <UserNotifications/UserNotifications.h>
#include <assert.h>

static UInt32 device = 42;
static bool deviceCanMute, muted;
static OSStatus readAudio(AudioObjectID id, const AudioObjectPropertyAddress *property, void *out) {
    if (property->mSelector == kAudioHardwarePropertyDefaultOutputDevice) {
        *(UInt32 *)out = device;
    } else {
        assert(id == 42);
        *(UInt32 *)out = muted;
    }
    return noErr;
}
static OSStatus writeAudio(AudioObjectID id, const void *data) {
    assert(id == 42 && deviceCanMute);
    muted = *(const UInt32 *)data != 0;
    return noErr;
}

@interface Cue : NSObject
@property(weak) id<NSSoundDelegate> delegate;
@end
static Cue *playing;
@implementation Cue
+ (instancetype)soundNamed:(NSString *)name { return [Cue new]; }
- (instancetype)copy { return [Cue new]; }
- (BOOL)play { playing = self; return YES; }
- (void)stop { playing = nil; }
@end

#define AudioObjectGetPropertyData(id,p,q,d,s,out) readAudio(id,p,out)
#define AudioObjectSetPropertyData(id,p,q,d,s,data) writeAudio(id,data)
#define AudioObjectHasProperty(...) deviceCanMute
#define AudioObjectIsPropertySettable(id,p,out) (*(out) = deviceCanMute, noErr)
#define NSSound Cue
#define dispatch_async(queue,block) (block)()
#import "../src/desktop.m"
#undef NSSound
#undef dispatch_async

@interface Notifications : NSObject
@property(weak) id<UNUserNotificationCenterDelegate> delegate;
@end
static Notifications *center;
static UNNotificationPresentationOptions options;
@implementation Notifications
+ (instancetype)currentNotificationCenter { return center; }
+ (instancetype)mainBundle { return center; }
- (NSString *)bundleIdentifier { return @"synthetic"; }
- (void)addNotificationRequest:(UNNotificationRequest *)request withCompletionHandler:(id)completion {
    assert([request.content.body isEqual:@"sample"]);
    [self.delegate userNotificationCenter:(id)self willPresentNotification:(id)request
        withCompletionHandler:^(UNNotificationPresentationOptions flags) { options = flags; }];
}
@end
void ol_action(uint64_t identity) { abort(); }
#define UNUserNotificationCenter Notifications
#define NSBundle Notifications
#import "../src/shell.m"

int main(void) {
    @autoreleasepool {
        center = [Notifications new];
        assert(ol_notify("OpenLess", "sample"));
        assert(options & UNNotificationPresentationOptionBanner);

        void *lease = ol_capture_output(false);
        assert(!muted);
        ol_end_output(lease);

        deviceCanMute = true;
        lease = ol_capture_output(true);
        assert(playing && !muted);
        [playing.delegate sound:(id)playing didFinishPlaying:YES];
        assert(muted);
        device = 99;
        ol_end_output(lease);
        assert(!muted);

        device = 42;
        lease = ol_capture_output(true);
        Cue *interrupted = playing;
        ol_end_output(lease);
        [interrupted.delegate sound:(id)interrupted didFinishPlaying:NO];
        assert(!muted);

        muted = true;
        lease = ol_capture_output(false);
        ol_end_output(lease);
        assert(muted);
    }
}
