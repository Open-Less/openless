#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
extern void ol_action(size_t index);
@interface OLMenu:NSObject
@end
@implementation OLMenu
-(void)invoke:(NSMenuItem*)item { ol_action(item.tag); }
@end

bool ol_tray(const char *title) {
    if (!NSThread.isMainThread) return false;
    static NSStatusItem *item;
    static OLMenu *target;
    if (!title) {
        if(item) [NSStatusBar.systemStatusBar removeStatusItem:item];
        item=nil; target=nil; return true;
    }
    if(!item) {
        item=[NSStatusBar.systemStatusBar statusItemWithLength:NSSquareStatusItemLength];
        target=[OLMenu new];
        NSMenu *menu=[NSMenu new];
        for (NSString *label in @[@"Open OpenLess",@"Settings…",@"Start Dictation",@"Stop Dictation",@"Cancel Dictation",@"Quit OpenLess"]) {
            NSMenuItem *entry=[[NSMenuItem alloc] initWithTitle:label action:@selector(invoke:) keyEquivalent:@""];
            entry.tag=menu.numberOfItems;
            entry.target=target;
            [menu addItem:entry];
        }
        item.menu=menu;
        NSImage *icon=[NSApp.applicationIconImage copy];
        icon.size=NSMakeSize(18,18);
        item.button.image=icon;
    }
    item.button.toolTip=@(title);
    item.button.accessibilityLabel=@(title);
    return item!=nil;
}

bool ol_window(NSInteger number,int action,bool floating) {
    if (!NSThread.isMainThread) return false;
    NSWindow *window=[NSApp windowWithWindowNumber:number];
    if (!window) return false;
    if(floating) {
        window.level=NSFloatingWindowLevel;
        window.collectionBehavior|=NSWindowCollectionBehaviorCanJoinAllSpaces|NSWindowCollectionBehaviorFullScreenAuxiliary;
    }
    switch(action) {
        case 0:[window orderFrontRegardless];break;
        case 1:[window orderOut:nil];break;
        case 2:[window makeKeyAndOrderFront:nil];break;
        default:return false;
    }
    return true;
}

bool ol_notify(const char *body) {
    if(!NSBundle.mainBundle.bundleIdentifier) return false;
    UNMutableNotificationContent *content=[UNMutableNotificationContent new];
    content.title=@"OpenLess";
    content.body=@(body);
    UNNotificationRequest *request=[UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString content:content trigger:nil];
    [UNUserNotificationCenter.currentNotificationCenter addNotificationRequest:request withCompletionHandler:nil];
    return true;
}
