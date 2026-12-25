// Isolated async IME actor exports. No inputSession, UI, rime or legacy invoke calls.
#include <napi/native_api.h>
#include <atomic>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

extern "C" char* openless_ime_actor_create(const char*);
extern "C" char* openless_ime_actor_dispatch_json(const char*, const char*);
extern "C" char* openless_ime_actor_destroy(const char*);
extern "C" void openless_free(char*);
extern "C" char* openless_ime_actor_live_call(const char*, const char*, const char*);
extern "C" char* openless_ime_candidate_create(const char*);
extern "C" char* openless_ime_candidate_dispatch_json(const char*, const char*);
extern "C" char* openless_ime_candidate_destroy(const char*);

namespace {
constexpr size_t FRAME_LIMIT = 16 * 1024 * 1024;
std::atomic<unsigned> pending{0};
std::atomic<unsigned> pending_destroy{0}; // preview + live registries, at most 16 each
enum class Operation { Create, Dispatch, Destroy, Live, CandidateCreate, CandidateDispatch, CandidateDestroy };
struct Call {
    Operation operation;
    std::atomic<unsigned>* budget = nullptr;
    std::string first, second, third;
    char* response = nullptr;
    napi_deferred deferred = nullptr;
    napi_async_work work = nullptr;
    ~Call() { if (response) openless_free(response); if (budget) --(*budget); }
};
// Full-name whitelist for speech Live operations (Rust ime_sixteen::runtime::call).
// Speech handles are 36-byte UUIDs; non-speech ops keep the 16/20 budgets below.
bool IsSpeechLiveOperation(const std::string& op) {
    return op == "speech_create" || op == "speech_destroy" || op == "speech_stop" ||
        op == "speech_event" || op == "speech_bind" || op == "speech_final" ||
        op == "speech_claim" || op == "speech_result" || op == "speech_partial" ||
        op == "speech_nbest_choose" || op == "speech_nbest_finish" || op == "speech_revoke" ||
        op == "speech_lease_acquire" || op == "speech_lease_plan" || op == "speech_lease_ack" ||
        op == "speech_poll";
}
bool ReadBounded(napi_env env, napi_value value, size_t limit, std::string& out) {
    size_t size = 0;
    if (napi_get_value_string_utf8(env, value, nullptr, 0, &size) != napi_ok || size > limit) return false;
    std::vector<char> bytes(size + 1);
    size_t copied = 0;
    if (napi_get_value_string_utf8(env, value, bytes.data(), bytes.size(), &copied) != napi_ok || copied != size) return false;
    // C ABI cannot preserve embedded NUL; never silently truncate a frame/config/handle.
    if (std::memchr(bytes.data(), '\0', size) != nullptr) return false;
    out.assign(bytes.data(), size);
    return true;
}
void Execute(napi_env, void* data) {
    auto call = static_cast<Call*>(data);
    switch (call->operation) {
        case Operation::Create: call->response = openless_ime_actor_create(call->first.c_str()); break;
        case Operation::Dispatch: call->response = openless_ime_actor_dispatch_json(call->first.c_str(), call->second.c_str()); break;
        case Operation::Destroy: call->response = openless_ime_actor_destroy(call->first.c_str()); break;
        case Operation::Live: call->response = openless_ime_actor_live_call(call->first.c_str(), call->second.c_str(), call->third.c_str()); break;
        case Operation::CandidateCreate: call->response = openless_ime_candidate_create(call->first.c_str()); break;
        case Operation::CandidateDispatch: call->response = openless_ime_candidate_dispatch_json(call->first.c_str(), call->second.c_str()); break;
        case Operation::CandidateDestroy: call->response = openless_ime_candidate_destroy(call->first.c_str()); break;
    }
}
void Reject(napi_env env, napi_deferred deferred) {
    napi_value error = nullptr;
    napi_create_string_utf8(env, "ime_actor_native_failed", NAPI_AUTO_LENGTH, &error);
    napi_reject_deferred(env, deferred, error);
}
void Complete(napi_env env, napi_status status, void* data) {
    std::unique_ptr<Call> call(static_cast<Call*>(data));
    napi_value result = nullptr;
    if (status == napi_ok && call->response &&
        napi_create_string_utf8(env, call->response, NAPI_AUTO_LENGTH, &result) == napi_ok) {
        napi_resolve_deferred(env, call->deferred, result);
    } else Reject(env, call->deferred);
    napi_delete_async_work(env, call->work);
    // RAII frees Rust response exactly once, including completion errors.
}
napi_value Start(napi_env env, napi_callback_info info, Operation operation) {
    size_t argc = 3; napi_value args[3] = {};
    const bool create = operation == Operation::Create || operation == Operation::CandidateCreate;
    const bool dispatch = operation == Operation::Dispatch || operation == Operation::CandidateDispatch;
    const bool destroy = operation == Operation::Destroy || operation == Operation::CandidateDestroy;
    const bool live = operation == Operation::Live;
    if (napi_get_cb_info(env, info, &argc, args, nullptr, nullptr) != napi_ok ||
        argc != (live ? 3u : dispatch ? 2u : 1u)) {
        napi_throw_type_error(env, nullptr, "ime_actor_argument_count"); return nullptr;
    }
    std::string liveOperation;
    bool speechLive = false;
    if (live) {
        // Only ReadBounded on live args[0]: speech ops are admitted by full-name
        // whitelist (up to 20B) so speech_lease_acquire and longer names pass.
        if (!ReadBounded(env,args[0],20,liveOperation)) { napi_throw_type_error(env,nullptr,"ime_actor_argument_invalid"); return nullptr; }
        speechLive = IsSpeechLiveOperation(liveOperation);
        if (!speechLive && liveOperation.size() > 16) { napi_throw_type_error(env,nullptr,"ime_actor_argument_invalid"); return nullptr; }
    }
    const bool cleanup = destroy || (live && liveOperation == "destroy");
    auto& budget = cleanup ? pending_destroy : pending;
    const unsigned limit = cleanup ? 32 : 64;
    if (budget.fetch_add(1) >= limit) {
        --budget; napi_throw_type_error(env, nullptr, "ime_actor_queue_limit"); return nullptr;
    }
    std::unique_ptr<Call> call(new Call());
    call->budget = &budget;
    call->operation = operation;
    // Live args[0] was already read once into liveOperation above and validated;
    // assign it directly instead of re-reading. Non-live ops read args[0] here.
    if ((!live && !ReadBounded(env, args[0], create ? (operation == Operation::CandidateCreate ? 4096 : 256) : 20, call->first)) ||
        (dispatch && !ReadBounded(env, args[1], FRAME_LIMIT, call->second)) ||
        (live && (!ReadBounded(env,args[1],speechLive ? 36 : 20,call->second) || !ReadBounded(env,args[2],liveOperation == "create" ? 256 : FRAME_LIMIT,call->third)))) {
        napi_throw_type_error(env, nullptr, "ime_actor_argument_invalid"); return nullptr;
    }
    if (live) call->first = liveOperation;
    napi_value promise = nullptr, name = nullptr;
    if (napi_create_promise(env, &call->deferred, &promise) != napi_ok) return nullptr;
    if (napi_create_string_utf8(env, "OpenLessImeActor", NAPI_AUTO_LENGTH, &name) != napi_ok ||
        napi_create_async_work(env, nullptr, name, Execute, Complete, call.get(), &call->work) != napi_ok) {
        Reject(env, call->deferred); return promise;
    }
    if (napi_queue_async_work(env, call->work) != napi_ok) {
        napi_delete_async_work(env, call->work); Reject(env, call->deferred); return promise;
    }
    call.release(); // worker owns Call until Complete
    return promise;
}
napi_value Create(napi_env env, napi_callback_info info) { return Start(env, info, Operation::Create); }
napi_value Dispatch(napi_env env, napi_callback_info info) { return Start(env, info, Operation::Dispatch); }
napi_value Destroy(napi_env env, napi_callback_info info) { return Start(env, info, Operation::Destroy); }
napi_value Live(napi_env env, napi_callback_info info) { return Start(env, info, Operation::Live); }
napi_value CandidateCreate(napi_env env, napi_callback_info info) { return Start(env, info, Operation::CandidateCreate); }
napi_value CandidateDispatch(napi_env env, napi_callback_info info) { return Start(env, info, Operation::CandidateDispatch); }
napi_value CandidateDestroy(napi_env env, napi_callback_info info) { return Start(env, info, Operation::CandidateDestroy); }
} // namespace

void RegisterImeActors(napi_env env, napi_value exports) {
    napi_property_descriptor props[] = {
        {"imeActorCreate", nullptr, Create, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"imeActorDispatchJson", nullptr, Dispatch, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"imeActorDestroy", nullptr, Destroy, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"imeActorLiveCall", nullptr, Live, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"imeCandidateCreate", nullptr, CandidateCreate, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"imeCandidateDispatchJson", nullptr, CandidateDispatch, nullptr, nullptr, nullptr, napi_default, nullptr},
        {"imeCandidateDestroy", nullptr, CandidateDestroy, nullptr, nullptr, nullptr, napi_default, nullptr}
    };
    napi_define_properties(env, exports, 7, props);
}
