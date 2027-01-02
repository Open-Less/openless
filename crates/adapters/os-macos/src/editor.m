#import <AppKit/AppKit.h>
#import <stdatomic.h>
#import <ApplicationServices/ApplicationServices.h>
#import <Carbon/Carbon.h>

static id readAX(AXUIElementRef element,CFStringRef field) {
    CFTypeRef value=NULL;
    if (!element || AXUIElementCopyAttributeValue(element,field,&value)!=kAXErrorSuccess) return nil;
    return CFBridgingRelease(value);
}

@interface OLFocus:NSObject
@property(nonatomic,strong) id element;
@property(nonatomic,strong) id window;
@property(nonatomic,copy) NSString *app,*value,*selected,*domain,*document,*role;
@property(nonatomic) pid_t pid;
@property(nonatomic) NSRange selection,edited;
@property(nonatomic) BOOL terminal;
@property(nonatomic) uint64_t inputEpoch;
@end
@implementation OLFocus
@end

bool ol_scoped_app_access(void) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 270300
    if (@available(macOS 27.3, *)) return true;
#endif
    return false;
}

static BOOL mayAccess(NSString *bundle) {
    if (@available(macOS 27.3, *)) {
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 270300
        if (!bundle.length) return NO;
        NSDictionary *options = @{
            (__bridge NSString *)kAXTrustedCheckOptionPrompt: @NO,
            (__bridge NSString *)kAXTrustedCheckOptionTargetBundleIdentifier: bundle,
        };
        return AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)options);
#else
        // A partial grant cannot safely be interpreted by an older SDK.
        return NO;
#endif
    }
    return AXIsProcessTrusted();
}

bool ol_target_access(const char *bundle) {
    @autoreleasepool { return bundle && mayAccess(@(bundle)); }
}

char *ol_target_identity(void *handle) {
    @autoreleasepool {
        OLFocus *focus=(__bridge OLFocus *)handle;
        if (!focus.app.length || !mayAccess(focus.app)) return NULL;
        return strdup(focus.app.UTF8String);
    }
}

// A range-less editor cannot expose a cursor move, so also bind the
// receipt to intervening clicks and keystrokes (excluding modifier changes).
static uint64_t cursorEpoch(void) {
    return (uint64_t)CGEventSourceCounterForEventType(kCGEventSourceStateCombinedSessionState,kCGEventKeyDown) +
        CGEventSourceCounterForEventType(kCGEventSourceStateCombinedSessionState,kCGEventLeftMouseDown) +
        CGEventSourceCounterForEventType(kCGEventSourceStateCombinedSessionState,kCGEventRightMouseDown);
}

static BOOL precise(OLFocus *focus) {
    return focus.value && focus.selection.location != NSNotFound;
}

static OLFocus *snapshot(void) {
    if (IsSecureEventInputEnabled()) return nil;
    NSRunningApplication *front=NSWorkspace.sharedWorkspace.frontmostApplication;
    if (!front.active || !mayAccess(front.bundleIdentifier)) return nil;
    AXUIElementRef system=AXUIElementCreateSystemWide();
    id focused=readAX(system,kAXFocusedUIElementAttribute);
    CFRelease(system);
    AXUIElementRef field=(__bridge AXUIElementRef)focused;
    pid_t pid;
    if (!field || AXUIElementGetPid(field,&pid)!=kAXErrorSuccess || pid!=front.processIdentifier ||
        [readAX(field,kAXSubroleAttribute) isEqual:(__bridge NSString*)kAXSecureTextFieldSubrole]) return nil;
    NSRunningApplication *process=[NSRunningApplication runningApplicationWithProcessIdentifier:pid];
    if (!process.active || !mayAccess(process.bundleIdentifier)) return nil;
    OLFocus *result=[OLFocus new];
    result.element=focused;
    result.window=readAX(field,kAXWindowAttribute);
    result.app=process.bundleIdentifier ?: process.localizedName;
    result.pid=pid;
    result.terminal=[@[@"com.apple.Terminal",@"com.googlecode.iterm2",@"com.mitchellh.ghostty",@"dev.warp.Warp-Stable",@"net.kovidgoyal.kitty",@"org.alacritty"] containsObject:result.app];
    id role = readAX(field,kAXRoleAttribute);
    if (![role isKindOfClass:NSString.class]) return nil;
    result.role = role;
    if (!result.window && result.terminal && [result.role isEqual:(__bridge NSString *)kAXWindowRole])
        result.window = focused;
    if (!result.window || !result.app.length || [readAX(field,kAXEnabledAttribute) isEqual:@NO]) return nil;
    id raw=readAX(field,kAXValueAttribute);
    id range=readAX(field,kAXSelectedTextRangeAttribute);
    if (raw && ![raw isKindOfClass:NSString.class]) return nil;
    result.value = raw;
    result.selection = NSMakeRange(NSNotFound, 0);
    if (range) {
        CFRange selected;
        if (CFGetTypeID((__bridge CFTypeRef)range)!=AXValueGetTypeID() ||
            !AXValueGetValue((__bridge AXValueRef)range,kAXValueCFRangeType,&selected) ||
            selected.location<0 || selected.length<0 ||
            (raw && ((NSUInteger)selected.location>[raw length] ||
             (NSUInteger)selected.length>[raw length]-(NSUInteger)selected.location))) return nil;
        result.selection=NSMakeRange(selected.location,selected.length);
    }
    if (precise(result)) {
        result.selected=[result.value substringWithRange:result.selection];
    } else {
        // Missing AX text is common in terminal and web-backed editors.
        // Never use an opaque receipt to overwrite a known selection.
        if (!result.terminal && ![@[@"AXTextField", @"AXTextArea", @"AXComboBox"] containsObject:result.role]) return nil;
        id selected = readAX(field,kAXSelectedTextAttribute);
        if (result.selection.length || (selected && ![selected isEqual:@""])) return nil;
        result.selected = @"";
        result.inputEpoch = cursorEpoch();
    }
    result.edited=result.selection;
    id document=readAX((__bridge AXUIElementRef)result.window,kAXDocumentAttribute);
    if ([document isKindOfClass:NSString.class]) {
        result.document=document;
        NSURL *url=[NSURL URLWithString:document];
        if ([@[@"https",@"http"] containsObject:url.scheme]) result.domain=url.host;
    }
    return !IsSecureEventInputEnabled() && mayAccess(process.bundleIdentifier) ? result : nil;
}

static BOOL same(OLFocus *a,OLFocus *b,BOOL exact) {
    return a && b && a.pid==b.pid && [a.app isEqual:b.app] &&
        (a.document==b.document || [a.document isEqual:b.document]) &&
        (a.role==b.role || [a.role isEqual:b.role]) &&
        [a.window isEqual:b.window] && [a.element isEqual:b.element] &&
        (!exact || ((a.value==b.value || [a.value isEqual:b.value]) &&
                    NSEqualRanges(a.selection,b.selection) && a.inputEpoch==b.inputEpoch));
}

void *ol_capture(char **selected) {
    @autoreleasepool {
        OLFocus *s=snapshot();
        if (!s || !s.selected.UTF8String || strlen(s.selected.UTF8String)!=[s.selected lengthOfBytesUsingEncoding:NSUTF8StringEncoding]) return NULL;
        *selected=strdup(s.selected.UTF8String);
        return (void*)CFBridgingRetain(s);
    }
}
void ol_release(void *handle){CFRelease(handle);}

void *ol_continuation(void *handle) {
    @autoreleasepool {
        OLFocus *edited=(__bridge OLFocus*)handle, *now=snapshot();
        if (!same(edited,now,YES) || !precise(now) || now.terminal || now.selection.length ||
            now.selection.location!=NSMaxRange(edited.edited)) return NULL;
        return (void*)CFBridgingRetain(now);
    }
}

char *ol_scene(void *handle,char **domain,bool *terminal) {
    @autoreleasepool {
        OLFocus *s=(__bridge OLFocus*)handle;
        if (!same(s,snapshot(),YES)) return NULL;
        *terminal=s.terminal;
        if (s.domain.length) *domain=strdup(s.domain.UTF8String);
        return strdup(s.app.UTF8String);
    }
}

void *ol_icon(void *handle,size_t *len) {
    @autoreleasepool {
        OLFocus *s=(__bridge OLFocus*)handle;
        if (!same(s,snapshot(),YES)) return NULL;
        NSImage *icon=[NSRunningApplication runningApplicationWithProcessIdentifier:s.pid].icon;
        if (!icon.TIFFRepresentation) return NULL;
        NSData *png=[[NSBitmapImageRep imageRepWithData:icon.TIFFRepresentation] representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        if (!png.length) return NULL;
        void *copy=malloc(png.length);
        if (copy) { *len=png.length; memcpy(copy,png.bytes,*len); }
        return copy;
    }
}

char *ol_observed(void *handle) {
    @autoreleasepool {
        OLFocus *s=(__bridge OLFocus*)handle,*current=snapshot();
        if (!same(s,current,NO) || !precise(s) || !precise(current)) return NULL;
        NSString *before=[s.value substringToIndex:s.edited.location];
        NSString *after=[s.value substringFromIndex:NSMaxRange(s.edited)];
        if (![current.value hasPrefix:before] || ![current.value hasSuffix:after] ||
            current.value.length<before.length+after.length) return NULL;
        return strdup([current.value substringWithRange:NSMakeRange(before.length,current.value.length-before.length-after.length)].UTF8String);
    }
}

static NSInteger writeItem(NSPasteboardItem *item, NSInteger expected, NSArray *saved) {
    NSPasteboard *board = NSPasteboard.generalPasteboard;
    if (![item setString:@"OpenLess" forType:@"com.openless.copy"] ||
        ![item setData:NSData.data forType:@"org.nspasteboard.TransientType"] ||
        ![item setData:NSData.data forType:@"org.nspasteboard.AutoGeneratedType"] ||
        expected < 0 || board.changeCount != expected) return -1;
    NSInteger owned = [board clearContents];
    if (owned < 0 || board.changeCount != owned) return -1;
    if (![board writeObjects:@[item]]) {
        if (saved.count && board.changeCount == owned) [board writeObjects:saved];
        return -1;
    }
    return board.changeCount == owned ? owned : -1;
}

bool ol_copy(const char *text) {
    @autoreleasepool {
        NSPasteboardItem *item = [NSPasteboardItem new];
        return [item setString:@(text) forType:NSPasteboardTypeString] &&
            writeItem(item, NSPasteboard.generalPasteboard.changeCount, nil) >= 0;
    }
}

static _Atomic bool restorePasteboard = true;
static _Atomic bool forcePaste;
void ol_insertion(bool restore, bool paste) {
    restorePasteboard = restore;
    forcePaste = paste;
}

// Only snapshot explicit, bounded nonprivate representations when the user
// enabled restoration and the OS already permits programmatic reads.
static NSArray<NSPasteboardItem *> *previousItems(NSPasteboard *board) {
    if (!restorePasteboard) return nil;
    if (@available(macOS 15.4,*)) {
        if (board.accessBehavior != NSPasteboardAccessBehaviorAlwaysAllow) return nil;
    }
    for (NSString *type in board.types) {
        NSString *value = type.lowercaseString;
        for (NSString *marker in @[@"concealed",@"transient",@"password",@"autogenerated",@"keepass",@"bitwarden",@"agilebits"])
            if ([value containsString:marker]) return nil;
    }
    NSMutableArray *copies = [NSMutableArray new];
    NSUInteger budget = 8*1024*1024;
    for (NSPasteboardItem *old in board.pasteboardItems) {
        if (copies.count >= 16) return nil;
        NSPasteboardItem *copy = [NSPasteboardItem new];
        for (NSString *type in old.types) {
            NSData *data = [old dataForType:type];
            if (!data || data.length > budget || ![copy setData:data forType:type]) return nil;
            budget -= data.length;
        }
        [copies addObject:copy];
    }
    return copies;
}

// Posting the key pair is not a receipt. Only a changed, exact value and
// the expected post-edit caret can authorize continuation or restoration.
static int confirmPaste(OLFocus *s, NSString *text, void **next) {
    if (!next || !text || !s.value) return -2;
    NSRange replaced = s.selection;
    if (replaced.location == NSNotFound) {
        if (s.value.length) return -2;
        replaced = NSMakeRange(0, 0);
    }
    NSString *expected = [s.value stringByReplacingCharactersInRange:replaced withString:text];
    if ([expected isEqual:s.value]) return -2;
    NSRange inserted = NSMakeRange(replaced.location, text.length);
    for (int i = 0; i < 12; i++) {
        @autoreleasepool {
            if (i) [NSThread sleepForTimeInterval:0.01];
            OLFocus *after = snapshot();
            if (!same(s, after, NO)) return -2;
            if ([expected isEqual:after.value] &&
                (NSEqualRanges(after.selection, NSMakeRange(NSMaxRange(inserted), 0)) ||
                 (s.selection.location == NSNotFound && after.selection.location == NSNotFound))) {
                after.edited = inserted;
                *next = (void *)CFBridgingRetain(after);
                return 1;
            }
            if (![s.value isEqual:after.value] && ![expected isEqual:after.value]) return -2;
        }
    }
    return -2;
}

static int directedPaste(OLFocus *s, NSPasteboardItem *item, NSString *text, void **next) {
    if (!same(s,snapshot(),YES)) return 0;
    if (!CGPreflightPostEventAccess() || IsSecureEventInputEnabled()) return -1;
    NSPasteboard *board = NSPasteboard.generalPasteboard;
    NSInteger before = board.changeCount;
    NSArray *saved = previousItems(board);
    if (!same(s,snapshot(),YES)) return 0;
    NSInteger written = writeItem(item,before,saved);
    if (written < 0) return -1;
    CGEventRef down = CGEventCreateKeyboardEvent(NULL,9,true);
    CGEventRef up = CGEventCreateKeyboardEvent(NULL,9,false);
    const bool currentTarget = same(s,snapshot(),YES);
    const bool sent = down && up && currentTarget && written == board.changeCount &&
        [board.types containsObject:@"com.openless.copy"] &&
        CGPreflightPostEventAccess() && !IsSecureEventInputEnabled();
    if (sent) {
        CGEventSetFlags(down,kCGEventFlagMaskCommand);
        CGEventSetFlags(up,kCGEventFlagMaskCommand);
        CGEventPostToPid(s.pid,down);
        CGEventPostToPid(s.pid,up);
    }
    if (down) CFRelease(down);
    if (up) CFRelease(up);
    if (saved) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, sent ? 450*NSEC_PER_MSEC : 0),dispatch_get_main_queue(),^{
            NSPasteboard *current = NSPasteboard.generalPasteboard;
            if (current.changeCount != written || ![current.types containsObject:@"com.openless.copy"]) return;
            [current clearContents];
            if (saved.count) [current writeObjects:saved];
        });
    }
    if (!sent) return currentTarget ? -1 : 0;
    return confirmPaste(s, text, next);
}

typedef struct {int kind;const void *data;size_t len;} OLPiece;
int ol_mixed(void *handle, const OLPiece *parts, size_t count) {
    @autoreleasepool {
        OLFocus *s = (__bridge OLFocus *)handle;
        if (s.terminal || !same(s,snapshot(),YES)) return 0;
        NSMutableAttributedString *content = [NSMutableAttributedString new];
        for (size_t i = 0; i < count; ++i) {
            OLPiece p = parts[i];
            NSData *data = [NSData dataWithBytes:p.data length:p.len];
            NSAttributedString *fragment = nil;
            if (p.kind == 1) {
                NSTextAttachment *attachment = [[NSTextAttachment alloc] initWithData:data ofType:@"public.png"];
                fragment = [NSAttributedString attributedStringWithAttachment:attachment];
            } else {
                NSString *text = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
                if (!text) return -1;
                if (p.kind == 0) fragment = [[NSAttributedString alloc] initWithString:text];
                else {
                    NSURL *file = [NSURL URLWithString:text];
                    if (!file.isFileURL || !file.lastPathComponent) return -1;
                    fragment = [[NSAttributedString alloc] initWithString:file.lastPathComponent attributes:@{NSLinkAttributeName:file}];
                }
            }
            if (!fragment) return -1;
            [content appendAttributedString:fragment];
        }
        NSPasteboardItem *item = [NSPasteboardItem new];
        NSData *rtfd = [content RTFDFromRange:NSMakeRange(0,content.length) documentAttributes:@{}];
        if (!rtfd || ![item setData:rtfd forType:NSPasteboardTypeRTFD]) return -1;
        return directedPaste(s,item,nil,NULL);
    }
}
int ol_replace(void *handle,const char *replacement,void **next) {
    @autoreleasepool {
        OLFocus *s=(__bridge OLFocus*)handle;
        if (!same(s,snapshot(),YES)) return 0;
        AXUIElementRef field=(__bridge AXUIElementRef)s.element;
        Boolean writable=false;
        BOOL direct = precise(s) && !s.terminal &&
            AXUIElementIsAttributeSettable(field,kAXSelectedTextAttribute,&writable)==kAXErrorSuccess && writable;
        if (!direct || (forcePaste && NSEqualRanges(s.edited,s.selection))) {
            if (!NSEqualRanges(s.edited,s.selection) || (s.terminal && s.edited.length)) return -1;
            NSPasteboardItem *item = [NSPasteboardItem new];
            if (![item setString:@(replacement) forType:NSPasteboardTypeString]) return -1;
            return directedPaste(s,item,@(replacement),next);
        }
        NSString *text=@(replacement);
        NSString *expected=[s.value stringByReplacingCharactersInRange:s.edited withString:text];
        if (!NSEqualRanges(s.selection,s.edited)) {
            CFRange range=CFRangeMake(s.edited.location,s.edited.length);
            AXValueRef selection=AXValueCreate(kAXValueCFRangeType,&range);
            AXError status=AXUIElementSetAttributeValue(field,kAXSelectedTextRangeAttribute,selection);
            CFRelease(selection);
            if (status!=kAXErrorSuccess) return -2;
        }
        OLFocus *current=snapshot();
        if (!same(s,current,NO) || ![s.value isEqual:current.value] || !NSEqualRanges(current.selection,s.edited)) return 0;
        if (AXUIElementSetAttributeValue(field,kAXSelectedTextAttribute,(__bridge CFStringRef)text)!=kAXErrorSuccess) return -2;
        OLFocus *after=snapshot();
        if (!same(s,after,NO) || !precise(after) || ![expected isEqual:after.value]) return -2;
        after.edited=NSMakeRange(s.edited.location,text.length);
        *next=(void*)CFBridgingRetain(after);
        return 1;
    }
}

int ol_writable(void *handle) {
    @autoreleasepool {
        OLFocus *s = (__bridge OLFocus *)handle;
        if (!same(s,snapshot(),YES)) return -1;
        Boolean writable = false;
        AXError status = AXUIElementIsAttributeSettable((__bridge AXUIElementRef)s.element,kAXSelectedTextAttribute,&writable);
        if (!same(s,snapshot(),YES)) return -1;
        return (precise(s) && !s.terminal && status == kAXErrorSuccess && writable) ||
            ((!s.terminal || !s.selection.length) && CGPreflightPostEventAccess() && !IsSecureEventInputEnabled());
    }
}

uint64_t ol_input_count(void) {
    return cursorEpoch() + CGEventSourceCounterForEventType(kCGEventSourceStateCombinedSessionState,kCGEventFlagsChanged);
}
bool ol_enter(void *handle, uint64_t sequence) {
    @autoreleasepool {
        OLFocus *s = (__bridge OLFocus *)handle;
        if (!precise(s) || s.terminal || s.selection.length || !CGPreflightPostEventAccess() || !same(s,snapshot(),YES) || sequence != ol_input_count()) return false;
        CGEventRef down = CGEventCreateKeyboardEvent(NULL,36,true);
        CGEventRef up = CGEventCreateKeyboardEvent(NULL,36,false);
        bool sent = down && up && same(s,snapshot(),YES) && sequence == ol_input_count();
        if (sent) {
            CGEventSetFlags(down,0); CGEventSetFlags(up,0);
            CGEventPostToPid(s.pid,down); CGEventPostToPid(s.pid,up);
        }
        if (down) CFRelease(down);
        if (up) CFRelease(up);
        return sent;
    }
}
