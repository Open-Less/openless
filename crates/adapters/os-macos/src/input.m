#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <ApplicationServices/ApplicationServices.h>
#import <IOKit/hidsystem/ev_keymap.h>
extern bool ol_key(unsigned short usage,bool pressed,bool modified);
extern void ol_copy_gesture(void);
static CFMachPortRef tap;
static CFRunLoopSourceRef source;
static const CGEventFlags modifiers = kCGEventFlagMaskShift | kCGEventFlagMaskControl |
    kCGEventFlagMaskAlternate | kCGEventFlagMaskCommand | kCGEventFlagMaskSecondaryFn;
bool ol_key_event(CGEventType type, int64_t code, CGEventFlags flags);
static CGEventRef handle(CGEventTapProxy proxy,CGEventType type,CGEventRef event,void *context) {
    (void)proxy;
    (void)context;
    if (type==kCGEventTapDisabledByTimeout || type==kCGEventTapDisabledByUserInput) {
        if(tap) CGEventTapEnable(tap,true);
        return event;
    }
    int64_t code = CGEventGetIntegerValueField(event,kCGKeyboardEventKeycode);
    CGEventFlags flags = CGEventGetFlags(event);
    if (code == 176 && type == kCGEventKeyDown) {
        if (IsSecureEventInputEnabled() || CGEventGetIntegerValueField(event,kCGEventSourceUnixProcessID) ||
            CGEventGetIntegerValueField(event,kCGKeyboardEventAutorepeat)) return event;
        // Function-row keys can set this bit without the physical Fn key.
        if (!CGEventSourceKeyState(kCGEventSourceStateHIDSystemState,kVK_Function))
            flags &= ~kCGEventFlagMaskSecondaryFn;
    }
    if (type == kCGEventKeyDown && code == kVK_ANSI_C &&
        (flags & modifiers) == kCGEventFlagMaskCommand &&
        !CGEventGetIntegerValueField(event,kCGKeyboardEventAutorepeat)) ol_copy_gesture();
    return ol_key_event(type,code,flags) ? NULL : event;
}

bool ol_key_event(CGEventType type, int64_t code, CGEventFlags flags) {
    static const unsigned char hid[177]={
        4,22,7,9,11,10,29,27,6,25,0,5,20,26,8,21,28,23,30,31,32,33,35,34,46,38,36,45,37,39,48,18,
        24,47,12,19,40,15,13,52,14,51,49,54,56,17,16,55,43,44,53,42,0,41,231,227,225,57,226,224,229,230,228,255,
        [122]=58,[120]=59,[99]=60,[118]=61,[96]=62,[97]=63,[98]=64,[100]=65,[101]=66,[109]=67,[103]=68,[111]=69,
        [kVK_F13]=104,[kVK_F14]=105,[kVK_F15]=106,[kVK_F16]=107,
        [kVK_F17]=108,[kVK_F18]=109,[kVK_F19]=110,[kVK_F20]=111,
        [kVK_ForwardDelete]=76,[kVK_RightArrow]=79,[kVK_LeftArrow]=80,[kVK_DownArrow]=81,[kVK_UpArrow]=82,
        [176]=0xfe
    };
    if (code<0 || (uint64_t)code>=sizeof(hid) || !hid[code]) return false;
    if (code == 176 && type == kCGEventKeyDown && (flags & modifiers)) return false;
    bool down=type==kCGEventKeyDown;
    if (type==kCGEventFlagsChanged) {
        static const CGEventFlags masks[10]={
            NX_DEVICERCMDKEYMASK,NX_DEVICELCMDKEYMASK,NX_DEVICELSHIFTKEYMASK,0,
            NX_DEVICELALTKEYMASK,NX_DEVICELCTLKEYMASK,NX_DEVICERSHIFTKEYMASK,
            NX_DEVICERALTKEYMASK,NX_DEVICERCTLKEYMASK,kCGEventFlagMaskSecondaryFn
        };
        if (code<54 || code>63) return false;
        if (code == kVK_CapsLock) {
            // A lock-state change is a complete gesture, not a held key.
            bool consumed = ol_key(hid[code],true,false);
            return ol_key(hid[code],false,false) || consumed;
        }
        down=(flags&masks[code-54])!=0;
    }
    return ol_key(hid[code],down,(flags&modifiers)!=0);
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
