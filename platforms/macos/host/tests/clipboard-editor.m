#import <AppKit/AppKit.h>

// The test process passes a unique, synthetic board. Never open the general
// pasteboard, activate another application or post a global keyboard event.
int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc != 2) return 2;
        NSString *name = [NSString stringWithUTF8String:argv[1]];
        if (!name.length || [name isEqualToString:NSPasteboardNameGeneral]) return 3;
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyProhibited];
        NSPasteboard *board = [NSPasteboard pasteboardWithName:name];
        NSTextView *editor = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 480, 240)];
        editor.richText = NO;
        editor.editable = YES;
        editor.string = @"prefix|suffix";
        editor.selectedRange = NSMakeRange(6, 1);
        if (![editor readSelectionFromPasteboard:board type:NSPasteboardTypeString]) return 4;
        NSRange selection = editor.selectedRange;
        NSData *result = [NSJSONSerialization dataWithJSONObject:@{
            @"value": editor.string,
            @"location": @(selection.location),
            @"length": @(selection.length)
        } options:0 error:NULL];
        if (!result) return 5;
        return [NSFileHandle.fileHandleWithStandardOutput writeData:result error:NULL] ? 0 : 6;
    }
}
