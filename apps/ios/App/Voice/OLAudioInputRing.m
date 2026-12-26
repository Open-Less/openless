#import "OLAudioInputRing.h"
#include <stdatomic.h>

enum { RingFrames = 65536, BatchFrames = 1024 };

@implementation OLAudioInputRing {
    AVAudioFormat *_format;
    char *_samples;
    size_t _bytesPerFrame;
    UInt32 _planes;
    _Atomic uint64_t _writeFrame;
    _Atomic uint64_t _readFrame;
    _Atomic bool _overflowed;
}

- (instancetype)initWithFormat:(AVAudioFormat *)format {
    self = [super init];
    if (!self) { return nil; }
    _bytesPerFrame = format.streamDescription->mBytesPerFrame;
    _planes = format.isInterleaved ? 1 : format.channelCount;
    if (!_bytesPerFrame || !_planes) { return nil; }
    _samples = calloc(RingFrames * _planes, _bytesPerFrame);
    if (!_samples) { return nil; }
    _format = format;
    return self;
}

- (void)dealloc {
    free(_samples);
}

- (AVAudioSinkNode *)makeSinkNode {
    // The sink retains this ring for the lifetime of the graph connection.
    return [[AVAudioSinkNode alloc] initWithReceiverBlock:^OSStatus(
        const AudioTimeStamp *timestamp, AVAudioFrameCount count, const AudioBufferList *input) {
        if (!count) { return noErr; }
        uint64_t write = atomic_load_explicit(&self->_writeFrame, memory_order_relaxed);
        uint64_t read = atomic_load_explicit(&self->_readFrame, memory_order_acquire);
        if (input->mNumberBuffers != self->_planes || count > RingFrames - (write - read)) {
            atomic_store_explicit(&self->_overflowed, true, memory_order_relaxed);
            return noErr;
        }
        size_t index = write % RingFrames;
        size_t firstBytes = MIN(count, RingFrames - index) * self->_bytesPerFrame;
        size_t remainingBytes = count * self->_bytesPerFrame - firstBytes;
        for (UInt32 plane = 0; plane < self->_planes; ++plane) {
            char *destination = self->_samples + plane * RingFrames * self->_bytesPerFrame;
            const char *source = input->mBuffers[plane].mData;
            memcpy(destination + index * self->_bytesPerFrame, source, firstBytes);
            memcpy(destination, source + firstBytes, remainingBytes);
        }
        atomic_store_explicit(&self->_writeFrame, write + count, memory_order_release);
        return noErr;
    }];
}

- (BOOL)overflowed {
    return atomic_load_explicit(&_overflowed, memory_order_relaxed);
}

- (AVAudioPCMBuffer *)takeAvailableFrames {
    uint64_t read = atomic_load_explicit(&_readFrame, memory_order_relaxed);
    uint64_t write = atomic_load_explicit(&_writeFrame, memory_order_acquire);
    AVAudioFrameCount count = (AVAudioFrameCount)MIN(write - read, BatchFrames);
    if (!count) { return nil; }
    AVAudioPCMBuffer *buffer = [[AVAudioPCMBuffer alloc] initWithPCMFormat:_format frameCapacity:count];
    if (!buffer) { return nil; }
    buffer.frameLength = count;
    size_t index = read % RingFrames;
    size_t firstBytes = MIN(count, RingFrames - index) * _bytesPerFrame;
    size_t remainingBytes = count * _bytesPerFrame - firstBytes;
    AudioBufferList *output = buffer.mutableAudioBufferList;
    for (UInt32 plane = 0; plane < _planes; ++plane) {
        const char *source = _samples + plane * RingFrames * _bytesPerFrame;
        char *destination = output->mBuffers[plane].mData;
        memcpy(destination, source + index * _bytesPerFrame, firstBytes);
        memcpy(destination + firstBytes, source, remainingBytes);
    }
    atomic_store_explicit(&_readFrame, read + count, memory_order_release);
    return buffer;
}
@end
