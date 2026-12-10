#include <jni.h>
#include "rime_engine.h"
#include <cstring>
#include <limits>
#include <memory>
#include <string>

namespace {
struct RimeResponseDeleter {
    void operator()(char* ptr) const noexcept { openless_rime_free(ptr); }
};

struct LocalFrameGuard {
    JNIEnv* env;
    bool active;
    LocalFrameGuard(JNIEnv* e, jint capacity) : env(e), active(e && e->PushLocalFrame(capacity) == JNI_OK) {}
    ~LocalFrameGuard() {
        if (active) env->PopLocalFrame(nullptr);
    }
    jobject popWithResult(jobject result) {
        if (!active) return result;
        active = false;
        return env->PopLocalFrame(result);
    }
};

std::string readUtf8(JNIEnv* env, jstring value) {
    if (!env || !value) return {};
    LocalFrameGuard frame(env, 8);
    if (!frame.active) return {};
    jclass stringClass = env->FindClass("java/lang/String");
    if (!stringClass || env->ExceptionCheck()) {
        env->ExceptionClear();
        return {};
    }
    jmethodID getBytes = env->GetMethodID(stringClass, "getBytes", "(Ljava/lang/String;)[B");
    jstring charset = env->NewStringUTF("UTF-8");
    if (!getBytes || !charset || env->ExceptionCheck()) {
        env->ExceptionClear();
        return {};
    }
    auto bytes = static_cast<jbyteArray>(env->CallObjectMethod(value, getBytes, charset));
    if (!bytes || env->ExceptionCheck()) {
        env->ExceptionClear();
        return {};
    }
    jsize len = env->GetArrayLength(bytes);
    if (len <= 0) return {};
    std::string result(static_cast<size_t>(len), '\0');
    env->GetByteArrayRegion(bytes, 0, len, reinterpret_cast<jbyte*>(result.data()));
    if (env->ExceptionCheck()) {
        env->ExceptionClear();
        return {};
    }
    return result;
}
}  // namespace

extern "C" JNIEXPORT jstring JNICALL Java_com_openless_app_OpenLessRime_nativeRequest(
    JNIEnv* env, jobject, jstring operation, jstring session, jstring argument) {
    if (!env) return nullptr;
    try {
        auto op = readUtf8(env, operation);
        auto id = readUtf8(env, session);
        auto arg = readUtf8(env, argument);
        if (env->ExceptionCheck()) {
            env->ExceptionClear();
            return nullptr;
        }
        std::unique_ptr<char, RimeResponseDeleter> response(
            openless_rime_request(op.c_str(), id.c_str(), arg.c_str()));
        if (!response) return nullptr;
        const size_t rawLen = std::strlen(response.get());
        if (rawLen > static_cast<size_t>(std::numeric_limits<jsize>::max())) {
            return nullptr;
        }
        const jsize len = static_cast<jsize>(rawLen);

        LocalFrameGuard frame(env, 8);
        if (!frame.active) return nullptr;

        jbyteArray bytes = env->NewByteArray(len);
        if (!bytes || env->ExceptionCheck()) {
            env->ExceptionClear();
            return nullptr;
        }
        if (len > 0) {
            env->SetByteArrayRegion(bytes, 0, len, reinterpret_cast<const jbyte*>(response.get()));
            if (env->ExceptionCheck()) {
                env->ExceptionClear();
                return nullptr;
            }
        }
        jclass stringClass = env->FindClass("java/lang/String");
        if (!stringClass || env->ExceptionCheck()) {
            env->ExceptionClear();
            return nullptr;
        }
        jmethodID ctor = env->GetMethodID(stringClass, "<init>", "([BLjava/lang/String;)V");
        jstring charset = env->NewStringUTF("UTF-8");
        if (!ctor || !charset || env->ExceptionCheck()) {
            env->ExceptionClear();
            return nullptr;
        }
        jobject result = env->NewObject(stringClass, ctor, bytes, charset);
        if (!result || env->ExceptionCheck()) {
            env->ExceptionClear();
            return nullptr;
        }
        return static_cast<jstring>(frame.popWithResult(result));
    } catch (...) {
        if (env->ExceptionCheck()) env->ExceptionClear();
        return nullptr;
    }
}
