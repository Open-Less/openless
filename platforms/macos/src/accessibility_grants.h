#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Security/Security.h>

static NSString *const OLGrantKey = @"OpenLessLastTrustedCDHash";
static NSString *const OLAppID = @"com.openless.app";

static NSData *OLAdHocCDHash(NSDictionary *info) {
    NSNumber *flags = info[(__bridge NSString *)kSecCodeInfoFlags];
    NSData *hash = info[(__bridge NSString *)kSecCodeInfoUnique];
    NSString *identifier = info[(__bridge NSString *)kSecCodeInfoIdentifier];
    if (![identifier isEqual:OLAppID] || !(flags.unsignedIntValue & kSecCodeSignatureAdhoc)) return nil;
    return [hash isKindOfClass:NSData.class] && hash.length == 20 ? hash : nil;
}

static NSData *OLCurrentCDHash(void) {
    // Only the running executable's identity is stable. Consent can change at any time.
    static NSData *hash;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSBundle *bundle = NSBundle.mainBundle;
        if (![bundle.bundleIdentifier isEqualToString:OLAppID] ||
            ![bundle.bundleURL.pathExtension.lowercaseString isEqualToString:@"app"]) return;
        SecCodeRef code = NULL;
        if (SecCodeCopySelf(kSecCSDefaultFlags, &code) != errSecSuccess) return;
        CFDictionaryRef info = NULL;
        OSStatus status = SecCodeCopySigningInformation(code, kSecCSSigningInformation, &info);
        CFRelease(code);
        if (status == errSecSuccess) hash = OLAdHocCDHash(CFBridgingRelease(info));
    });
    return hash;
}

static BOOL OLGrantIdentityChanged(NSData *current, NSData *previous) {
    return current.length == 20 && previous.length == 20 && ![previous isEqualToData:current];
}

static BOOL OLCanRemoveGrant(NSData *current, NSData *previous, BOOL granted, BOOL otherRunning) {
    return !granted && !otherRunning && OLGrantIdentityChanged(current, previous);
}

static BOOL OLOtherInstance(void) {
    for (NSRunningApplication *app in [NSRunningApplication runningApplicationsWithBundleIdentifier:OLAppID]) {
        if (app.processIdentifier != NSProcessInfo.processInfo.processIdentifier && !app.terminated) return YES;
    }
    return NO;
}

static void OLRememberGrant(NSUserDefaults *prefs, NSData *hash) {
    if (hash.length != 20 || [[prefs dataForKey:OLGrantKey] isEqualToData:hash]) return;
    [prefs setObject:hash forKey:OLGrantKey];
    [prefs removeObjectForKey:@"OpenLessLastTrustedBuild"];
}

static BOOL OLRecordAccess(BOOL granted) {
    if (!granted) return NO;
    @synchronized (OLAppID) {
        OLRememberGrant(NSUserDefaults.standardUserDefaults, OLCurrentCDHash());
    }
    return YES;
}

static BOOL OLReconcileGrant(NSUserDefaults *prefs, NSData *current, BOOL granted,
                             BOOL otherRunning, BOOL (^remove)(void)) {
    if (granted) {
        OLRememberGrant(prefs, current);
        return NO;
    }
    NSData *previous = [prefs dataForKey:OLGrantKey];
    if (!OLCanRemoveGrant(current, previous, granted, otherRunning) || !remove()) return NO;
    [prefs removeObjectForKey:OLGrantKey];
    return YES;
}

// Only explicit requests can reach this action. The guide and prompt share the same guard.
static BOOL OLRemovePreviousGrant(void) {
    @synchronized (OLAppID) {
        NSData *current = OLCurrentCDHash();
        NSUserDefaults *prefs = NSUserDefaults.standardUserDefaults;
        if (!OLGrantIdentityChanged(current, [prefs dataForKey:OLGrantKey])) return NO;
        NSTask *task = [NSTask new];
        task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/tccutil"];
        task.arguments = @[@"reset", @"Accessibility", OLAppID];
        task.standardInput = NSFileHandle.fileHandleWithNullDevice;
        task.standardOutput = NSFileHandle.fileHandleWithNullDevice;
        task.standardError = NSFileHandle.fileHandleWithNullDevice;
        BOOL otherRunning = OLOtherInstance();
        return OLReconcileGrant(prefs, current, AXIsProcessTrusted(), otherRunning, ^BOOL{
            NSError *error = nil;
            if (![task launchAndReturnError:&error]) {
                NSLog(@"OpenLess: Accessibility reset did not launch (%ld)", (long)error.code);
                return NO;
            }
            [task waitUntilExit];
            if (task.terminationStatus != 0) {
                NSLog(@"OpenLess: Accessibility reset failed (%d)", task.terminationStatus);
                return NO;
            }
            return YES;
        });
    }
}
