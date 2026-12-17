// Host-only probe: verifies the actual plugin reads the packaged Wanxiang database.
#include "octagram.h"
#include <jni.h>
#include <rime_api.h>
#include <rime/config.h>
#include <limits>
extern "C" JNIEXPORT void JNICALL Java_com_openless_app_OpenLessRime_nativeShutdown(JNIEnv*, jclass) {
    rime_get_api()->finalize();
}
extern "C" double openless_rime_test_grammar_score(const char* context, const char* word) {
    rime::Config config;
    config.SetString("grammar/language", "wanxiang-lts-zh-hans");
    rime::OctagramComponent component;
    std::unique_ptr<rime::Octagram> grammar(component.Create(&config));
    return grammar ? grammar->Query(context, word, false)
                   : std::numeric_limits<double>::quiet_NaN();
}
