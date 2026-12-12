#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

/// Executes an Objective-C block inside `@try/@catch` so AVFoundation ObjC exceptions
/// (such as `AVAudioNode.installTap` or `AVAudioEngine.start` format mismatches) return
/// a standard `NSError` instead of terminating the process with `SIGABRT`.
BOOL OLCatchObjCException(void (NS_NOESCAPE ^block)(void), NSError * _Nullable * _Nullable error);

NS_ASSUME_NONNULL_END
