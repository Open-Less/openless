#pragma once

#include <windows.h>
#include <msctf.h>
#include <cstdint>
#include <memory>
#include <string>

#include "edit_session.h"

class OpenLessTextService final : public ITfTextInputProcessorEx,
                                  public ITfCompositionSink,
                                  public ITfDisplayAttributeProvider {
public:
  OpenLessTextService();
  OpenLessTextService(const OpenLessTextService &) = delete;
  OpenLessTextService &operator=(const OpenLessTextService &) = delete;
  ~OpenLessTextService();

  STDMETHODIMP QueryInterface(REFIID iid, void **object) override;
  STDMETHODIMP_(ULONG) AddRef() override;
  STDMETHODIMP_(ULONG) Release() override;

  STDMETHODIMP Activate(ITfThreadMgr *thread_mgr, TfClientId client_id) override;
  STDMETHODIMP Deactivate() override;
  STDMETHODIMP ActivateEx(ITfThreadMgr *thread_mgr, TfClientId client_id, DWORD flags) override;

  STDMETHODIMP OnCompositionTerminated(TfEditCookie edit_cookie, ITfComposition *composition) override;

  STDMETHODIMP EnumDisplayAttributeInfo(IEnumTfDisplayAttributeInfo **enum_info) override;
  STDMETHODIMP GetDisplayAttributeInfo(REFGUID guid, ITfDisplayAttributeInfo **info) override;

private:
  HRESULT EnsureMessageWindow();
  void DestroyMessageWindow();
  bool HasOwnedComposition() const;
  LRESULT HandleCopyData(const COPYDATASTRUCT *copy_data);
  LRESULT AcceptSubmit(const COPYDATASTRUCT *copy_data, OpenLessEditOp op,
                       bool legacy_commit_payload = false);
  LRESULT QuerySubmit(const COPYDATASTRUCT *copy_data);
  void RunPendingSubmit(uint32_t token, uint32_t generation);
  void CancelPendingSubmit();
  HRESULT CommitTextOnOwnerThread(const openless_tsf::RequestIdentity &request,
                                  const std::shared_ptr<OpenLessAsyncEditState> &execution,
                                  bool *async_pending, bool *dispatched_before_session);

  static LRESULT CALLBACK MessageWindowProc(HWND window, UINT message, WPARAM wparam,
                                            LPARAM lparam);

  LONG ref_count_ = 1;
  ITfThreadMgr *thread_mgr_ = nullptr;
  TfClientId client_id_ = TF_CLIENTID_NULL;
  HWND message_window_ = nullptr;

  openless_tsf::SubmitCoordinator submit_coordinator_;
  std::shared_ptr<OpenLessCompositionState> composition_;
};
