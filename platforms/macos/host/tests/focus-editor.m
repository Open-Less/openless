// Disposable foreground application for the opt-in AX test. The two fields
// deliberately have identical contents, selection, window and process.
#import <AppKit/AppKit.h>

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 450, 160)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        window.title = @"OpenLess AX fixture";
        [window center];
        NSTextField *first = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 104, 410, 28)];
        NSTextField *second = [[NSTextField alloc] initWithFrame:NSMakeRect(20, 64, 410, 28)];
        NSSecureTextField *secure = [[NSSecureTextField alloc] initWithFrame:NSMakeRect(20, 24, 410, 28)];
        first.stringValue = second.stringValue = @"前🙂old尾";
        for (NSTextField *field in @[first, second, secure]) {
            [window.contentView addSubview:field];
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            [window makeKeyAndOrderFront:nil];
            [NSApp activateIgnoringOtherApps:YES];
        });
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            int command;
            while ((command = getchar()) != EOF) {
                dispatch_sync(dispatch_get_main_queue(), ^{
                    if (command == 'v') {
                        BOOL valid = [first.stringValue isEqualToString:@"前🙂old尾"]
                            && [second.stringValue isEqualToString:@"前🙂GPUI 新尾"];
                        puts(valid ? "verified" : "wrong field or text");
                    } else {
                        NSTextField *field = command == 'a' ? first : command == 'b' ? second : secure;
                        [window makeFirstResponder:field];
                        if (field != secure) {
                            [(NSTextView *)field.currentEditor setSelectedRange:NSMakeRange(3, 3)];
                        }
                        puts("ready");
                    }
                    fflush(stdout);
                });
            }
            dispatch_async(dispatch_get_main_queue(), ^{ [NSApp terminate:nil]; });
        });
        [NSApp run];
    }
}
