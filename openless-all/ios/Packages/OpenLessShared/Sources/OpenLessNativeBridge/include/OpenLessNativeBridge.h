#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

/// UIKit declares UITextDocumentProxy.documentIdentifier nonnull, but a detached
/// remote keyboard proxy can return nil at runtime. Keep the ObjC boundary nullable
/// so Swift never triggers a forced UUID bridge trap.
FOUNDATION_EXPORT NSUUID * _Nullable OLReadDocumentIdentifier(id _Nullable proxy);

/// The telemetry payload consists of aligned 64-bit words following an aligned sequence word.
/// Only use these functions for shared accesses. Snapshots are private byte buffers.
FOUNDATION_EXPORT bool OLReadVoicePayload(const void *sequence, void *snapshot, size_t byteCount);
FOUNDATION_EXPORT void OLWriteVoicePayload(void *sequence, const void *snapshot, size_t byteCount);

NS_ASSUME_NONNULL_END
