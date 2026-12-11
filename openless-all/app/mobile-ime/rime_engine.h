#pragma once
#include <cstddef>
#include <cstdint>
using OpenlessRimeAcquire = const void* (*)(uint64_t, size_t, void (*)(uint64_t));
using OpenlessRimeRelease = void (*)(const void*);
using OpenlessRimeIdentity = void (*)(const char*);
extern "C" void openless_rime_bind_identity(OpenlessRimeIdentity);
// Bind once to the SAME Rust host used for memory_signal. Callbacks remain valid for process life.
extern "C" void openless_rime_bind_resources(OpenlessRimeAcquire, OpenlessRimeRelease);
// Returned UTF-8 JSON is owned by the caller and freed with openless_rime_free.
extern "C" char* openless_rime_request(const char* operation, const char* session, const char* argument);
extern "C" void openless_rime_free(char* response);
