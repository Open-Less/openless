#import <Foundation/Foundation.h>
#import <ServiceManagement/ServiceManagement.h>

// Status codes shared with apps/desktop/src/startup.rs (never raw enum ordinals):
//   0 = Enabled, 1 = RequiresApproval, 2 = NotRegistered, 3 = NotFound.
// Error codes:
//   0 = success, -1 = failed, -2 = kSMErrorAlreadyRegistered (register),
//   -3 = kSMErrorJobNotFound (unregister, idempotent).

static int OLMapServiceStatus(SMAppServiceStatus status) {
    switch (status) {
        case SMAppServiceStatusEnabled:
            return 0;
        case SMAppServiceStatusRequiresApproval:
            return 1;
        case SMAppServiceStatusNotRegistered:
            return 2;
        case SMAppServiceStatusNotFound:
            return 3;
    }
}

int openless_startup_sma_status(void) {
    return OLMapServiceStatus([SMAppService mainAppService].status);
}

int openless_startup_sma_register(void) {
    NSError *error = nil;
    BOOL ok = [[SMAppService mainAppService] registerAndReturnError:&error];
    if (ok) {
        return 0;
    }
    if (error != nil && error.code == kSMErrorAlreadyRegistered) {
        return -2;
    }
    return -1;
}

int openless_startup_sma_unregister(void) {
    NSError *error = nil;
    BOOL ok = [[SMAppService mainAppService] unregisterAndReturnError:&error];
    if (ok) {
        return 0;
    }
    if (error != nil && error.code == kSMErrorJobNotFound) {
        return -3;
    }
    return -1;
}

void openless_startup_sma_open_login_items(void) {
    [SMAppService openSystemSettingsLoginItems];
}
