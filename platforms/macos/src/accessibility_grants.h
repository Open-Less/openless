#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

// Previously granted, packaged builds only. No TCC database inspection and no
// service-wide reset: every release of OpenLess has the same bundle identifier.
static NSString *const OLGrantKey = @"OpenLessLastTrustedBuild";
static NSString *const OLAppID = @"com.openless.app";

static NSString *OLCurrentBuild(void) {
    NSBundle *bundle = NSBundle.mainBundle;
    if (![bundle.bundleIdentifier isEqualToString:OLAppID] ||
        ![bundle.bundleURL.pathExtension.lowercaseString isEqualToString:@"app"]) return nil;
    NSString *build = [bundle objectForInfoDictionaryKey:@"CFBundleVersion"];
    return build.length ? build : nil;
}

static BOOL OLCanRemoveGrant(NSString *current, NSString *previous, BOOL granted,
                             BOOL otherRunning, BOOL manual) {
    return current.length && !granted && !otherRunning &&
        (manual || (previous.length && ![previous isEqualToString:current]));
}

static BOOL OLOtherInstance(void) {
    for (NSRunningApplication *app in [NSRunningApplication runningApplicationsWithBundleIdentifier:OLAppID]) {
        if (app.processIdentifier != NSProcessInfo.processInfo.processIdentifier && !app.terminated) return YES;
    }
    return NO;
}

static void OLNoteTrustedBuild(void) {
    NSString *version = OLCurrentBuild();
    NSUserDefaults *prefs = NSUserDefaults.standardUserDefaults;
    if (version && ![[prefs stringForKey:OLGrantKey] isEqualToString:version]) {
        [prefs setObject:version forKey:OLGrantKey];
    }
}

// Called only in response to an explicit authorization/repair action on a
// worker queue. A live grant, including a restricted app list, always wins.
static BOOL OLRemovePreviousGrant(BOOL manual) {
    @synchronized (OLAppID) {
        NSString *version = OLCurrentBuild();
        NSUserDefaults *prefs = NSUserDefaults.standardUserDefaults;
        NSString *previous = [prefs stringForKey:OLGrantKey];
        if (!version || (!manual && !previous.length)) return NO;
        if (!OLCanRemoveGrant(version, previous, AXIsProcessTrusted(), OLOtherInstance(), manual)) return NO;
        NSTask *task = [NSTask new];
        task.executableURL = [NSURL fileURLWithPath:@"/usr/bin/tccutil"];
        task.arguments = @[@"reset", @"Accessibility", OLAppID];
        task.standardInput = NSFileHandle.fileHandleWithNullDevice;
        task.standardOutput = NSFileHandle.fileHandleWithNullDevice;
        task.standardError = NSFileHandle.fileHandleWithNullDevice;
        if (AXIsProcessTrusted() || ![task launchAndReturnError:NULL]) return NO;
        [task waitUntilExit];
        if (task.terminationStatus != 0) return NO;
        [prefs removeObjectForKey:OLGrantKey];
        return YES;
    }
}

