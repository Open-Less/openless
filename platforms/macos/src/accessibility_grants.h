#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Foundation/Foundation.h>
#include <Security/Security.h>

// Ad-hoc re-signs change the code signature's cdhash, which orphans earlier
// Accessibility grants in TCC. This header keeps that bookkeeping narrow and
// side-effect free unless a packaged OpenLess.app is running:
// - record the cdhash of the last trusted run (`OpenLessLastTrustedCDHash`),
// - remember the cdhash an automatic reset was already attempted for,
// - clear stale grants for our own bundle id only (never a service-wide
//   reset, never direct TCC database access).
// The legacy build-number key is removed on sight and no longer triggers
// anything.

static NSString *const OLTrustedCDHashKey = @"OpenLessLastTrustedCDHash";
static NSString *const OLResetAttemptCDHashKey = @"OpenLessLastResetAttemptCDHash";
static NSString *const OLLegacyTrustedBuildKey = @"OpenLessLastTrustedBuild";

static NSString *OLOwnBundleID(void) {
    NSString *identifier = NSBundle.mainBundle.bundleIdentifier;
    return identifier.length ? identifier : nil;
}

// Guards debug binaries: only a packaged OpenLess.app manages TCC state.
static BOOL OLIsPackagedApp(void) {
    return [NSBundle.mainBundle.bundleURL.pathExtension.lowercaseString isEqualToString:@"app"];
}

// The cdhash is constant for a running process, so compute it once. Nil when
// the binary is unsigned or Security refuses the query.
static NSString *OLCurrentCDHash(void) {
    static NSString *cached;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        SecCodeRef code = NULL;
        CFDictionaryRef info = NULL;
        if (SecCodeCopySelf(kSecCSDefaultFlags, &code) != errSecSuccess || !code) return;
        if (SecCodeCopySigningInformation(code, kSecCSDefaultFlags, &info) == errSecSuccess && info) {
            // kSecCodeInfoUnique is the code directory hash (cdhash) chosen by
            // kSecCodeInfoDigestAlgorithm; kSecCodeInfoCdHashes only enumerates
            // every supported digest.
            CFDataRef data = CFDictionaryGetValue(info, kSecCodeInfoUnique);
            if (data && CFGetTypeID(data) == CFDataGetTypeID()) {
                const UInt8 *bytes = CFDataGetBytePtr(data);
                CFIndex length = CFDataGetLength(data);
                if (bytes && length > 0) {
                    NSMutableString *hex = [NSMutableString stringWithCapacity:(NSUInteger)length * 2];
                    for (CFIndex i = 0; i < length; i++) [hex appendFormat:@"%02x", bytes[i]];
                    cached = hex;
                }
            }
            CFRelease(info);
        }
        CFRelease(code);
    });
    return cached;
}

static void OLNoteTrustedCDHash(void) {
    if (!OLIsPackagedApp()) return;
    NSString *hash = OLCurrentCDHash();
    if (!hash.length) return;
    NSUserDefaults *prefs = NSUserDefaults.standardUserDefaults;
    if (![[prefs stringForKey:OLTrustedCDHashKey] isEqualToString:hash]) {
        [prefs setObject:hash forKey:OLTrustedCDHashKey];
    }
    if ([prefs objectForKey:OLLegacyTrustedBuildKey] != nil) {
        [prefs removeObjectForKey:OLLegacyTrustedBuildKey];
    }
}

static BOOL OLOtherInstanceRunning(void) {
    NSString *identifier = OLOwnBundleID();
    if (!identifier) return NO;
    pid_t selfPID = NSProcessInfo.processInfo.processIdentifier;
    for (NSRunningApplication *app in
         [NSRunningApplication runningApplicationsWithBundleIdentifier:identifier]) {
        if (app.processIdentifier != selfPID && !app.terminated) return YES;
    }
    return NO;
}

// Narrow C ABI helpers for the Rust side. Writers refuse to truncate; readers
// return 0 when the value is absent.
static int OLWriteCString(char *out_buf, size_t out_cap, NSString *value) {
    if (!out_buf || out_cap < 2 || !value.length || value.length + 1 > out_cap) return 0;
    return [value getCString:out_buf maxLength:out_cap encoding:NSUTF8StringEncoding] ? 1 : 0;
}

static int OLReadStoredString(char *out_buf, size_t out_cap, NSString *key) {
    @autoreleasepool {
        return OLWriteCString(out_buf, out_cap, [NSUserDefaults.standardUserDefaults stringForKey:key]);
    }
}
