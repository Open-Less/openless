#import <AVFoundation/AVFoundation.h>

NS_ASSUME_NONNULL_BEGIN

/// Single-producer audio ring. The render callback only copies into preallocated memory.
@interface OLAudioInputRing : NSObject
- (nullable instancetype)initWithFormat:(AVAudioFormat *)format;
- (AVAudioSinkNode *)makeSinkNode;
- (nullable AVAudioPCMBuffer *)takeAvailableFrames;
@property (nonatomic, readonly) BOOL overflowed;
@end

NS_ASSUME_NONNULL_END
