#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>
#import <IOKit/hidsystem/ev_keymap.h>
extern bool ol_key(unsigned short usage,bool pressed,bool modified);
extern void ol_copy_gesture(void);
static CFMachPortRef tap;
static CFRunLoopSourceRef source;
static CGEventRef handle(CGEventTapProxy proxy,CGEventType type,CGEventRef event,void *context) {
    (void)proxy;
    (void)context;
    if (type==kCGEventTapDisabledByTimeout || type==kCGEventTapDisabledByUserInput) {
        if(tap) CGEventTapEnable(tap,true);
        return event;
    }
    static const unsigned char hid[128]={
        4,22,7,9,11,10,29,27,6,25,0,5,20,26,8,21,28,23,30,31,32,33,35,34,0,38,36,0,37,39,0,18,
        24,0,12,19,40,15,13,0,14,0,0,0,0,17,16,0,43,44,0,0,0,41,231,227,225,0,226,224,229,230,228,255,
        [122]=58,[120]=59,[99]=60,[118]=61,[96]=62,[97]=63,[98]=64,[100]=65,[101]=66,[109]=67,[103]=68,[111]=69
    };
    int64_t code=CGEventGetIntegerValueField(event,kCGKeyboardEventKeycode);
    if (code<0 || code>=128 || !hid[code]) return event;
    bool down=type==kCGEventKeyDown;
    if (type==kCGEventFlagsChanged) {
        static const CGEventFlags masks[10]={
            NX_DEVICERCMDKEYMASK,NX_DEVICELCMDKEYMASK,NX_DEVICELSHIFTKEYMASK,0,
            NX_DEVICELALTKEYMASK,NX_DEVICELCTLKEYMASK,NX_DEVICERSHIFTKEYMASK,
            NX_DEVICERALTKEYMASK,NX_DEVICERCTLKEYMASK,kCGEventFlagMaskSecondaryFn
        };
        if (code<54 || code>63) return event;
        down=(CGEventGetFlags(event)&masks[code-54])!=0;
    }
    const CGEventFlags modifiers=kCGEventFlagMaskShift|kCGEventFlagMaskControl|kCGEventFlagMaskAlternate|kCGEventFlagMaskCommand|kCGEventFlagMaskSecondaryFn;
    if (type==kCGEventKeyDown && code==8 && (CGEventGetFlags(event)&modifiers)==kCGEventFlagMaskCommand &&
        !CGEventGetIntegerValueField(event,kCGKeyboardEventAutorepeat)) ol_copy_gesture();
    return ol_key(hid[code],down,(CGEventGetFlags(event)&modifiers)!=0) ? NULL : event;
}

bool ol_tap(bool enable) {
    if(!NSThread.isMainThread){
        __block bool ok=false;
        dispatch_sync(dispatch_get_main_queue(),^{ok=ol_tap(enable);});
        return ok;
    }
    if (enable && !tap) {
        if (!CGPreflightListenEventAccess()) return false;
        CGEventMask mask=CGEventMaskBit(kCGEventKeyDown)|CGEventMaskBit(kCGEventKeyUp)|CGEventMaskBit(kCGEventFlagsChanged);
        tap=CGEventTapCreate(kCGSessionEventTap,kCGHeadInsertEventTap,AXIsProcessTrusted() ? kCGEventTapOptionDefault : kCGEventTapOptionListenOnly,mask,handle,NULL);
        if (!tap) return false;
        source=CFMachPortCreateRunLoopSource(NULL,tap,0);
        if (!source) {
            CFMachPortInvalidate(tap); CFRelease(tap); tap = NULL;
            return false;
        }
        CFRunLoopAddSource(CFRunLoopGetMain(),source,kCFRunLoopCommonModes);
        CGEventTapEnable(tap,true);
        if (!CFMachPortIsValid(tap) || !CGEventTapIsEnabled(tap)) {
            ol_tap(false);
            return false;
        }
    } else if(!enable && tap) {
        CFRunLoopRemoveSource(CFRunLoopGetMain(),source,kCFRunLoopCommonModes);
        CFMachPortInvalidate(tap);
        CFRelease(source); CFRelease(tap);
        source=NULL; tap=NULL;
    }
    return true;
}

// The speech actor owns the subscription. Never start an orphaned tap after
// that subscription failed or was dropped while the diagnostic was pending.
bool ol_retry_tap(void) {
    if (!NSThread.isMainThread) {
        __block bool ok = false;
        dispatch_sync(dispatch_get_main_queue(), ^{ ok = ol_retry_tap(); });
        return ok;
    }
    if (!tap) return false;
    if (CFMachPortIsValid(tap)) {
        if (!CGEventTapIsEnabled(tap)) CGEventTapEnable(tap, true);
        if (CGEventTapIsEnabled(tap)) return true;
    }
    ol_tap(false);
    return ol_tap(true);
}
