#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

/// Walks the `UIResponder` chain starting at `responder` to locate a responder
/// implementing `openURL:options:completionHandler:` and invokes it via a
/// standard Clang-compiled Objective-C message send (PAC-safe on ARM64e).
/// Always invokes `completion` at most once on the main queue.
FOUNDATION_EXPORT void OLOpenURLViaResponderChain(
    UIResponder *responder,
    NSURL *url,
    void (^ _Nullable completion)(BOOL accepted));

NS_ASSUME_NONNULL_END
