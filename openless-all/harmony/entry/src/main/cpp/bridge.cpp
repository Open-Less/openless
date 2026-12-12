#include <napi/native_api.h>
#include <string>
#include <vector>
#include <memory>
#include <cstdint>
#include "rime_engine.h"
extern "C" char* openless_init(const char*, const char*);
extern "C" char* openless_invoke(const char*, const char*);
extern "C" void openless_free(char*);
extern "C" char* openless_feed_pcm(const char*, const uint8_t*, size_t);
static bool Read(napi_env env, napi_value value, std::string& out) {
    size_t n = 0;
    if (napi_get_value_string_utf8(env, value, nullptr, 0, &n) != napi_ok) return false;
    std::vector<char> buf(n + 1);
    if (napi_get_value_string_utf8(env, value, buf.data(), buf.size(), &n) != napi_ok) return false;
    out.assign(buf.data(), n); return true;
}
static napi_value Call(napi_env env, napi_callback_info info, bool init) {
    size_t argc = 2; napi_value args[2];
    std::string first, second;
    if (napi_get_cb_info(env, info, &argc, args, nullptr, nullptr) != napi_ok || argc != 2 || !Read(env, args[0], first) || !Read(env, args[1], second)) {
        napi_throw_type_error(env, nullptr, "Expected two string arguments"); return nullptr;
    }
    char* response = init ? openless_init(first.c_str(), second.c_str()) : openless_invoke(first.c_str(), second.c_str());
    std::unique_ptr<char, decltype(&openless_free)> owned(response, openless_free);
    napi_value result = nullptr;
    if (!response || napi_create_string_utf8(env, response, NAPI_AUTO_LENGTH, &result) != napi_ok) {
        napi_throw_error(env, nullptr, "native response unavailable"); return nullptr;
    }
    return result;
}
static napi_value InitBackend(napi_env env, napi_callback_info info) { return Call(env, info, true); }
static napi_value Invoke(napi_env env, napi_callback_info info) { return Call(env, info, false); }
static napi_value InvokeAsync(napi_env env, napi_callback_info info);
static napi_value RimeAsync(napi_env env, napi_callback_info info);
static napi_value FeedPcm(napi_env env, napi_callback_info info);
void RegisterImeActors(napi_env env, napi_value exports);
static napi_value Register(napi_env env, napi_value exports) {
    napi_property_descriptor props[] = {
        {"initBackend", nullptr, InitBackend, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"invoke", nullptr, Invoke, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"invokeAsync", nullptr, InvokeAsync, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"rimeAsync", nullptr, RimeAsync, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"feedPcm", nullptr, FeedPcm, nullptr, nullptr, nullptr, napi_default, nullptr}
    };
    napi_define_properties(env, exports, 5, props);
    RegisterImeActors(env, exports);
    return exports;
}
static napi_module module = {1, 0, nullptr, Register, "openless_harmony", nullptr, {0}};
extern "C" __attribute__((constructor)) void RegisterOpenLess() { napi_module_register(&module); }

struct AsyncCall {
    std::string command, args, third;
    bool rime = false;
    bool audio = false;
    std::vector<uint8_t> pcm;
    char* response = nullptr;
    napi_deferred deferred = nullptr;
    napi_async_work work = nullptr;
    ~AsyncCall() {
        if (!response) return;
        if (rime) openless_rime_free(response); else openless_free(response);
    }
};
static void ExecuteAsync(napi_env, void* data) {
    auto call = static_cast<AsyncCall*>(data);
    call->response = call->audio ? openless_feed_pcm(call->command.c_str(), call->pcm.data(), call->pcm.size())
        : call->rime ? openless_rime_request(call->command.c_str(), call->args.c_str(), call->third.c_str())
        : openless_invoke(call->command.c_str(), call->args.c_str());
}
static void Reject(napi_env env, napi_deferred deferred) {
    napi_value reason = nullptr, message = nullptr;
    bool pending = false;
    if (napi_is_exception_pending(env, &pending) == napi_ok && pending) {
        napi_get_and_clear_last_exception(env, &reason);
    } else if (napi_create_string_utf8(env, "native async command failed", NAPI_AUTO_LENGTH, &message) == napi_ok) {
        napi_create_error(env, nullptr, message, &reason);
    }
    if (!reason) napi_get_undefined(env, &reason);
    napi_reject_deferred(env, deferred, reason);
}
static void CompleteAsync(napi_env env, napi_status status, void* data) {
    std::unique_ptr<AsyncCall> call(static_cast<AsyncCall*>(data));
    napi_value value = nullptr;
    if (status != napi_ok || !call->response ||
        napi_create_string_utf8(env, call->response, NAPI_AUTO_LENGTH, &value) != napi_ok) {
        Reject(env, call->deferred);
    } else {
        napi_resolve_deferred(env, call->deferred, value);
    }
    napi_delete_async_work(env, call->work);
}
static napi_value Submit(napi_env env, std::unique_ptr<AsyncCall> call, const char* label) {
    napi_value promise = nullptr, name = nullptr;
    if (napi_create_promise(env, &call->deferred, &promise) != napi_ok) {
        napi_throw_error(env, nullptr, "native promise creation failed"); return nullptr;
    }
    if (napi_create_string_utf8(env, label, NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_async_work(env, nullptr, name, ExecuteAsync, CompleteAsync, call.get(), &call->work) != napi_ok) {
        Reject(env, call->deferred);
    } else if (napi_queue_async_work(env, call->work) != napi_ok) {
        napi_delete_async_work(env, call->work);
        Reject(env, call->deferred);
    } else {
        call.release(); // CompleteAsync owns the response, PCM and work from here.
    }
    return promise;
}
static napi_value InvokeAsync(napi_env env, napi_callback_info info) {
    size_t argc = 2; napi_value args[2];
    auto call = std::make_unique<AsyncCall>();
    if (napi_get_cb_info(env, info, &argc, args, nullptr, nullptr) != napi_ok || argc != 2 ||
        !Read(env, args[0], call->command) || !Read(env, args[1], call->args)) {
        napi_throw_type_error(env, nullptr, "Expected two string arguments"); return nullptr;
    }
    return Submit(env, std::move(call), "OpenLessCommand");
}
static napi_value RimeAsync(napi_env env, napi_callback_info info) {
    size_t argc = 3; napi_value args[3];
    auto call = std::make_unique<AsyncCall>(); call->rime = true;
    if (napi_get_cb_info(env, info, &argc, args, nullptr, nullptr) != napi_ok || argc != 3 ||
        !Read(env, args[0], call->command) || !Read(env, args[1], call->args) || !Read(env, args[2], call->third)) {
        napi_throw_type_error(env, nullptr, "Expected three string arguments"); return nullptr;
    }
    return Submit(env, std::move(call), "OpenLessRime");
}
static napi_value FeedPcm(napi_env env, napi_callback_info info) {
    size_t argc = 2; napi_value args[2]; void* bytes = nullptr; size_t length = 0;
    auto call = std::make_unique<AsyncCall>(); call->audio = true;
    if (napi_get_cb_info(env, info, &argc, args, nullptr, nullptr) != napi_ok || argc != 2 || !Read(env, args[0], call->command) ||
        napi_get_arraybuffer_info(env, args[1], &bytes, &length) != napi_ok || !bytes ||
        !length || length > 32768 || length % 2) {
        napi_throw_type_error(env, nullptr, "Expected session and PCM16 ArrayBuffer"); return nullptr;
    }
    auto first = static_cast<uint8_t*>(bytes);
    call->pcm.assign(first, first + length);
    return Submit(env, std::move(call), "OpenLessPcm");
}
