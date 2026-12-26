#include "edit_session.h"

#include <climits>
#include <new>
#include <utility>

#include "display_attribute.h"

extern LONG g_object_count;

namespace {

constexpr HRESULT kStatusCompositionConflict =
    static_cast<HRESULT>(openless_tsf::kStatusCompositionConflict);

class ScopedInternalCompositionEnd {
public:
  explicit ScopedInternalCompositionEnd(OpenLessCompositionState *state)
      : state_(state), previous_(state != nullptr ? state->ending_internally : false) {
    if (state_ != nullptr) {
      state_->ending_internally = true;
    }
  }

  ScopedInternalCompositionEnd(const ScopedInternalCompositionEnd &) = delete;
  ScopedInternalCompositionEnd &operator=(const ScopedInternalCompositionEnd &) = delete;

  ~ScopedInternalCompositionEnd() {
    if (state_ != nullptr) {
      state_->ending_internally = previous_;
    }
  }

private:
  OpenLessCompositionState *state_;
  bool previous_;
};

void CollapseRangeAndMoveCaretToEnd(TfEditCookie edit_cookie, ITfContext *context,
                                    ITfRange *range) {
  if (context == nullptr || range == nullptr) {
    return;
  }
  if (SUCCEEDED(range->Collapse(edit_cookie, TF_ANCHOR_END))) {
    TF_SELECTION selection = {};
    selection.range = range;
    selection.style.ase = TF_AE_END;
    selection.style.fInterimChar = FALSE;
    (void)context->SetSelection(edit_cookie, 1, &selection);
  }
}

void RestoreRangeSelection(TfEditCookie edit_cookie, ITfContext *context, ITfRange *range) {
  if (context == nullptr || range == nullptr) {
    return;
  }
  TF_SELECTION selection = {};
  selection.range = range;
  selection.style.ase = TF_AE_NONE;
  selection.style.fInterimChar = FALSE;
  (void)context->SetSelection(edit_cookie, 1, &selection);
}

} // namespace

HRESULT ReadOpenLessRangeText(TfEditCookie edit_cookie, ITfRange *range, std::wstring *text) {
  if (range == nullptr || text == nullptr) {
    return E_INVALIDARG;
  }

  text->clear();

  ITfRange *cursor = nullptr;
  HRESULT hr = range->Clone(&cursor);
  if (FAILED(hr) || cursor == nullptr) {
    return FAILED(hr) ? hr : E_FAIL;
  }

  constexpr size_t kMaxRangeChars = 16 * 1024 * 1024;
  constexpr ULONG kChunkChars = 1024;
  wchar_t buffer[kChunkChars];

  while (true) {
    BOOL empty = FALSE;
    hr = cursor->IsEmpty(edit_cookie, &empty);
    if (FAILED(hr)) {
      text->clear();
      cursor->Release();
      return hr;
    }
    if (empty) {
      break;
    }

    ULONG copied = 0;
    hr = cursor->GetText(edit_cookie, TF_TF_MOVESTART, buffer, kChunkChars, &copied);
    if (FAILED(hr)) {
      text->clear();
      cursor->Release();
      return hr;
    }
    if (copied == 0) {
      break;
    }
    if (copied > kChunkChars || copied > kMaxRangeChars - text->size()) {
      text->clear();
      cursor->Release();
      return E_INVALIDARG;
    }
    text->append(buffer, copied);
  }

  cursor->Release();
  return S_OK;
}

void OpenLessCompositionState::Reset() {
  ++revision;
  ITfComposition *old_composition = composition;
  ITfContext *old_context = context;
  ITfRange *old_terminated_range = terminated_range;

  composition = nullptr;
  context = nullptr;
  terminated_range = nullptr;
  started = false;
  terminated = false;
  ending_internally = false;
  terminated_text.clear();
  terminated_text_captured = false;
  original_text.clear();
  original_text_captured = false;
  owner_token = 0;
  owner_process_id = 0;

  if (old_composition != nullptr) {
    old_composition->Release();
  }
  if (old_context != nullptr) {
    old_context->Release();
  }
  if (old_terminated_range != nullptr) {
    old_terminated_range->Release();
  }
}

OpenLessEditSession::OpenLessEditSession(ITfContext *context, std::wstring text,
                                         OpenLessEditOp op, uint32_t composition_owner,
                                         uint32_t composition_process_id,
                                         std::shared_ptr<OpenLessCompositionState> composition,
                                         ITfCompositionSink *composition_sink,
                                         std::shared_ptr<OpenLessAsyncEditState> execution_state,
                                         uint32_t attempt_id)
    : context_(context), text_(std::move(text)), op_(op),
      composition_owner_(composition_owner), composition_process_id_(composition_process_id),
      composition_(std::move(composition)), composition_sink_(composition_sink),
      execution_state_(std::move(execution_state)), attempt_id_(attempt_id) {
  InterlockedIncrement(&g_object_count);
  if (context_ != nullptr) {
    context_->AddRef();
  }
  if (composition_sink_ != nullptr) {
    composition_sink_->AddRef();
  }
}

OpenLessEditSession::~OpenLessEditSession() {
  if (composition_sink_ != nullptr) {
    composition_sink_->Release();
    composition_sink_ = nullptr;
  }
  if (context_ != nullptr) {
    context_->Release();
    context_ = nullptr;
  }
  InterlockedDecrement(&g_object_count);
}

STDMETHODIMP OpenLessEditSession::QueryInterface(REFIID iid, void **object) {
  if (object == nullptr) {
    return E_POINTER;
  }
  *object = nullptr;

  if (iid == IID_IUnknown || iid == IID_ITfEditSession) {
    *object = static_cast<ITfEditSession *>(this);
    AddRef();
    return S_OK;
  }

  return E_NOINTERFACE;
}

STDMETHODIMP_(ULONG) OpenLessEditSession::AddRef() {
  return static_cast<ULONG>(InterlockedIncrement(&ref_count_));
}

STDMETHODIMP_(ULONG) OpenLessEditSession::Release() {
  const ULONG count = static_cast<ULONG>(InterlockedDecrement(&ref_count_));
  if (count == 0) {
    delete this;
  }
  return count;
}

STDMETHODIMP OpenLessEditSession::DoEditSession(TfEditCookie edit_cookie) {
  ScopedRef self(this);
  const int32_t hr = openless_tsf::ExecuteSingleShotEditSession(
      execution_state_.get(), attempt_id_, [&]() -> int32_t {
        try {
          return static_cast<int32_t>(ExecuteOp(edit_cookie));
        } catch (const std::bad_alloc &) {
          return static_cast<int32_t>(E_OUTOFMEMORY);
        } catch (...) {
          return static_cast<int32_t>(E_UNEXPECTED);
        }
      });
  return static_cast<HRESULT>(hr);
}

HRESULT OpenLessEditSession::ExecuteOp(TfEditCookie edit_cookie) {
  switch (op_) {
  case OpenLessEditOp::kCommit:
    return InsertText(edit_cookie);
  case OpenLessEditOp::kUpdate:
    return UpdateComposition(edit_cookie);
  case OpenLessEditOp::kFinish:
    return FinishComposition(edit_cookie);
  case OpenLessEditOp::kCancel:
    return CancelComposition(edit_cookie);
  }
  return E_INVALIDARG;
}

HRESULT OpenLessEditSession::InsertText(TfEditCookie edit_cookie) {
  if (context_ == nullptr) {
    return E_UNEXPECTED;
  }
  if (text_.size() > static_cast<size_t>(LONG_MAX)) {
    return E_INVALIDARG;
  }
  if (execution_state_ && execution_state_->cancelled) {
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }
  if (composition_) {
    const auto auth = openless_tsf::CheckCompositionAuthorization(
        OpenLessEditOp::kCommit, 0, composition_process_id_, composition_->OwnershipSnapshot());
    if (!auth.allowed) {
      return static_cast<HRESULT>(auth.hr);
    }
  }

  ITfInsertAtSelection *insert_at_selection = nullptr;
  HRESULT hr = context_->QueryInterface(IID_ITfInsertAtSelection,
                                        reinterpret_cast<void **>(&insert_at_selection));
  if (FAILED(hr) || insert_at_selection == nullptr) {
    return FAILED(hr) ? hr : E_NOINTERFACE;
  }

  if (execution_state_ && execution_state_->cancelled) {
    insert_at_selection->Release();
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }
  if (execution_state_) {
    execution_state_->mutated = true;
  }

  ITfRange *committed_range = nullptr;
  hr = insert_at_selection->InsertTextAtSelection(
      edit_cookie, 0, text_.c_str(), static_cast<LONG>(text_.size()), &committed_range);
  if (committed_range != nullptr) {
    if (SUCCEEDED(hr)) {
      CollapseRangeAndMoveCaretToEnd(edit_cookie, context_, committed_range);
    }
    committed_range->Release();
  }

  insert_at_selection->Release();
  return hr;
}

HRESULT OpenLessEditSession::GetSelectionRange(TfEditCookie edit_cookie, ITfRange **range) {
  *range = nullptr;
  if (context_ == nullptr) {
    return E_UNEXPECTED;
  }

  ITfInsertAtSelection *insert_at_selection = nullptr;
  HRESULT hr = context_->QueryInterface(IID_ITfInsertAtSelection,
                                        reinterpret_cast<void **>(&insert_at_selection));
  if (FAILED(hr) || insert_at_selection == nullptr) {
    return FAILED(hr) ? hr : E_NOINTERFACE;
  }

  hr = insert_at_selection->InsertTextAtSelection(edit_cookie, TF_IAS_QUERYONLY, nullptr, 0, range);
  insert_at_selection->Release();
  if (SUCCEEDED(hr) && *range == nullptr) {
    return E_FAIL;
  }
  return hr;
}

HRESULT OpenLessEditSession::ReplaceCompositionRange(TfEditCookie edit_cookie, ITfRange *range,
                                                    ITfComposition *live, const std::wstring &text) {
  // GetRange and text reads can reenter TSF, terminate a composition or
  // deactivate the service. Recheck ownership immediately before each write.
  if ((execution_state_ && execution_state_->cancelled) ||
      (live ? composition_->composition != live : composition_->terminated_range != range)) {
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }
  if (execution_state_) {
    execution_state_->mutated = true;
  }
  return range->SetText(edit_cookie, 0, text.c_str(), static_cast<LONG>(text.size()));
}

HRESULT OpenLessEditSession::UpdateComposition(TfEditCookie edit_cookie) {
  if (!composition_) {
    return E_UNEXPECTED;
  }
  if (text_.size() > static_cast<size_t>(LONG_MAX)) {
    return E_INVALIDARG;
  }

  const auto auth = openless_tsf::CheckCompositionAuthorization(
      OpenLessEditOp::kUpdate, composition_owner_, composition_process_id_,
      composition_->OwnershipSnapshot());
  if (!auth.allowed) {
    return static_cast<HRESULT>(auth.hr);
  }
  if (execution_state_ && execution_state_->cancelled) {
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }
  if (composition_->terminated) {
    return HRESULT_FROM_WIN32(ERROR_OPERATION_ABORTED);
  }

  bool started_this_call = false;
  if (composition_->composition == nullptr) {
    if (context_ == nullptr || composition_sink_ == nullptr) {
      return E_UNEXPECTED;
    }
    ITfContextComposition *context_composition = nullptr;
    HRESULT hr = context_->QueryInterface(IID_ITfContextComposition,
                                          reinterpret_cast<void **>(&context_composition));
    if (FAILED(hr) || context_composition == nullptr) {
      return FAILED(hr) ? hr : E_NOINTERFACE;
    }

    ITfRange *selection_range = nullptr;
    hr = GetSelectionRange(edit_cookie, &selection_range);
    if (FAILED(hr)) {
      context_composition->Release();
      return hr;
    }

    std::wstring original_text;
    hr = ReadOpenLessRangeText(edit_cookie, selection_range, &original_text);
    if (FAILED(hr)) {
      selection_range->Release();
      context_composition->Release();
      return hr;
    }

    if (execution_state_ && execution_state_->cancelled) {
      selection_range->Release();
      context_composition->Release();
      return HRESULT_FROM_WIN32(ERROR_CANCELLED);
    }

    const uint64_t revision = composition_->revision;
    ITfComposition *composition = nullptr;
    hr = context_composition->StartComposition(edit_cookie, selection_range, composition_sink_,
                                               &composition);
    selection_range->Release();
    context_composition->Release();
    if (FAILED(hr) || composition == nullptr) {
      return FAILED(hr) ? hr : E_FAIL;
    }

    context_->AddRef();
    if ((execution_state_ && execution_state_->cancelled) || composition_->revision != revision) {
      (void)composition->EndComposition(edit_cookie);
      composition->Release();
      context_->Release();
      return HRESULT_FROM_WIN32(ERROR_CANCELLED);
    }
    composition_->composition = composition;
    composition_->context = context_;
    composition_->started = true;
    composition_->owner_token = composition_owner_;
    composition_->owner_process_id = composition_process_id_;
    composition_->original_text = std::move(original_text);
    composition_->original_text_captured = true;
    started_this_call = true;
  }

  ITfComposition *active_composition = composition_->composition;
  if (active_composition == nullptr) {
    return HRESULT_FROM_WIN32(ERROR_OPERATION_ABORTED);
  }
  active_composition->AddRef();

  ITfRange *range = nullptr;
  HRESULT hr = active_composition->GetRange(&range);
  if (FAILED(hr) || range == nullptr) {
    const HRESULT error = FAILED(hr) ? hr : E_FAIL;
    if (started_this_call) {
      HRESULT end_hr = S_OK;
      if (composition_->composition == active_composition) {
        ScopedInternalCompositionEnd end_guard(composition_.get());
        end_hr = active_composition->EndComposition(edit_cookie);
      }
      if (SUCCEEDED(end_hr) ||
          openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(end_hr)) ||
          composition_->composition == nullptr) {
        composition_->Reset();
      } else if (execution_state_) {
        execution_state_->mutated = true;
      }
    } else if (openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(error))) {
      composition_->Reset();
    }
    active_composition->Release();
    return error;
  }

  hr = ReplaceCompositionRange(edit_cookie, range, active_composition, text_);
  if (SUCCEEDED(hr) && composition_->composition == active_composition) {
    (void)ApplyOpenLessInputDisplayAttribute(edit_cookie, context_, range);
    if (composition_->composition == active_composition) {
      // A refused caret move cannot turn an acknowledged edit into a failure.
      CollapseRangeAndMoveCaretToEnd(edit_cookie, context_, range);
    }
  }
  if (FAILED(hr) && openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(hr))) {
    composition_->Reset();
  }
  range->Release();
  active_composition->Release();
  return hr;
}

HRESULT OpenLessEditSession::CancelComposition(TfEditCookie edit_cookie) {
  if (!composition_) {
    return E_UNEXPECTED;
  }

  const auto auth = openless_tsf::CheckCompositionAuthorization(
      OpenLessEditOp::kCancel, composition_owner_, composition_process_id_,
      composition_->OwnershipSnapshot());
  if (!auth.allowed) {
    return static_cast<HRESULT>(auth.hr);
  }
  if (execution_state_ && execution_state_->cancelled) {
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }
  if (!composition_->started) {
    composition_->Reset();
    return S_OK;
  }
  if (!composition_->original_text_captured) {
    if (composition_->composition == nullptr) {
      composition_->Reset();
    }
    return E_UNEXPECTED;
  }

  const std::wstring original_text = composition_->original_text;
  if (original_text.size() > static_cast<size_t>(LONG_MAX)) {
    return E_INVALIDARG;
  }

  if (composition_->composition != nullptr) {
    ITfComposition *active_composition = composition_->composition;
    active_composition->AddRef();

    ITfRange *range = nullptr;
    HRESULT hr = active_composition->GetRange(&range);
    if (FAILED(hr) || range == nullptr) {
      const HRESULT error = FAILED(hr) ? hr : E_FAIL;
      if (openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(error))) {
        composition_->Reset();
      }
      active_composition->Release();
      return error;
    }

    hr = ReplaceCompositionRange(edit_cookie, range, active_composition, original_text);
    const bool set_text_succeeded = SUCCEEDED(hr);
    if (set_text_succeeded) {
      (void)ClearOpenLessInputDisplayAttribute(edit_cookie, context_, range);
      if (composition_->composition == active_composition) {
        ScopedInternalCompositionEnd end_guard(composition_.get());
        hr = active_composition->EndComposition(edit_cookie);
      }
    }

    if (SUCCEEDED(hr)) {
      RestoreRangeSelection(edit_cookie, context_, range);
      composition_->Reset();
    } else if (openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(hr)) ||
               (set_text_succeeded && composition_->composition == nullptr) ||
               (!set_text_succeeded && composition_->composition == nullptr &&
                composition_->terminated_range == nullptr)) {
      composition_->Reset();
    }

    range->Release();
    active_composition->Release();
    return hr;
  }

  if (composition_->terminated) {
    if (composition_->terminated_range == nullptr) {
      composition_->Reset();
      return HRESULT_FROM_WIN32(ERROR_OPERATION_ABORTED);
    }
    if (!composition_->terminated_text_captured) {
      composition_->Reset();
      return S_OK;
    }

    ITfRange *range = composition_->terminated_range;
    range->AddRef();
    const std::wstring expected_text = composition_->terminated_text;

    std::wstring current_text;
    HRESULT hr = ReadOpenLessRangeText(edit_cookie, range, &current_text);
    if (FAILED(hr)) {
      range->Release();
      composition_->Reset();
      return hr;
    }
    if (current_text != expected_text) {
      range->Release();
      composition_->Reset();
      return S_OK;
    }

    hr = ReplaceCompositionRange(edit_cookie, range, nullptr, original_text);
    if (SUCCEEDED(hr)) {
      (void)ClearOpenLessInputDisplayAttribute(edit_cookie, context_, range);
      RestoreRangeSelection(edit_cookie, context_, range);
      composition_->Reset();
    } else if (openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(hr))) {
      composition_->Reset();
    }

    range->Release();
    return hr;
  }

  composition_->Reset();
  return HRESULT_FROM_WIN32(ERROR_OPERATION_ABORTED);
}

HRESULT OpenLessEditSession::FinishComposition(TfEditCookie edit_cookie) {
  if (!composition_) {
    return E_UNEXPECTED;
  }
  if (text_.size() > static_cast<size_t>(LONG_MAX)) {
    return E_INVALIDARG;
  }

  const auto auth = openless_tsf::CheckCompositionAuthorization(
      OpenLessEditOp::kFinish, composition_owner_, composition_process_id_,
      composition_->OwnershipSnapshot());
  if (!auth.allowed) {
    return static_cast<HRESULT>(auth.hr);
  }
  if (execution_state_ && execution_state_->cancelled) {
    return HRESULT_FROM_WIN32(ERROR_CANCELLED);
  }

  if (composition_->composition != nullptr) {
    ITfComposition *active_composition = composition_->composition;
    active_composition->AddRef();

    ITfRange *range = nullptr;
    HRESULT hr = active_composition->GetRange(&range);
    if (FAILED(hr) || range == nullptr) {
      const HRESULT error = FAILED(hr) ? hr : E_FAIL;
      if (openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(error))) {
        composition_->Reset();
      }
      active_composition->Release();
      return error;
    }

    hr = ReplaceCompositionRange(edit_cookie, range, active_composition, text_);
    const bool set_text_succeeded = SUCCEEDED(hr);
    if (set_text_succeeded) {
      (void)ClearOpenLessInputDisplayAttribute(edit_cookie, context_, range);
      if (composition_->composition == active_composition) {
        ScopedInternalCompositionEnd end_guard(composition_.get());
        hr = active_composition->EndComposition(edit_cookie);
      }
    }

    if (SUCCEEDED(hr)) {
      CollapseRangeAndMoveCaretToEnd(edit_cookie, context_, range);
      composition_->Reset();
    } else if (openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(hr)) ||
               (set_text_succeeded && composition_->composition == nullptr) ||
               (!set_text_succeeded && composition_->composition == nullptr &&
                composition_->terminated_range == nullptr)) {
      composition_->Reset();
    }

    range->Release();
    active_composition->Release();
    return hr;
  }

  if (composition_->terminated) {
    if (composition_->terminated_range == nullptr) {
      composition_->Reset();
      return HRESULT_FROM_WIN32(ERROR_OPERATION_ABORTED);
    }
    if (!composition_->terminated_text_captured) {
      composition_->Reset();
      return kStatusCompositionConflict;
    }

    ITfRange *range = composition_->terminated_range;
    range->AddRef();
    const std::wstring expected_text = composition_->terminated_text;

    std::wstring current_text;
    HRESULT hr = ReadOpenLessRangeText(edit_cookie, range, &current_text);
    if (FAILED(hr)) {
      range->Release();
      composition_->Reset();
      return hr;
    }
    if (current_text != expected_text) {
      range->Release();
      composition_->Reset();
      return kStatusCompositionConflict;
    }

    hr = ReplaceCompositionRange(edit_cookie, range, nullptr, text_);
    if (SUCCEEDED(hr)) {
      (void)ClearOpenLessInputDisplayAttribute(edit_cookie, context_, range);
      CollapseRangeAndMoveCaretToEnd(edit_cookie, context_, range);
      composition_->Reset();
    } else if (openless_tsf::IsTerminalCompositionFailure(static_cast<int32_t>(hr))) {
      composition_->Reset();
    }

    range->Release();
    return hr;
  }

  composition_->Reset();
  return HRESULT_FROM_WIN32(ERROR_OPERATION_ABORTED);
}
