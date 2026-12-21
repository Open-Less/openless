#include "text_service.h"

#include <cstring>
#include <new>
#include <utility>

#include "display_attribute.h"
#include "edit_session.h"

extern LONG g_object_count;
extern HINSTANCE g_module;

namespace {

constexpr wchar_t kMessageWindowClassName[] = L"OpenLessImeMessageWindow";
constexpr UINT kRunSubmitMessage = WM_APP + 1;

// Keep UIPI intact. The message window does not opt into WM_COPYDATA from
// lower-integrity senders.
static_assert(openless_tsf::kHResultOk == static_cast<int32_t>(S_OK));
#ifdef TF_S_ASYNC
static_assert(openless_tsf::kHResultTfAsync == static_cast<int32_t>(TF_S_ASYNC));
#endif
static_assert(openless_tsf::kHResultPending == static_cast<int32_t>(E_PENDING));
static_assert(openless_tsf::kHResultNoInterface == static_cast<int32_t>(E_NOINTERFACE));
static_assert(openless_tsf::kHResultAbort == static_cast<int32_t>(E_ABORT));
static_assert(openless_tsf::kHResultFail == static_cast<int32_t>(E_FAIL));
static_assert(openless_tsf::kHResultUnexpected == static_cast<int32_t>(E_UNEXPECTED));
static_assert(openless_tsf::kHResultRpcDisconnected == static_cast<int32_t>(RPC_E_DISCONNECTED));
static_assert(openless_tsf::kHResultCoObjNotConnected ==
              static_cast<int32_t>(CO_E_OBJNOTCONNECTED));
#ifdef TF_E_INVALIDPOS
static_assert(openless_tsf::kHResultTfInvalidPos == static_cast<int32_t>(TF_E_INVALIDPOS));
#endif
#ifdef TF_E_SYNCHRONOUS
static_assert(openless_tsf::kHResultTfSynchronous == static_cast<int32_t>(TF_E_SYNCHRONOUS));
#endif
#ifdef TF_E_DISCONNECTED
static_assert(openless_tsf::kHResultTfDisconnected == static_cast<int32_t>(TF_E_DISCONNECTED));
#endif
static_assert(openless_tsf::kHResultHandle == static_cast<int32_t>(E_HANDLE));
static_assert(openless_tsf::kHResultOutOfMemory == static_cast<int32_t>(E_OUTOFMEMORY));
static_assert(openless_tsf::kHResultInvalidArg == static_cast<int32_t>(E_INVALIDARG));
static_assert(FACILITY_WIN32 == 7);
static_assert(ERROR_OPERATION_ABORTED == 995);
static_assert(ERROR_CANCELLED == 1223);

LRESULT StatusToLResult(uint32_t status) {
  if ((status & 0x80000000u) != 0) {
    return static_cast<LRESULT>(static_cast<HRESULT>(status));
  }
  return static_cast<LRESULT>(status);
}

LRESULT StatusFromHResult(HRESULT hr, bool dispatched) {
  return StatusToLResult(openless_tsf::ClassifyEditStatus(
      OpenLessEditOp::kCommit, static_cast<int32_t>(hr), dispatched, dispatched, dispatched,
      false));
}

bool ReadToken(const COPYDATASTRUCT *copy_data, uint32_t *token) {
  if (copy_data->lpData == nullptr || copy_data->cbData < sizeof(uint32_t)) {
    return false;
  }
  std::memcpy(token, copy_data->lpData, sizeof(uint32_t));
  return *token != 0;
}

bool TargetWindowIsFocused(uint64_t target_window) {
  const HWND target = reinterpret_cast<HWND>(static_cast<uintptr_t>(target_window));
  const DWORD target_thread = GetWindowThreadProcessId(target, nullptr);
  if (target_thread == 0) {
    return false;
  }
  GUITHREADINFO gui_info = {};
  gui_info.cbSize = sizeof(gui_info);
  if (!GetGUIThreadInfo(target_thread, &gui_info)) {
    return false;
  }
  return static_cast<uint64_t>(reinterpret_cast<uintptr_t>(gui_info.hwndFocus)) == target_window;
}

// COM calls can pump the owner's message loop and deactivate the TIP.
} // namespace

OpenLessTextService::OpenLessTextService() { InterlockedIncrement(&g_object_count); }

OpenLessTextService::~OpenLessTextService() {
  Deactivate();
  InterlockedDecrement(&g_object_count);
}

STDMETHODIMP OpenLessTextService::QueryInterface(REFIID iid, void **object) {
  if (object == nullptr) {
    return E_POINTER;
  }
  *object = nullptr;

  if (iid == IID_IUnknown || iid == IID_ITfTextInputProcessor ||
      iid == IID_ITfTextInputProcessorEx) {
    *object = static_cast<ITfTextInputProcessorEx *>(this);
    AddRef();
    return S_OK;
  }
  if (iid == IID_ITfCompositionSink) {
    *object = static_cast<ITfCompositionSink *>(this);
    AddRef();
    return S_OK;
  }
  if (iid == IID_ITfDisplayAttributeProvider) {
    *object = static_cast<ITfDisplayAttributeProvider *>(this);
    AddRef();
    return S_OK;
  }

  return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) OpenLessTextService::AddRef() {
  return static_cast<ULONG>(InterlockedIncrement(&ref_count_));
}

STDMETHODIMP_(ULONG) OpenLessTextService::Release() {
  const ULONG count = static_cast<ULONG>(InterlockedDecrement(&ref_count_));
  if (count == 0) {
    delete this;
  }
  return count;
}

STDMETHODIMP OpenLessTextService::Activate(ITfThreadMgr *thread_mgr, TfClientId client_id) {
  return ActivateEx(thread_mgr, client_id, 0);
}

STDMETHODIMP OpenLessTextService::ActivateEx(ITfThreadMgr *thread_mgr, TfClientId client_id,
                                             DWORD flags) {
  UNREFERENCED_PARAMETER(flags);

  if (thread_mgr == nullptr) {
    return E_INVALIDARG;
  }

  Deactivate();
  try {
    composition_ = std::make_shared<OpenLessCompositionState>();
  } catch (...) {
    return E_OUTOFMEMORY;
  }

  thread_mgr_ = thread_mgr;
  thread_mgr_->AddRef();
  client_id_ = client_id;

  const HRESULT hr = EnsureMessageWindow();
  if (FAILED(hr)) {
    Deactivate();
    return hr;
  }

  return S_OK;
}

// Must stay wait-free: TSF can call this while the host thread is being torn
// down, where blocking on another thread deadlocks the whole host process.
STDMETHODIMP OpenLessTextService::Deactivate() {
  CancelPendingSubmit();
  auto old = std::move(composition_);
  auto *manager = std::exchange(thread_mgr_, nullptr);
  client_id_ = TF_CLIENTID_NULL;
  DestroyMessageWindow();
  // TSF ends the composition. Release only this activation's references.
  if (old) {
    old->Reset();
  }
  if (manager) {
    manager->Release();
  }
  return S_OK;
}

STDMETHODIMP OpenLessTextService::OnCompositionTerminated(TfEditCookie edit_cookie,
                                                          ITfComposition *composition) {
  ScopedRef self(this);
  const auto state = composition_;
  if (state && composition != nullptr && state->composition == composition) {
    const auto revision = state->revision;
    ITfComposition *old_composition = state->composition;
    state->composition = nullptr;
    const bool ending_internally = state->ending_internally;
    state->terminated = true;

    if (state->terminated_range != nullptr) {
      ITfRange *old_range = state->terminated_range;
      state->terminated_range = nullptr;
      old_range->Release();
    }
    state->terminated_text.clear();
    state->terminated_text_captured = false;

    if (!ending_internally) {
      ITfContext *context = state->context;
      if (context != nullptr) {
        context->AddRef();
      }
      // Keep the range and context alive so the final edit can replace the raw
      // partial after TSF terminates the composition externally. Snapshot the
      // text as an ownership check: a later user edit must not be overwritten.
      ITfRange *range = nullptr;
      if (SUCCEEDED(old_composition->GetRange(&range)) && range != nullptr) {
        (void)ClearOpenLessInputDisplayAttribute(edit_cookie, context, range);
        std::wstring snapshot;
        bool captured = false;
        try {
          if (SUCCEEDED(ReadOpenLessRangeText(edit_cookie, range, &snapshot))) {
            captured = true;
          }
        } catch (...) {
          snapshot.clear();
          captured = false;
        }
        // Only store the snapshot if Deactivate() did not reset composition_ reentrantly.
        if (composition_ == state && state->revision == revision && state->terminated &&
            state->terminated_range == nullptr) {
          state->terminated_range = range;
          if (captured) {
            state->terminated_text = std::move(snapshot);
            state->terminated_text_captured = true;
          }
        } else {
          range->Release();
        }
      }
      if (context != nullptr) {
        context->Release();
      }
    }

    old_composition->Release();
  }
  return S_OK;
}

STDMETHODIMP OpenLessTextService::EnumDisplayAttributeInfo(
    IEnumTfDisplayAttributeInfo **enum_info) {
  if (enum_info == nullptr) {
    return E_INVALIDARG;
  }
  auto *enumerator = new (std::nothrow) OpenLessEnumDisplayAttributeInfo();
  if (enumerator == nullptr) {
    return E_OUTOFMEMORY;
  }
  *enum_info = enumerator;
  return S_OK;
}

STDMETHODIMP OpenLessTextService::GetDisplayAttributeInfo(REFGUID guid,
                                                          ITfDisplayAttributeInfo **info) {
  if (info == nullptr) {
    return E_INVALIDARG;
  }
  *info = nullptr;
  if (!IsEqualGUID(guid, GUID_OpenLessDisplayAttribute)) {
    return E_INVALIDARG;
  }
  auto *attribute = new (std::nothrow) OpenLessDisplayAttributeInfo();
  if (attribute == nullptr) {
    return E_OUTOFMEMORY;
  }
  *info = attribute;
  return S_OK;
}

HRESULT OpenLessTextService::EnsureMessageWindow() {
  if (message_window_ != nullptr) {
    return S_OK;
  }

  WNDCLASSW window_class = {};
  window_class.lpfnWndProc = OpenLessTextService::MessageWindowProc;
  window_class.hInstance = g_module;
  window_class.lpszClassName = kMessageWindowClassName;

  if (!RegisterClassW(&window_class)) {
    const DWORD error = GetLastError();
    if (error != ERROR_CLASS_ALREADY_EXISTS) {
      return HRESULT_FROM_WIN32(error);
    }
  }

  message_window_ = CreateWindowExW(0, kMessageWindowClassName, L"", 0, 0, 0, 0, 0, HWND_MESSAGE,
                                    nullptr, g_module, this);
  if (message_window_ == nullptr) {
    return HRESULT_FROM_WIN32(GetLastError());
  }

  return S_OK;
}

void OpenLessTextService::DestroyMessageWindow() {
  if (message_window_ != nullptr) {
    const HWND window = message_window_;
    message_window_ = nullptr;
    SetWindowLongPtrW(window, GWLP_USERDATA, 0);
    DestroyWindow(window);
  }
}

bool OpenLessTextService::HasOwnedComposition() const {
  return composition_ && composition_->HasLiveOrRecoverableState();
}

LRESULT OpenLessTextService::HandleCopyData(const COPYDATASTRUCT *copy_data) {
  if (copy_data == nullptr) {
    return openless_tsf::kStatusBadRequest;
  }
  if (copy_data->dwData == openless_tsf::kCopyDataVersion) {
    return copy_data->cbData == 0 ? openless_tsf::kStatusProtocolVersion : openless_tsf::kStatusBadRequest;
  }
  if (copy_data->dwData == openless_tsf::kCopyDataSubmitLegacy) {
    return AcceptSubmit(copy_data, OpenLessEditOp::kCommit, true);
  }
  if (copy_data->dwData == openless_tsf::kCopyDataSubmit) {
    return AcceptSubmit(copy_data, OpenLessEditOp::kCommit);
  }
  if (copy_data->dwData == openless_tsf::kCopyDataUpdate) {
    return AcceptSubmit(copy_data, OpenLessEditOp::kUpdate);
  }
  if (copy_data->dwData == openless_tsf::kCopyDataFinish) {
    return AcceptSubmit(copy_data, OpenLessEditOp::kFinish);
  }
  if (copy_data->dwData == openless_tsf::kCopyDataCancel) {
    return AcceptSubmit(copy_data, OpenLessEditOp::kCancel);
  }
  if (copy_data->dwData == openless_tsf::kCopyDataQuery) {
    return QuerySubmit(copy_data);
  }
  return openless_tsf::kStatusBadRequest;
}

LRESULT OpenLessTextService::AcceptSubmit(const COPYDATASTRUCT *copy_data, OpenLessEditOp op,
                                          bool legacy_commit_payload) {
  uint32_t token = 0;
  if (!ReadToken(copy_data, &token) || copy_data->cbData > openless_tsf::kMaxSubmitBytes) {
    return openless_tsf::kStatusBadRequest;
  }

  size_t text_offset = sizeof(uint32_t);
  uint32_t composition_owner = 0;
  uint32_t composition_process_id = 0;
  uint64_t target_window = 0;
  if (op == OpenLessEditOp::kCommit && legacy_commit_payload) {
    // Keep accepting requests from an older OpenLess process. Legacy commits cannot participate in
    // restart recovery because they do not identify their sender process.
    text_offset = sizeof(uint32_t);
  } else if (op == OpenLessEditOp::kCommit) {
    constexpr size_t kCommitHeaderBytes = sizeof(uint32_t) * 2 + sizeof(uint64_t);
    if (copy_data->cbData < kCommitHeaderBytes) {
      return openless_tsf::kStatusBadRequest;
    }
    std::memcpy(&composition_process_id,
                static_cast<const BYTE *>(copy_data->lpData) + sizeof(uint32_t),
                sizeof(composition_process_id));
    std::memcpy(&target_window,
                static_cast<const BYTE *>(copy_data->lpData) + sizeof(uint32_t) * 2,
                sizeof(target_window));
    if (composition_process_id == 0) {
      return openless_tsf::kStatusBadRequest;
    }
    text_offset = kCommitHeaderBytes;
  } else {
    constexpr size_t kCompositionHeaderBytes = sizeof(uint32_t) * 3 + sizeof(uint64_t);
    if (copy_data->cbData < kCompositionHeaderBytes) {
      return openless_tsf::kStatusBadRequest;
    }
    std::memcpy(&composition_owner,
                static_cast<const BYTE *>(copy_data->lpData) + sizeof(uint32_t),
                sizeof(composition_owner));
    std::memcpy(&composition_process_id,
                static_cast<const BYTE *>(copy_data->lpData) + sizeof(uint32_t) * 2,
                sizeof(composition_process_id));
    std::memcpy(&target_window,
                static_cast<const BYTE *>(copy_data->lpData) + sizeof(uint32_t) * 3,
                sizeof(target_window));
    if (composition_owner == 0 || composition_process_id == 0) {
      return openless_tsf::kStatusBadRequest;
    }
    text_offset = kCompositionHeaderBytes;
  }
  if (copy_data->cbData < text_offset ||
      (copy_data->cbData - text_offset) % sizeof(wchar_t) != 0) {
    return openless_tsf::kStatusBadRequest;
  }

  if (message_window_ == nullptr) {
    return openless_tsf::kStatusNotDispatched;
  }
  openless_tsf::RequestIdentity incoming;
  incoming.token = token;
  incoming.op = op;
  incoming.composition_owner = composition_owner;
  incoming.composition_process_id = composition_process_id;
  incoming.target_window = target_window;

  const size_t text_bytes = copy_data->cbData - text_offset;
  incoming.text.assign(text_bytes / sizeof(wchar_t), L'\0');
  if (text_bytes > 0) {
    std::memcpy(incoming.text.data(), static_cast<const BYTE *>(copy_data->lpData) + text_offset,
                text_bytes);
  }

  const auto decision = submit_coordinator_.Accept(std::move(incoming), HasOwnedComposition());
  if (decision.generation == 0) {
    return StatusToLResult(decision.reply);
  }

  // The sender's SendMessage can be dispatched while the host is in the middle
  // of something else. Commit from a posted message instead, so the edit
  // session is requested from the top of the host message loop.
  if (!PostMessageW(message_window_, kRunSubmitMessage, token,
                    static_cast<LPARAM>(decision.generation))) {
    submit_coordinator_.OnInitialPostFailed(decision.generation);
    return openless_tsf::kStatusNotDispatched;
  }
  return openless_tsf::kStatusAccepted;
}

LRESULT OpenLessTextService::QuerySubmit(const COPYDATASTRUCT *copy_data) {
  uint32_t token = 0;
  if (!ReadToken(copy_data, &token) ||
      (copy_data->cbData != sizeof(token) && copy_data->cbData != 2 * sizeof(token))) {
    return openless_tsf::kStatusBadRequest;
  }
  // Only legacy OLS1 submissions live in the sender-zero namespace.
  uint32_t sender = 0;
  if (copy_data->cbData == 2 * sizeof(token)) {
    std::memcpy(&sender, static_cast<const BYTE *>(copy_data->lpData) + sizeof(token),
                sizeof(sender));
    if (sender == 0) {
      return openless_tsf::kStatusBadRequest;
    }
  }
  return StatusToLResult(submit_coordinator_.Query(token, sender, HasOwnedComposition()));
}

void OpenLessTextService::RunPendingSubmit(uint32_t token, uint32_t generation) {
  const auto start = submit_coordinator_.TryBeginRun(token, generation);
  if (!start.execution) {
    return;
  }

  bool async_pending = false;
  bool dispatched_before_session = false;
  HRESULT hr = E_UNEXPECTED;
  try {
    hr = CommitTextOnOwnerThread(start.request, start.execution, &async_pending,
                                 &dispatched_before_session);
  } catch (const std::bad_alloc &) {
    hr = E_OUTOFMEMORY;
  } catch (...) {
    hr = E_UNEXPECTED;
  }

  submit_coordinator_.FinishRun(start, static_cast<int32_t>(hr), async_pending,
                                dispatched_before_session, HasOwnedComposition());
}

void OpenLessTextService::CancelPendingSubmit() { submit_coordinator_.ResetAll(); }

HRESULT OpenLessTextService::CommitTextOnOwnerThread(
    const openless_tsf::RequestIdentity &request,
    const std::shared_ptr<OpenLessAsyncEditState> &execution, bool *async_pending,
    bool *dispatched_before_session) {
  *async_pending = false;
  *dispatched_before_session = false;
  if (thread_mgr_ == nullptr || client_id_ == TF_CLIENTID_NULL || !execution) {
    return E_UNEXPECTED;
  }
  if (execution->cancelled) {
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }

  const auto original = composition_;
  const auto ownership = composition_ ? composition_->OwnershipSnapshot()
                                      : openless_tsf::CompositionOwnershipSnapshot{};
  const auto auth = openless_tsf::CheckCompositionAuthorization(
      request.op, request.composition_owner, request.composition_process_id, ownership);
  if (!auth.allowed) {
    *dispatched_before_session = auth.dispatched;
    return static_cast<HRESULT>(auth.hr);
  }

  const bool owned_at_start = ownership.HasState();
  const bool starts_composition = request.op == OpenLessEditOp::kUpdate && !owned_at_start;
  if ((request.op == OpenLessEditOp::kCommit || starts_composition) &&
      request.target_window != 0 && !TargetWindowIsFocused(request.target_window)) {
    // A different control on the same TSF thread may have focus by the time the
    // posted request runs. Neither a plain commit nor a prime may edit that control.
    *dispatched_before_session = false;
    return E_ABORT;
  }

  execution->composition_owned_at_start = owned_at_start;
  *dispatched_before_session = owned_at_start;

  auto reset_stale_composition_if_authorized = [&](int32_t failure_hr) {
    if (!owned_at_start || !composition_ || original != composition_ ||
        !composition_->HasLiveOrRecoverableState() ||
        !openless_tsf::IsTerminalCompositionFailure(failure_hr)) {
      return;
    }
    const auto current_auth = openless_tsf::CheckCompositionAuthorization(
        request.op, request.composition_owner, request.composition_process_id,
        composition_->OwnershipSnapshot());
    if (current_auth.allowed) {
      composition_->Reset();
    }
  };

  // Updates and the final replacement must land in the context that owns the
  // composition, even if focus has moved since it was started.
  ITfContext *context = nullptr;
  if (request.op != OpenLessEditOp::kCommit && composition_ && composition_->context != nullptr) {
    context = composition_->context;
    context->AddRef();
  } else {
    ITfDocumentMgr *document_mgr = nullptr;
    ScopedRef manager(thread_mgr_);
    HRESULT hr = manager->GetFocus(&document_mgr);
    if (FAILED(hr)) {
      reset_stale_composition_if_authorized(static_cast<int32_t>(hr));
      return hr;
    }
    if (document_mgr == nullptr) {
      return E_FAIL;
    }

    hr = document_mgr->GetTop(&context);
    document_mgr->Release();
    document_mgr = nullptr;
    if (FAILED(hr)) {
      reset_stale_composition_if_authorized(static_cast<int32_t>(hr));
      return hr;
    }
    if (context == nullptr) {
      return E_FAIL;
    }
  }

  if (execution->cancelled || original != composition_) {
    context->Release();
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }
  const TfClientId client_id = client_id_;
  auto run_session_request = [&](DWORD flags, uint32_t attempt_id, int32_t *session_hr) -> int32_t {
    *session_hr = static_cast<int32_t>(S_OK);
    auto *session = new (std::nothrow) OpenLessEditSession(
        context, request.text, request.op, request.composition_owner,
        request.composition_process_id, original, static_cast<ITfCompositionSink *>(this),
        execution, attempt_id);
    if (session == nullptr) {
      return static_cast<int32_t>(E_OUTOFMEMORY);
    }
    HRESULT edit_result = S_OK;
    const HRESULT req_hr = context->RequestEditSession(client_id, session, flags, &edit_result);
    session->Release();
    *session_hr = static_cast<int32_t>(edit_result);
    return static_cast<int32_t>(req_hr);
  };

  const auto outcome = openless_tsf::RequestSyncThenAsyncSession(
      execution,
      [&](uint32_t attempt_id, int32_t *session_hr) {
        return run_session_request(TF_ES_SYNC | TF_ES_READWRITE, attempt_id, session_hr);
      },
      [&](uint32_t attempt_id, int32_t *session_hr) {
        // Hosts such as Word refuse a synchronous lock; queue the edit instead
        // and let the caller poll for its completion.
        return run_session_request(TF_ES_ASYNC | TF_ES_READWRITE, attempt_id, session_hr);
      });

  context->Release();

  if (!outcome.async_pending && outcome.hr < 0) {
    // This authorized operation observed a permanently dead/disconnected
    // context or composition; release stale state so future dictations recover.
    reset_stale_composition_if_authorized(outcome.hr);
  }

  *async_pending = outcome.async_pending;
  return static_cast<HRESULT>(outcome.hr);
}

LRESULT CALLBACK OpenLessTextService::MessageWindowProc(HWND window, UINT message, WPARAM wparam,
                                                        LPARAM lparam) {
  if (message == WM_NCCREATE) {
    const auto *create = reinterpret_cast<CREATESTRUCTW *>(lparam);
    SetWindowLongPtrW(window, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(create->lpCreateParams));
    return TRUE;
  }

  auto *service = reinterpret_cast<OpenLessTextService *>(GetWindowLongPtrW(window, GWLP_USERDATA));
  if (service == nullptr || (message != WM_COPYDATA && message != kRunSubmitMessage)) {
    return DefWindowProcW(window, message, wparam, lparam);
  }

  // Keep the service alive: committing can re-enter and let TSF deactivate and
  // release it before this call returns.
  service->AddRef();
  LRESULT result = 0;
  try {
    if (message == WM_COPYDATA) {
      result = service->HandleCopyData(reinterpret_cast<const COPYDATASTRUCT *>(lparam));
    } else {
      service->RunPendingSubmit(static_cast<uint32_t>(wparam), static_cast<uint32_t>(lparam));
    }
  } catch (const std::bad_alloc &) {
    // Never let an allocation or STL exception terminate the host process.
    result = StatusFromHResult(E_OUTOFMEMORY, false);
  } catch (...) {
    result = StatusFromHResult(E_UNEXPECTED, false);
  }
  service->Release();
  return result;
}
