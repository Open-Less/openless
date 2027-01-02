#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <AVFoundation/AVFoundation.h>
#import <Security/Security.h>
#import <ServiceManagement/ServiceManagement.h>
#import <UserNotifications/UserNotifications.h>

char *ol_home(void) {
    @autoreleasepool { return strdup(NSHomeDirectory().fileSystemRepresentation); }
}

static unsigned identity(char **version) {
    NSBundle *app = NSBundle.mainBundle;
    NSString *release = app.infoDictionary[@"CFBundleShortVersionString"];
    if (version && release) *version = strdup(release.UTF8String);
    if (![app.bundleIdentifier isEqual:@"com.openless.app"] ||
        ![app.bundleURL.pathExtension isEqual:@"app"] ||
        ![app.infoDictionary[@"CFBundlePackageType"] isEqual:@"APPL"] ||
        !release.length || ![app.infoDictionary[@"CFBundleVersion"] length]) return 0;
    unsigned flags = 1;
    SecStaticCodeRef code = NULL;
    if (SecStaticCodeCreateWithPath((__bridge CFURLRef)app.bundleURL,kSecCSDefaultFlags,&code)==errSecSuccess) {
        if (SecStaticCodeCheckValidity(code,kSecCSStrictValidate,NULL)==errSecSuccess) flags |= 2;
        CFRelease(code);
    }
    NSString *icon = app.infoDictionary[@"CFBundleIconFile"];
    if (icon.length) {
        NSURL *file = [app URLForResource:icon.stringByDeletingPathExtension withExtension:@"icns"];
        if (file && [[NSImage alloc] initWithContentsOfURL:file].valid) flags |= 4;
    }
    return flags;
}

unsigned ol_identity(char **version) {
    @autoreleasepool { return identity(version); }
}

int ol_login(int enable) {
    @autoreleasepool {
        if (identity(NULL)!=7) return 3;
        SMAppService *app = SMAppService.mainAppService;
        NSError *error = nil;
        SMAppServiceStatus initial = app.status;
        // A valid main bundle can have no record until its first registration.
        if (enable==1 && (initial==SMAppServiceStatusNotRegistered || initial==SMAppServiceStatusNotFound) &&
            ![app registerAndReturnError:&error] && app.status!=SMAppServiceStatusRequiresApproval) return -1;
        if (enable==0 && (initial==SMAppServiceStatusEnabled || initial==SMAppServiceStatusRequiresApproval) &&
            ![app unregisterAndReturnError:&error]) return -1;
        switch (app.status) {
          case SMAppServiceStatusEnabled: return 1;
          case SMAppServiceStatusNotRegistered: return 0;
          case SMAppServiceStatusNotFound: return enable==1 ? -1 : 4;
          case SMAppServiceStatusRequiresApproval: return 2;
          default: return 3;
        }
    }
}

void *ol_defaults(const char *domain,const char *key,const void *bytes,size_t n,bool write,size_t *len) {
    @autoreleasepool {
        NSString *name = @(domain);
        // Foundation rejects the current bundle identifier as a custom suite.
        BOOL application = [name isEqualToString:NSBundle.mainBundle.bundleIdentifier];
        NSUserDefaults *defaults = application ? NSUserDefaults.standardUserDefaults
                                               : [[NSUserDefaults alloc] initWithSuiteName:name];
        if (!defaults) { *len=SIZE_MAX; return NULL; }
        if (write) {
            if (bytes) [defaults setObject:[NSData dataWithBytes:bytes length:n] forKey:@(key)];
            else [defaults removeObjectForKey:@(key)];
            *len=1;
            return NULL;
        }
        NSData *value = application ? [defaults objectForKey:@(key)]
                                    : [defaults persistentDomainForName:name][@(key)];
        if (value && ![value isKindOfClass:NSData.class]) { *len=SIZE_MAX; return NULL; }
        if (!value) return NULL;
        *len=value.length;
        void *result = malloc(MAX(*len,1));
        if (result && *len) memcpy(result,value.bytes,*len);
        return result;
    }
}

void ol_startup_alert(const char *reason) {
    @autoreleasepool {
        if (!NSThread.isMainThread || ![NSBundle.mainBundle.bundleURL.pathExtension isEqual:@"app"]) return;
        [NSApplication.sharedApplication activate];
        NSAlert *alert = [NSAlert new];
        alert.alertStyle = NSAlertStyleCritical;
        alert.messageText = @"OpenLess could not start";
        alert.informativeText = @(reason);
        [alert addButtonWithTitle:@"Quit"];
        [alert runModal];
    }
}

static void mainThread(dispatch_block_t action) {
    if (NSThread.isMainThread) action();
    else dispatch_sync(dispatch_get_main_queue(),action);
}

bool ol_open(const char *value,bool reveal) {
    @autoreleasepool {
        __block BOOL result=NO;
        mainThread(^{
            if (reveal) result=[NSWorkspace.sharedWorkspace selectFile:@(value) inFileViewerRootedAtPath:@""];
            else result=[NSWorkspace.sharedWorkspace openURL:[NSURL URLWithString:@(value)]];
        });
        return result;
    }
}

int ol_permission(int kind,bool request) {
    @autoreleasepool {
        NSString *anchor=nil;
        int status=0;
        if (kind==0) {
            switch ([AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio]) {
                case AVAuthorizationStatusAuthorized: return 1;
                case AVAuthorizationStatusRestricted: return 3;
                case AVAuthorizationStatusDenied: anchor=@"Privacy_Microphone"; status=2; break;
                default:
                    if (request) [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted){ (void)granted; }];
                    return 0;
            }
        } else if (kind==1) {
            if (CGPreflightListenEventAccess()) return 1;
            anchor=@"Privacy_ListenEvent";
        } else if (kind==2) {
            if (AXIsProcessTrusted()) return 1;
            anchor=@"Privacy_Accessibility";
        } else if (kind==3) {
            if (CGPreflightScreenCaptureAccess()) return 1;
            anchor=@"Privacy_ScreenCapture";
        } else {
            if (!NSBundle.mainBundle.bundleIdentifier) return -1;
            UNUserNotificationCenter *center=UNUserNotificationCenter.currentNotificationCenter;
            dispatch_semaphore_t ready=dispatch_semaphore_create(0);
            __block int state=-1;
            [center getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *settings){
                switch(settings.authorizationStatus) {
                    case UNAuthorizationStatusAuthorized:
                    case UNAuthorizationStatusProvisional: state=1; break;
                    case UNAuthorizationStatusDenied: state=2; break;
                    default: state=0;
                }
                dispatch_semaphore_signal(ready);
            }];
            if (dispatch_semaphore_wait(ready,dispatch_time(DISPATCH_TIME_NOW,NSEC_PER_SEC))) return -1;
            if (request && state==0) [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert completionHandler:^(BOOL granted,NSError *error){ (void)granted; (void)error; }];
            if (request && state==2) ol_open("x-apple.systempreferences:com.apple.Notifications-Settings.extension",false);
            return state;
        }
        if (request && anchor) ol_open([@"x-apple.systempreferences:com.apple.preference.security?" stringByAppendingString:anchor].UTF8String,false);
        return status;
    }
}

bool ol_isolate(void) {
    @autoreleasepool {
        // Security's process-wide switch also applies to the Keychain Services
        // calls made by keyring. An isolated launch must never request user consent.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        return SecKeychainSetUserInteractionAllowed(false) == errSecSuccess;
#pragma clang diagnostic pop
    }
}
