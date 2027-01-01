#pragma once

#include <windows.h>
#include <msctf.h>
#include <cstdint>
#include <memory>
#include <string>

#include "tsf_session_state.h"

// Keep COM owners alive across reentrant host callbacks.
template <class T> class ScopedRef {
public:
  explicit ScopedRef(T *value) : value_(value) { value_->AddRef(); }
  ScopedRef(const ScopedRef &) = delete;
  ScopedRef &operator=(const ScopedRef &) = delete;
  ~ScopedRef() { value_->Release(); }
  T *operator->() const { return value_; }
private:
  T *value_;
};

using OpenLessAsyncEditState = openless_tsf::EditExecutionState;
using OpenLessEditOp = openless_tsf::EditOp;

HRESULT ReadOpenLessRangeText(TfEditCookie edit_cookie, ITfRange *range, std::wstring *text);

// Owner-thread state of the live composition displaying the in-progress ASR transcript.
struct OpenLessCompositionState {
  OpenLessCompositionState() = default;
  OpenLessCompositionState(const OpenLessCompositionState &) = delete;
  OpenLessCompositionState &operator=(const OpenLessCompositionState &) = delete;
  ~OpenLessCompositionState() { Reset(); }

  uint64_t revision = 0;
  ITfComposition *composition = nullptr;
  ITfContext *context = nullptr;
  bool started = false;
  bool terminated = false;
  bool ending_internally = false;
  ITfRange *terminated_range = nullptr;
  std::wstring terminated_text;
  bool terminated_text_captured = false;
  std::wstring original_text;
  bool original_text_captured = false;
  uint32_t owner_token = 0;
  uint32_t owner_process_id = 0;

  bool HasLiveOrRecoverableState() const {
    return composition != nullptr || started || terminated || owner_token != 0;
  }

  openless_tsf::CompositionOwnershipSnapshot OwnershipSnapshot() const {
    return {composition != nullptr, started, terminated, owner_token, owner_process_id};
  }

  void Reset();
};

class OpenLessEditSession final : public ITfEditSession {
public:
  OpenLessEditSession(ITfContext *context, std::wstring text, OpenLessEditOp op,
                      uint32_t composition_owner, uint32_t composition_process_id,
                      std::shared_ptr<OpenLessCompositionState> composition,
                      ITfCompositionSink *composition_sink,
                      std::shared_ptr<OpenLessAsyncEditState> execution_state = nullptr,
                      uint32_t attempt_id = 0);
  OpenLessEditSession(const OpenLessEditSession &) = delete;
  OpenLessEditSession &operator=(const OpenLessEditSession &) = delete;
  ~OpenLessEditSession();

  STDMETHODIMP QueryInterface(REFIID iid, void **object) override;
  STDMETHODIMP_(ULONG) AddRef() override;
  STDMETHODIMP_(ULONG) Release() override;
  STDMETHODIMP DoEditSession(TfEditCookie edit_cookie) override;

private:
  HRESULT ExecuteOp(TfEditCookie edit_cookie);
  HRESULT InsertText(TfEditCookie edit_cookie);
  HRESULT UpdateComposition(TfEditCookie edit_cookie);
  HRESULT FinishComposition(TfEditCookie edit_cookie);
  HRESULT CancelComposition(TfEditCookie edit_cookie);
  HRESULT ReplaceCompositionRange(TfEditCookie edit_cookie, ITfRange *range,
                                  ITfComposition *live, const std::wstring &text);
  HRESULT GetSelectionRange(TfEditCookie edit_cookie, ITfRange **range);

  LONG ref_count_ = 1;
  ITfContext *context_ = nullptr;
  std::wstring text_;
  OpenLessEditOp op_ = OpenLessEditOp::kCommit;
  uint32_t composition_owner_ = 0;
  uint32_t composition_process_id_ = 0;
  std::shared_ptr<OpenLessCompositionState> composition_;
  ITfCompositionSink *composition_sink_ = nullptr;
  std::shared_ptr<OpenLessAsyncEditState> execution_state_;
  uint32_t attempt_id_ = 0;
};
