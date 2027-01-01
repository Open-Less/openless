#import <ApplicationServices/ApplicationServices.h>
#import <Foundation/Foundation.h>
#include <dlfcn.h>
#import "accessibility_grants.h"

bool openless_observe_app_access(void) {
    @autoreleasepool {
        return OLRecordAccess(AXIsProcessTrusted());
    }
}

bool openless_request_app_access(void) {
    @autoreleasepool {
        if (openless_observe_app_access()) return true;
        OLRemovePreviousGrant();
        NSDictionary *options = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES};
        return OLRecordAccess(AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options));
    }
}

bool openless_app_access_scopes_available(void) {
    if (@available(macOS 27.3, *)) return true;
    return false;
}

// Resolve the public constants at runtime so a build made with an earlier
// SDK also understands per-app grants when it runs on macOS 27.3 or later.
static CFStringRef OLSymbol(const char *name) {
    const CFStringRef *symbol = dlsym(RTLD_DEFAULT, name);
    return symbol ? *symbol : NULL;
}

bool openless_accessibility_allows(CFStringRef bundle) {
    if (@available(macOS 27.3, *)) {
        CFStringRef key = OLSymbol("kAXTrustedCheckOptionTargetBundleIdentifier");
        CFStringRef target = bundle ?: OLSymbol("kAXTrustedCheckTargetAllApplications");
        if (!key || !target) return false;
        @autoreleasepool {
            NSDictionary *options = @{(__bridge NSString *)key: (__bridge NSString *)target};
            return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
        }
    }
    return AXIsProcessTrusted();
}
