#import "OLObjCExceptionCatcher.h"
#import <UIKit/UIKit.h>
#import <objc/message.h>
#import <objc/runtime.h>

BOOL OLCatchObjCException(void (NS_NOESCAPE ^block)(void), NSError * _Nullable * _Nullable error) {
  @try {
    block();
    return YES;
  } @catch (NSException *exception) {
    if (error) {
      NSString *reason = exception.reason.length > 0 ? exception.reason : exception.name;
      *error = [NSError errorWithDomain:@"app.openless.ios.objc"
                                   code:-1
                               userInfo:@{NSLocalizedDescriptionKey: reason ?: @"Objective-C exception"}];
    }
    return NO;
  }
}

static BOOL OLSelectorSignatureMatches(id object, SEL selector, const char *retType, const char * _Nullable argType) {
  if (!object) return NO;
  Method method = class_getInstanceMethod(object_getClass(object), selector);
  if (!method) return NO;
  NSMethodSignature *sig = [NSMethodSignature signatureWithObjCTypes:method_getTypeEncoding(method)];
  if (!sig) return NO;
  NSUInteger expectedArgs = argType ? 3 : 2;
  if (sig.numberOfArguments != expectedArgs) return NO;
  if (strcmp(sig.methodReturnType, retType) != 0) return NO;
  if (argType && strcmp([sig getArgumentTypeAtIndex:2], argType) != 0) return NO;
  return YES;
}

@interface OLSystemNavigationBackAction ()
@property(nonatomic, strong) id navigationAction;
@property(nonatomic) NSUInteger destination;
@property(nonatomic, copy, nullable) NSString *bundleIdentifier;
@property(nonatomic) BOOL executed;
@end

@implementation OLSystemNavigationBackAction

+ (nullable instancetype)captureExpectedBundleID:(nullable NSString *)expectedBundleID {
  if (!NSThread.isMainThread) return nil;
  @try {
    UIApplication *app = UIApplication.sharedApplication;
    SEL navSel = NSSelectorFromString(@"_systemNavigationAction");
    if (!OLSelectorSignatureMatches(app, navSel, @encode(id), NULL)) return nil;
    id action = ((id (*)(id, SEL))objc_msgSend)(app, navSel);
    Class actionClass = NSClassFromString(@"UISystemNavigationAction");
    SEL destsSel = NSSelectorFromString(@"destinations");
    SEL bundleSel = NSSelectorFromString(@"bundleIdForDestination:");
    SEL respSel = NSSelectorFromString(@"sendResponseForDestination:");
    if (!actionClass || ![action isKindOfClass:actionClass]
        || !OLSelectorSignatureMatches(action, destsSel, @encode(id), NULL)
        || !OLSelectorSignatureMatches(action, bundleSel, @encode(id), @encode(NSUInteger))
        || !OLSelectorSignatureMatches(action, respSel, @encode(BOOL), @encode(NSUInteger))) {
      return nil;
    }
    id destinations = ((id (*)(id, SEL))objc_msgSend)(action, destsSel);
    if (![destinations isKindOfClass:NSArray.class]) return nil;
    NSArray *destArray = (NSArray *)destinations;
    if (!expectedBundleID && destArray.count != 1) return nil;
    for (id item in destArray) {
      if (![item isKindOfClass:NSNumber.class]) continue;
      NSUInteger dest = [(NSNumber *)item unsignedIntegerValue];
      id bundle = ((id (*)(id, SEL, NSUInteger))objc_msgSend)(action, bundleSel, dest);
      if (![bundle isKindOfClass:NSString.class]) continue;
      NSString *bundleStr = (NSString *)bundle;
      if (expectedBundleID && ![bundleStr isEqualToString:expectedBundleID]) continue;
      OLSystemNavigationBackAction *captured = [[OLSystemNavigationBackAction alloc] init];
      captured.navigationAction = action;
      captured.destination = dest;
      captured.bundleIdentifier = bundleStr;
      return captured;
    }
    return nil;
  } @catch (__unused NSException *exception) {
    return nil;
  }
}

- (BOOL)performReturn {
  if (!NSThread.isMainThread || self.executed || !self.navigationAction) return NO;
  @try {
    SEL respSel = NSSelectorFromString(@"sendResponseForDestination:");
    if (!OLSelectorSignatureMatches(self.navigationAction, respSel, @encode(BOOL), @encode(NSUInteger))) {
      return NO;
    }
    BOOL accepted = ((BOOL (*)(id, SEL, NSUInteger))objc_msgSend)(self.navigationAction, respSel, self.destination);
    if (accepted) {
      self.executed = YES;
    }
    return accepted;
  } @catch (__unused NSException *exception) {
    return NO;
  }
}

@end
