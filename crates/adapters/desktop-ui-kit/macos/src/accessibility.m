#import <AppKit/AppKit.h>
#include <stdint.h>

typedef struct {
    uint64_t identifier;
    uint32_t role;
    const char *label, *value;
    float frame[4];
    bool enabled,focused,checked,expanded;
} OLControl;

typedef void (*OLAction)(const void*,uint64_t,int32_t);
@class OLAXElement;
@interface OLAXTree : NSObject
@property(weak) NSView *view;
@property const void *handler;
@property OLAction send;
@property(strong) NSDictionary<NSNumber*,OLAXElement*> *nodes;
@end
@implementation OLAXTree
@end

@interface OLAXElement : NSAccessibilityElement
@property(weak) OLAXTree *owner;
@property uint64_t identifier;
@property BOOL canPress;
@end
@implementation OLAXElement
- (BOOL)invoke:(int32_t)action {
    OLAXTree *tree=self.owner;
    if (!NSThread.isMainThread || !tree.view || !tree.handler || !self.accessibilityEnabled ||
        !self.canPress || tree.nodes[@(self.identifier)]!=self) return NO;
    tree.send(tree.handler,self.identifier,action);
    return YES;
}
- (BOOL)accessibilityPerformPress {return [self invoke:0];}
- (BOOL)accessibilityPerformIncrement {return [self invoke:1];}
- (BOOL)accessibilityPerformDecrement {return [self invoke:-1];}
@end

void *ol_ax_create(void *handle,const void *handler,OLAction send){
    if(!NSThread.isMainThread || !handle) return NULL;
    OLAXTree *tree=[OLAXTree new];
    tree.view=(__bridge NSView*)handle;
    tree.handler=handler;
    tree.send=send;
    tree.view.accessibilityRole=NSAccessibilityGroupRole;
    tree.view.accessibilityElement=YES;
    return (void*)CFBridgingRetain(tree);
}
void ol_ax_release(void *handle) {
    OLAXTree *tree=CFBridgingRelease(handle);
    tree.handler=NULL;
    tree.view.accessibilityChildren=nil;
    tree.nodes=nil;
}
void ol_ax_present(void *handle,const OLControl *items,size_t count){
    @autoreleasepool {
        OLAXTree *tree=(__bridge OLAXTree*)handle;
        NSView *view=tree.view;
        if(!view.window || !NSThread.isMainThread) return;
        NSArray *roles=@[NSAccessibilityGroupRole,NSAccessibilityButtonRole,NSAccessibilityCheckBoxRole,
            NSAccessibilityTextFieldRole,NSAccessibilityTextFieldRole,NSAccessibilityComboBoxRole,
            NSAccessibilityStaticTextRole,NSAccessibilityStaticTextRole,NSAccessibilityProgressIndicatorRole,
            NSAccessibilityImageRole,NSAccessibilitySliderRole,NSAccessibilityDisclosureTriangleRole];
        NSMutableArray *children=[NSMutableArray arrayWithCapacity:count];
        NSMutableDictionary *byID=[NSMutableDictionary dictionaryWithCapacity:count];
        OLAXElement *focus=nil;
        NSMutableArray<NSString*> *announcements=[NSMutableArray array];
        for(size_t i=0;i<count;i++){
            const OLControl *item=items+i;
            if(item->role>=roles.count)continue;
            NSNumber *key=@(item->identifier);
            OLAXElement *node=tree.nodes[key] ?: [OLAXElement new];
            NSString *title=@(item->label);
            NSString *value=item->value ? @(item->value) : nil;
            if(item->role==7 && title.length && ![node.accessibilityLabel isEqual:title]) [announcements addObject:title];
            if(item->focused && !node.accessibilityFocused)focus=node;
            node.identifier=item->identifier;
            node.owner=tree;
            node.canPress=(item->role>=1 && item->role<=5) || item->role>=10;
            node.accessibilityParent=view;
            node.accessibilityElement=YES;
            node.accessibilityRole=roles[item->role];
            node.accessibilitySubrole=item->role==4 ? NSAccessibilitySecureTextFieldSubrole : nil;
            node.accessibilityLabel=title;
            node.accessibilityEnabled=item->enabled;
            node.accessibilityFocused=item->focused;
            node.accessibilityExpanded=item->expanded;
            node.accessibilityValue=item->role==2 ? @(item->checked) : value;
            node.accessibilityValueDescription=value;
            CGFloat y=view.flipped ? item->frame[1] : NSHeight(view.bounds)-item->frame[1]-item->frame[3];
            NSRect local=NSMakeRect(item->frame[0],y,item->frame[2],item->frame[3]);
            node.accessibilityFrame=[view.window convertRectToScreen:[view convertRect:local toView:nil]];
            byID[key]=node;
            [children addObject:node];
        }
        BOOL changed=![view.accessibilityChildren isEqual:children];
        tree.nodes=byID;
        if(changed){
            view.accessibilityChildren=children;
            NSAccessibilityPostNotification(view,NSAccessibilityLayoutChangedNotification);
        }
        if(focus) NSAccessibilityPostNotification(focus,NSAccessibilityFocusedUIElementChangedNotification);
        for(NSString *message in announcements){
            NSAccessibilityPostNotificationWithUserInfo(view,NSAccessibilityAnnouncementRequestedNotification,@{
                NSAccessibilityAnnouncementKey:message, NSAccessibilityPriorityKey:@(NSAccessibilityPriorityMedium)
            });
        }
    }
}
