// Test-only lifecycle helper. Compile beside the unmodified production engine source;
// never included by the Android/Harmony CMake targets.
#include <rime_api.h>
extern "C" void openless_rime_test_shutdown() {
    rime_get_api()->finalize();
}
