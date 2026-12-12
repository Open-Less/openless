// Test-only lifecycle helper. Compile beside the unmodified production engine source;
// never included by the Android/Harmony CMake targets.
#include <rime_api.h>
namespace {
size_t key_count = 0;
decltype(RimeApi::process_key) original_process_key = nullptr;
Bool count_key(RimeSessionId session, int key, int modifiers) {
    ++key_count;
    return original_process_key(session, key, modifiers);
}
}
extern "C" Bool openless_rime_test_select_schema(RimeSessionId session, const char* schema) {
    return rime_get_api()->select_schema(session, schema);
}
extern "C" size_t openless_rime_test_key_count() { return key_count; }
extern "C" void openless_rime_test_count_keys() {
    auto* api = rime_get_api();
    if (!original_process_key) { original_process_key = api->process_key; api->process_key = count_key; }
    key_count = 0;
}
extern "C" void openless_rime_test_shutdown() {
    rime_get_api()->finalize();
}
