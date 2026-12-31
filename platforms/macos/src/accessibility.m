#import <ApplicationServices/ApplicationServices.h>
#import <Foundation/Foundation.h>
#include <dlfcn.h>
#import "accessibility_grants.h"

// Resolve the macOS 27.3 constants at runtime so a build made with an earlier
// SDK also understands per-app grants when it runs on macOS 27.3 or later.
// Never hard-link the new symbols: older systems must keep launching.
static CFStringRef OLSymbol(const char *name) {
    const CFStringRef *symbol = dlsym(RTLD_DEFAULT, name);
    return symbol ? *symbol : NULL;
}

static BOOL OLScopedTargetSymbolsAvailable(void) {
    return OLSymbol("kAXTrustedCheckOptionTargetBundleIdentifier") != NULL
        && OLSymbol("kAXTrustedCheckTargetAllApplications") != NULL;
}

// The official global trust query. On macOS 27.3 it explicitly targets all
// applications, so a per-target scoped grant can never pass as a global one.
static BOOL OLQueryGlobalTrust(void) {
    if (@available(macOS 27.3, *)) {
        if (OLScopedTargetSymbolsAvailable()) {
            CFStringRef key = OLSymbol("kAXTrustedCheckOptionTargetBundleIdentifier");
            CFStringRef target = OLSymbol("kAXTrustedCheckTargetAllApplications");
            @autoreleasepool {
                NSDictionary *options = @{(__bridge NSString *)key: (__bridge NSString *)target};
                return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
            }
        }
    }
    return AXIsProcessTrusted();
}

int openless_ax_grant_state(void) {
    // 0 = untrusted, 1 = global (all applications) grant,
    // 2 = macOS 27.3 per-target scoped grant without global listening.
    @autoreleasepool {
        if (OLQueryGlobalTrust()) {
            OLNoteTrustedCDHash();
            return 1;
        }
        if (@available(macOS 27.3, *)) {
            if (OLScopedTargetSymbolsAvailable() && AXIsProcessTrusted()) return 2;
        }
        return 0;
    }
}

// Global trust only. A 27.3 scoped grant does not count: global listening
// needs the all-applications grant. Non-blocking, never prompts.
bool openless_observe_app_access(void) {
    @autoreleasepool { return openless_ax_grant_state() == 1; }
}

bool openless_app_access_scopes_available(void) {
    if (@available(macOS 27.3, *)) return true;
    return false;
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

// The official authorization prompt. On macOS 27.3 it requests the
// all-applications target so a fresh grant covers global listening instead of
// one scoped target. Called only from an explicit authorization action.
bool openless_prepare_access_request(void) {
    @autoreleasepool {
        if (@available(macOS 27.3, *)) {
            if (OLScopedTargetSymbolsAvailable()) {
                CFStringRef key = OLSymbol("kAXTrustedCheckOptionTargetBundleIdentifier");
                CFStringRef target = OLSymbol("kAXTrustedCheckTargetAllApplications");
                NSDictionary *options = @{
                    (__bridge NSString *)key: (__bridge NSString *)target,
                    (__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES,
                };
                return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
            }
        }
        NSDictionary *options = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES};
        return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
    }
}

void openless_ax_record_trusted_cdhash_if_needed(void) {
    @autoreleasepool {
        if (!OLQueryGlobalTrust()) return;
        OLNoteTrustedCDHash();
    }
}

// Caller-owned buffer; writes a NUL-terminated lowercase hex cdhash.
// out_cap < 65 can never hold one and never writes past the buffer.
int openless_current_cdhash_hex(char *out_buf, size_t out_cap) {
    if (out_cap < 65) return 0;
    @autoreleasepool {
        return OLWriteCString(out_buf, out_cap, OLCurrentCDHash());
    }
}

int openless_ax_own_bundle_identifier(char *out_buf, size_t out_cap) {
    @autoreleasepool { return OLWriteCString(out_buf, out_cap, OLOwnBundleID()); }
}

BOOL openless_ax_other_instance_running(void) {
    @autoreleasepool { return OLOtherInstanceRunning(); }
}

void openless_ax_note_reset_attempt_cdhash(const char *cdhash) {
    @autoreleasepool {
        if (!OLIsPackagedApp() || !cdhash) return;
        NSString *hash = [NSString stringWithUTF8String:cdhash];
        if (!hash.length) return;
        [NSUserDefaults.standardUserDefaults setObject:hash forKey:OLResetAttemptCDHashKey];
    }
}

int openless_ax_stored_trusted_cdhash(char *out_buf, size_t out_cap) {
    @autoreleasepool { return OLReadStoredString(out_buf, out_cap, OLTrustedCDHashKey); }
}

int openless_ax_stored_reset_attempt_cdhash(char *out_buf, size_t out_cap) {
    @autoreleasepool { return OLReadStoredString(out_buf, out_cap, OLResetAttemptCDHashKey); }
}
