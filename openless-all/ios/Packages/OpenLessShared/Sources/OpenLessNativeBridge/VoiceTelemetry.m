#import "OpenLessNativeBridge.h"
#include <stdatomic.h>
#include <string.h>

_Static_assert(ATOMIC_LONG_LOCK_FREE == 2 && ATOMIC_LLONG_LOCK_FREE == 2,
               "Shared voice telemetry requires lock-free 64-bit atomics");
_Static_assert(sizeof(_Atomic uint64_t) == sizeof(uint64_t), "Unexpected telemetry word size");

bool OLReadVoicePayload(const void *sequence, void *snapshot, size_t byteCount) {
    const _Atomic uint64_t *words = sequence;
    unsigned char *destination = snapshot;
    uint64_t before = atomic_load_explicit(words, memory_order_acquire);
    if (before & 1) return false;

    for (size_t index = 0; index < byteCount / sizeof(uint64_t); index++) {
        uint64_t value = atomic_load_explicit(words + 1 + index, memory_order_relaxed);
        memcpy(destination + index * sizeof(value), &value, sizeof(value));
    }

    // If any load observed the next writer's data, synchronize with its release fence
    // so the final sequence load also observes its odd sequence or a later value.
    atomic_thread_fence(memory_order_acquire);
    return before == atomic_load_explicit(words, memory_order_relaxed);
}

void OLWriteVoicePayload(void *sequence, const void *snapshot, size_t byteCount) {
    _Atomic uint64_t *words = sequence;
    const unsigned char *source = snapshot;
    uint64_t before = atomic_load_explicit(words, memory_order_relaxed);
    uint64_t writing = (before + 1) | 1;
    atomic_store_explicit(words, writing, memory_order_relaxed);
    atomic_thread_fence(memory_order_release);

    for (size_t index = 0; index < byteCount / sizeof(uint64_t); index++) {
        uint64_t value;
        memcpy(&value, source + index * sizeof(value), sizeof(value));
        atomic_store_explicit(words + 1 + index, value, memory_order_relaxed);
    }

    atomic_store_explicit(words, writing + 1, memory_order_release);
}
