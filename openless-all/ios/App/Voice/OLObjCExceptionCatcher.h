#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

/// Executes an Objective-C block inside `@try/@catch` so AVFoundation exceptions
/// (such as `installTap` or `AVAudioEngine.start` format mismatches) return an `NSError`
/// instead of aborting the Swift process with `SIGABRT`.
BOOL OLCatchObjCException(void (NS_NOESCAPE ^block)(void), NSError * _Nullable * _Nullable error);

/// Captures iOS's built-in system back-navigation action (`UISystemNavigationAction`)
/// when the app was foregrounded via a deep link, without consuming it early.
@interface OLSystemNavigationBackAction : NSObject
@property(nonatomic, readonly, copy, nullable) NSString *bundleIdentifier;
+ (nullable instancetype)captureExpectedBundleID:(nullable NSString *)expectedBundleID;
- (BOOL)performReturn;
@end

NS_ASSUME_NONNULL_END
