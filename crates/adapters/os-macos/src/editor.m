#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

static id readAX(AXUIElementRef element,CFStringRef field) {
    CFTypeRef value=NULL;
    if (!element || AXUIElementCopyAttributeValue(element,field,&value)!=kAXErrorSuccess) return nil;
    return CFBridgingRelease(value);
}

@interface OLFocus:NSObject
@property(nonatomic,strong) id element;
@property(nonatomic,strong) id window;
@property(nonatomic,copy) NSString *app,*value,*selected,*domain;
@property(nonatomic) pid_t pid;
@property(nonatomic) NSRange selection,edited;
@property(nonatomic) BOOL terminal;
@end
@implementation OLFocus
@end

static OLFocus *snapshot(void) {
    if (!AXIsProcessTrusted()) return nil;
    AXUIElementRef system=AXUIElementCreateSystemWide();
    id focused=readAX(system,kAXFocusedUIElementAttribute);
    CFRelease(system);
    AXUIElementRef field=(__bridge AXUIElementRef)focused;
    pid_t pid;
    if (!field || AXUIElementGetPid(field,&pid)!=kAXErrorSuccess ||
        [readAX(field,kAXSubroleAttribute) isEqual:(__bridge NSString*)kAXSecureTextFieldSubrole]) return nil;
    NSRunningApplication *process=[NSRunningApplication runningApplicationWithProcessIdentifier:pid];
    if (!process.active) return nil;
    OLFocus *result=[OLFocus new];
    result.element=focused;
    result.window=readAX(field,kAXWindowAttribute);
    result.app=process.bundleIdentifier ?: process.localizedName;
    result.pid=pid;
    result.terminal=[@[@"com.apple.Terminal",@"com.googlecode.iterm2",@"com.mitchellh.ghostty",@"dev.warp.Warp-Stable",@"net.kovidgoyal.kitty",@"org.alacritty"] containsObject:result.app];
    if (!result.window || !result.app.length) return nil;
    id raw=readAX(field,kAXValueAttribute);
    id range=readAX(field,kAXSelectedTextRangeAttribute);
    CFRange selected;
    if (![raw isKindOfClass:NSString.class] || !range ||
        CFGetTypeID((__bridge CFTypeRef)range)!=AXValueGetTypeID() ||
        !AXValueGetValue((__bridge AXValueRef)range,kAXValueCFRangeType,&selected) ||
        selected.location<0 || selected.length<0 || (NSUInteger)selected.location>[raw length] ||
        (NSUInteger)selected.length>[raw length]-(NSUInteger)selected.location) return nil;
    result.value=raw;
    result.selection=NSMakeRange(selected.location,selected.length);
    result.selected=[result.value substringWithRange:result.selection];
    result.edited=result.selection;
    id document=readAX((__bridge AXUIElementRef)result.window,kAXDocumentAttribute);
    if ([document isKindOfClass:NSString.class]) {
        NSURL *url=[NSURL URLWithString:document];
        if ([@[@"https",@"http"] containsObject:url.scheme]) result.domain=url.host;
    }
    return result;
}

static BOOL same(OLFocus *a,OLFocus *b,BOOL exact) {
    return a && b && a.pid==b.pid && [a.window isEqual:b.window] && [a.element isEqual:b.element] &&
        (!exact || ([a.value isEqual:b.value] && NSEqualRanges(a.selection,b.selection)));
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
        if (!same(s,current,NO)) return NULL;
        NSString *before=[s.value substringToIndex:s.edited.location];
        NSString *after=[s.value substringFromIndex:NSMaxRange(s.edited)];
        if (![current.value hasPrefix:before] || ![current.value hasSuffix:after] ||
            current.value.length<before.length+after.length) return NULL;
        return strdup([current.value substringWithRange:NSMakeRange(before.length,current.value.length-before.length-after.length)].UTF8String);
    }
}

bool ol_copy(const char *text) {
    @autoreleasepool {
        NSPasteboard *board=NSPasteboard.generalPasteboard;
        [board clearContents];
        return [board setString:@(text) forType:NSPasteboardTypeString];
    }
}

int ol_replace(void *handle,const char *replacement,void **next) {
    @autoreleasepool {
        OLFocus *s=(__bridge OLFocus*)handle;
        if (!same(s,snapshot(),YES)) return 0;
        AXUIElementRef field=(__bridge AXUIElementRef)s.element;
        if (s.terminal) {
            if (s.edited.length) return -1;
            if (!ol_copy(replacement)) return -2;
            if (!same(s,snapshot(),YES)) return -2;
            CGEventRef down=CGEventCreateKeyboardEvent(NULL,9,true);
            CGEventRef up=CGEventCreateKeyboardEvent(NULL,9,false);
            if (down && up) {
                CGEventSetFlags(down,kCGEventFlagMaskCommand);
                CGEventSetFlags(up,kCGEventFlagMaskCommand);
                CGEventPostToPid(s.pid,down);
                CGEventPostToPid(s.pid,up);
            }
            if (down) CFRelease(down);
            if (up) CFRelease(up);
            // Paste is asynchronous. Never authorize a second send or undo.
            return -2;
        }
        Boolean writable=false;
        if (AXUIElementIsAttributeSettable(field,kAXSelectedTextAttribute,&writable)!=kAXErrorSuccess || !writable) return -1;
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
        if (!same(s,after,NO) || ![expected isEqual:after.value]) return -2;
        after.edited=NSMakeRange(s.edited.location,text.length);
        *next=(void*)CFBridgingRetain(after);
        return 1;
    }
}
