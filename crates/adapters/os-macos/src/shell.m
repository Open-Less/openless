#import <AppKit/AppKit.h>
#import <UserNotifications/UserNotifications.h>
extern void ol_action(uint64_t identity);
@interface OLMenu:NSObject
@end
@implementation OLMenu
-(void)invoke:(NSMenuItem*)item { ol_action([item.representedObject unsignedLongLongValue]); }
@end

static NSStatusItem *item;
static OLMenu *target;
static NSMenu *project(NSArray *rows) {
    NSMenu *menu = [NSMenu new];
    menu.autoenablesItems = NO;
    for (NSDictionary *row in rows) {
        NSArray *children = row[@"children"];
        NSMenuItem *entry = [[NSMenuItem alloc] initWithTitle:row[@"label"] action:@selector(invoke:) keyEquivalent:@""];
        entry.representedObject = row[@"id"];
        entry.target = target;
        entry.enabled = [row[@"enabled"] boolValue];
        entry.state = [row[@"checked"] boolValue] ? NSControlStateValueOn : NSControlStateValueOff;
        if (children.count) entry.submenu = project(children);
        [menu addItem:entry];
    }
    return menu;
}
bool ol_tray(const char *title, const void *image, size_t length) {
    if (!NSThread.isMainThread) return false;
    if (!title) {
        if (item) [NSStatusBar.systemStatusBar removeStatusItem:item];
        item = nil; target = nil; return true;
    }
    if (!item) {
        NSImage *icon = [[NSImage alloc] initWithData:[NSData dataWithBytes:image length:length]];
        if (!icon.valid) return false;
        item = [NSStatusBar.systemStatusBar statusItemWithLength:NSSquareStatusItemLength];
        target = [OLMenu new];
        icon.size = NSMakeSize(18,18);
        icon.template = YES;
        item.button.image = icon;
    }
    item.button.toolTip = @(title);
    item.button.accessibilityLabel = @(title);
    return item != nil;
}
bool ol_menu(const void *json, size_t length) {
    if (!NSThread.isMainThread || !item) return false;
    NSArray *rows = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:json length:length] options:0 error:nil];
    if (![rows isKindOfClass:NSArray.class]) return false;
    item.menu = project(rows);
    return true;
}

@interface OLNotifications : NSObject <UNUserNotificationCenterDelegate>
@end
@implementation OLNotifications
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))complete {
    complete(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList);
}
@end

bool ol_notify(const char *title, const char *body) {
    if (!NSBundle.mainBundle.bundleIdentifier) return false;
    // The center holds a weak delegate, independent of tray visibility.
    static OLNotifications *presenter;
    static dispatch_once_t once;
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    dispatch_once(&once, ^{
        presenter = [OLNotifications new];
        center.delegate = presenter;
    });
    UNMutableNotificationContent *content = [UNMutableNotificationContent new];
    content.title = @(title);
    content.body = @(body);
    UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString content:content trigger:nil];
    [center addNotificationRequest:request withCompletionHandler:nil];
    return true;
}
