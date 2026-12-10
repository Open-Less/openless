#pragma once

#include <cstdint>
#include <msctf.h>
#include <memory>
#include <string>
#include <windows.h>

struct OpenLessAsyncEditState {
  bool cancelled = false;
  bool started = false;
  bool completed = false;
  HRESULT result = E_PENDING;
};

HRESULT ReadOpenLessRangeText(TfEditCookie edit_cookie, ITfRange *range, std::wstring *text);

// Owner-thread state of the live composition displaying the in-progress ASR transcript.
struct OpenLessCompositionState {
  OpenLessCompositionState() = default;
  OpenLessCompositionState(const OpenLessCompositionState &) = delete;
  OpenLessCompositionState &operator=(const OpenLessCompositionState &) = delete;
  ~OpenLessCompositionState() { Reset(); }

  ITfComposition *composition = nullptr;
  ITfContext *context = nullptr;
  bool started = false;
  bool terminated = false;
  ITfRange *terminated_range = nullptr;
  std::wstring terminated_text;
  bool terminated_text_captured = false;
  std::wstring original_text;
  bool original_text_captured = false;
  uint32_t owner_token = 0;
  uint32_t owner_process_id = 0;

  void Reset();
};

enum class OpenLessEditOp {
  kCommit,
  kUpdate,
  kFinish,
  kCancel,
};

class OpenLessEditSession final : public ITfEditSession {
public:
  OpenLessEditSession(ITfContext *context, std::wstring text, OpenLessEditOp op,
                      uint32_t composition_owner, uint32_t composition_process_id,
                      std::shared_ptr<OpenLessCompositionState> composition,
                      ITfCompositionSink *composition_sink,
                      std::shared_ptr<OpenLessAsyncEditState> async_state = nullptr);
  OpenLessEditSession(const OpenLessEditSession &) = delete;
  OpenLessEditSession &operator=(const OpenLessEditSession &) = delete;
  ~OpenLessEditSession();

  STDMETHODIMP QueryInterface(REFIID iid, void **object) override;
  STDMETHODIMP_(ULONG) AddRef() override;
  STDMETHODIMP_(ULONG) Release() override;
  STDMETHODIMP DoEditSession(TfEditCookie edit_cookie) override;

private:
  HRESULT InsertText(TfEditCookie edit_cookie);
  HRESULT UpdateComposition(TfEditCookie edit_cookie);
  HRESULT FinishComposition(TfEditCookie edit_cookie);
  HRESULT CancelComposition(TfEditCookie edit_cookie);
  HRESULT GetSelectionRange(TfEditCookie edit_cookie, ITfRange **range);

  LONG ref_count_ = 1;
  ITfContext *context_ = nullptr;
  std::wstring text_;
  OpenLessEditOp op_ = OpenLessEditOp::kCommit;
  uint32_t composition_owner_ = 0;
  uint32_t composition_process_id_ = 0;
  std::shared_ptr<OpenLessCompositionState> composition_;
  ITfCompositionSink *composition_sink_ = nullptr;
  std::shared_ptr<OpenLessAsyncEditState> async_state_;
};
