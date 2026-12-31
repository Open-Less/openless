#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>

int openless_macos_workspace_open_url(const char *url_utf8) {
    if (url_utf8 == NULL) {
        return 0;
    }
    NSString *string = [NSString stringWithUTF8String:url_utf8];
    if (string == nil) {
        return 0;
    }
    NSURL *url = [NSURL URLWithString:string];
    if (url == nil) {
        return 0;
    }
    return [[NSWorkspace sharedWorkspace] openURL:url] ? 1 : 0;
}

int openless_macos_workspace_reveal_path(const char *path_utf8) {
    if (path_utf8 == NULL) {
        return 0;
    }
    NSString *string = [NSString stringWithUTF8String:path_utf8];
    if (string == nil) {
        return 0;
    }
    NSURL *url = [NSURL fileURLWithPath:string];
    if (url == nil) {
        return 0;
    }
    [[NSWorkspace sharedWorkspace] activateFileViewerSelectingURLs:@[ url ]];
    return 1;
}
