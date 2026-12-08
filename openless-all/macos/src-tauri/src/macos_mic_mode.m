#import <Foundation/Foundation.h>
#import <AVFoundation/AVFoundation.h>
#import <dispatch/dispatch.h>
#include <stdbool.h>
#include <stdint.h>

int32_t openless_macos_active_microphone_mode(void) {
    if (@available(macOS 12.0, *)) {
        @autoreleasepool {
            Class cls = NSClassFromString(@"AVCaptureDevice");
            if (!cls || ![cls respondsToSelector:@selector(activeMicrophoneMode)]) {
                return -1;
            }
            return (int32_t)[AVCaptureDevice activeMicrophoneMode];
        }
    }
    return -1;
}

int32_t openless_macos_preferred_microphone_mode(void) {
    if (@available(macOS 12.0, *)) {
        @autoreleasepool {
            Class cls = NSClassFromString(@"AVCaptureDevice");
            if (!cls || ![cls respondsToSelector:@selector(preferredMicrophoneMode)]) {
                return -1;
            }
            return (int32_t)[AVCaptureDevice preferredMicrophoneMode];
        }
    }
    return -1;
}

bool openless_macos_open_microphone_mode_picker(void) {
    if (@available(macOS 12.0, *)) {
        Class cls = NSClassFromString(@"AVCaptureDevice");
        if (!cls || ![cls respondsToSelector:@selector(showSystemUserInterface:)]) {
            return false;
        }
        if ([NSThread isMainThread]) {
            [AVCaptureDevice showSystemUserInterface:AVCaptureSystemUserInterfaceMicrophoneModes];
        } else {
            dispatch_async(dispatch_get_main_queue(), ^{
                [AVCaptureDevice showSystemUserInterface:AVCaptureSystemUserInterfaceMicrophoneModes];
            });
        }
        return true;
    }
    return false;
}
