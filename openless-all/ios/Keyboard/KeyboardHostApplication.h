#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN
FOUNDATION_EXPORT NSString * _Nullable
OLKeyboardHostBundleIdentifier(UIInputViewController *controller);
/// Resolves the host bundle ID asynchronously on the main thread (~1s timeout).
FOUNDATION_EXPORT void OLKeyboardResolveHostBundleIdentifier(
    UIInputViewController *controller,
    void (^completion)(NSString * _Nullable bundleIdentifier));
NS_ASSUME_NONNULL_END
