#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

@interface OLHostApplicationReturnTarget : NSObject
@property(nonatomic, readonly, copy) NSString *bundleIdentifier;
- (instancetype)init NS_UNAVAILABLE;
+ (instancetype)new NS_UNAVAILABLE;
@end

FOUNDATION_EXPORT OLHostApplicationReturnTarget * _Nullable
OLHostApplicationCaptureReturnTarget(NSString * _Nullable expectedBundleID);

FOUNDATION_EXPORT BOOL OLHostApplicationReturn(OLHostApplicationReturnTarget *target);

NS_ASSUME_NONNULL_END
