#import "OLKeyboardURLOpener.h"

#if !OPENLESS_APPSTORE
@protocol OLURLOpeningResponder <NSObject>
@optional
- (void)openURL:(NSURL *)url
        options:(NSDictionary<NSString *, id> *)options
    completionHandler:(void (^ _Nullable)(BOOL success))completion;
@end
#endif

static void OLDeliverResultOnMain(void (^ _Nullable completion)(BOOL accepted), BOOL accepted) {
  if (!completion) {
    return;
  }
  if ([NSThread isMainThread]) {
    completion(accepted);
  } else {
    dispatch_async(dispatch_get_main_queue(), ^{
      completion(accepted);
    });
  }
}

void OLOpenURLViaResponderChain(
    UIResponder *responder,
    NSURL *url,
    void (^ _Nullable completion)(BOOL accepted)) {
  void (^copiedCompletion)(BOOL accepted) = [completion copy];
#if !OPENLESS_APPSTORE
  if (!responder || !url) {
    OLDeliverResultOnMain(copiedCompletion, NO);
    return;
  }

  Class _Nullable appClass = NSClassFromString(@"UIApplication");
  if (appClass == Nil) {
    OLDeliverResultOnMain(copiedCompletion, NO);
    return;
  }

  SEL selector = @selector(openURL:options:completionHandler:);
  UIResponder * _Nullable current = responder;
  while (current != nil) {
    if ([current isKindOfClass:appClass] && [current respondsToSelector:selector]) {
      id<OLURLOpeningResponder> opener = (id<OLURLOpeningResponder>)current;
      __block BOOL completed = NO;
      void (^finishOnce)(BOOL) = ^(BOOL accepted) {
        void (^deliver)(void) = ^{
          if (completed) {
            return;
          }
          completed = YES;
          if (copiedCompletion) {
            copiedCompletion(accepted);
          }
        };
        if ([NSThread isMainThread]) {
          deliver();
        } else {
          dispatch_async(dispatch_get_main_queue(), deliver);
        }
      };

      dispatch_after(
          dispatch_time(DISPATCH_TIME_NOW, (int64_t)(1.5 * NSEC_PER_SEC)),
          dispatch_get_main_queue(),
          ^{
            finishOnce(NO);
          });

      @try {
        [opener openURL:url
                options:@{}
            completionHandler:^(BOOL success) {
              finishOnce(success);
            }];
        return;
      } @catch (__unused NSException *exception) {
        finishOnce(NO);
        return;
      }
    }
    current = current.nextResponder;
  }
#else
  (void)responder;
  (void)url;
#endif
  OLDeliverResultOnMain(copiedCompletion, NO);
}
