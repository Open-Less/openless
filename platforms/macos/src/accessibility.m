#import <ApplicationServices/ApplicationServices.h>
#import <Foundation/Foundation.h>
#include <dlfcn.h>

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
