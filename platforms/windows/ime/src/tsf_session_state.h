#pragma once

#include <array>
#include <chrono>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <utility>

namespace openless_tsf {

using Clock = std::chrono::steady_clock;
// Disarm a stalled asynchronous callback before the client's five-second poll limit.
inline constexpr auto kQueueLimit = std::chrono::milliseconds(4500);

// WM_COPYDATA. Packaging checks every shared tag, status, and payload limit
// against the Rust sender in platforms/windows/src/ime_protocol.rs.
inline constexpr uint32_t kCopyDataSubmitLegacy = 0x4F4C5331; // "OLS1": uint32 token + UTF-16LE text
inline constexpr uint32_t kCopyDataSubmit = 0x4F4C5332; // "OLS2": token + sender process + focus HWND + UTF-16LE text
inline constexpr uint32_t kCopyDataQuery = 0x4F4C5131;  // "OLQ1": token + process instance
inline constexpr uint32_t kCopyDataUpdate = 0x4F4C5531; // "OLU1": token + owner + sender process + focus HWND + UTF-16LE text, replace the composition
inline constexpr uint32_t kCopyDataFinish = 0x4F4C4631; // "OLF1": token + owner + sender process + focus HWND + UTF-16LE text, end the composition
inline constexpr uint32_t kCopyDataCancel = 0x4F4C4331; // "OLC1": token + owner + sender process + focus HWND + UTF-16LE text, restore selection
inline constexpr uint32_t kCopyDataVersion = 0x4F4C5631; // "OLV1": zero-length protocol probe
inline constexpr uint32_t kMaxSubmitBytes = 0x00100000;

// Replies are nonzero so they differ from an unhandled message (0). A failed
// commit is reported as its HRESULT, which always has the high bit set.
inline constexpr uint32_t kStatusAccepted = 0x4F4C0001;
inline constexpr uint32_t kStatusPending = 0x4F4C0002;
inline constexpr uint32_t kStatusCommitted = 0x4F4C0003;
inline constexpr uint32_t kStatusUnknownToken = 0x4F4C0004;
inline constexpr uint32_t kStatusBadRequest = 0x4F4C0005;
inline constexpr uint32_t kStatusNotDispatched = 0x4F4C0006;
inline constexpr uint32_t kStatusCompositionConflict = 0x4F4C0007;
inline constexpr uint32_t kStatusCompositionRecoveryRequired = 0x4F4C0008;
inline constexpr uint32_t kStatusBusy = 0x4F4C0009;
inline constexpr uint32_t kStatusProtocolVersion = 0x4F4C000B;

// Standard Windows/COM/TSF HRESULT values (verified against Windows SDK headers
// via static_assert in text_service.cpp).
inline constexpr int32_t kHResultOk = 0x00000000;
inline constexpr int32_t kHResultTfAsync = 0x00040300;
inline constexpr int32_t kHResultPending = static_cast<int32_t>(0x8000000Au);
inline constexpr int32_t kHResultNoInterface = static_cast<int32_t>(0x80004002u);
inline constexpr int32_t kHResultAbort = static_cast<int32_t>(0x80004004u);
inline constexpr int32_t kHResultFail = static_cast<int32_t>(0x80004005u);
inline constexpr int32_t kHResultUnexpected = static_cast<int32_t>(0x8000FFFFu);
inline constexpr int32_t kHResultRpcDisconnected = static_cast<int32_t>(0x80010108u);
inline constexpr int32_t kHResultCoObjNotConnected = static_cast<int32_t>(0x800401FDu);
inline constexpr int32_t kHResultTfInvalidPos = static_cast<int32_t>(0x80040200u);
inline constexpr int32_t kHResultTfSynchronous = static_cast<int32_t>(0x80040208u);
inline constexpr int32_t kHResultTfDisconnected = static_cast<int32_t>(0x80040504u);
inline constexpr int32_t kHResultHandle = static_cast<int32_t>(0x80070006u);
inline constexpr int32_t kHResultOutOfMemory = static_cast<int32_t>(0x8007000Eu);
inline constexpr int32_t kHResultInvalidArg = static_cast<int32_t>(0x80070057u);
inline constexpr int32_t kHResultOperationAborted = static_cast<int32_t>(0x800703E3u);
inline constexpr int32_t kHResultCancelled = static_cast<int32_t>(0x800704C7u);

enum class EditOp {
  kCommit,
  kUpdate,
  kFinish,
  kCancel,
};

struct RequestIdentity {
  uint32_t token = 0;
  EditOp op = EditOp::kCommit;
  uint32_t composition_owner = 0;
  uint32_t composition_process_id = 0;
  uint64_t target_window = 0;
  std::wstring text;
};

struct EditExecutionState {
  // Consumers can include the Windows SDK before this header.
  Clock::time_point deadline = (Clock::time_point::max)();
  uint32_t generation = 0;
  uint32_t token = 0;
  EditOp op = EditOp::kCommit;
  uint32_t active_attempt_id = 0;
  bool cancelled = false;
  bool execution_claimed = false;
  bool started = false;
  bool mutated = false;
  bool composition_owned_at_start = false;
  bool completed = false;
  int32_t result = kHResultPending;
};

struct CompositionOwnershipSnapshot {
  bool has_live_composition = false;
  bool started = false;
  bool terminated = false;
  uint32_t owner_token = 0;
  uint32_t owner_process_id = 0;

  bool HasState() const {
    return has_live_composition || started || terminated || owner_token != 0;
  }
};

struct CompositionAuthResult {
  bool allowed = false;
  bool dispatched = false;
  int32_t hr = kHResultOk;
};

inline bool IsTerminalCompositionFailure(int32_t hr) {
  switch (hr) {
  case kHResultTfDisconnected:
  case kHResultCoObjNotConnected:
  case kHResultRpcDisconnected:
  case kHResultTfInvalidPos:
  case kHResultHandle:
  case kHResultNoInterface:
    return true;
  default:
    return false;
  }
}

inline bool IsSynchronousLockRejected(int32_t request_hr, int32_t session_hr) {
  return request_hr == kHResultTfSynchronous ||
         (request_hr >= 0 && session_hr == kHResultTfSynchronous);
}

inline bool ShouldFallbackToAsync(int32_t request_hr, int32_t session_hr,
                                  const EditExecutionState &state) {
  if (!IsSynchronousLockRejected(request_hr, session_hr)) {
    return false;
  }
  return !state.execution_claimed && !state.started && !state.mutated && !state.completed &&
         !state.cancelled;
}

inline void CancelExecution(const std::shared_ptr<EditExecutionState> &state) {
  if (!state) {
    return;
  }
  state->cancelled = true;
  if (!state->execution_claimed && !state->started && !state->mutated) {
    state->active_attempt_id = 0;
  }
}

inline uint32_t ClassifyEditStatus(EditOp op, int32_t hr, bool started, bool mutated,
                                   bool dispatched_before_session,
                                   bool native_composition_owned) {
  (void)op;
  (void)started;
  if (hr == static_cast<int32_t>(kStatusCompositionConflict)) {
    return kStatusCompositionConflict;
  }
  if (hr == static_cast<int32_t>(kStatusCompositionRecoveryRequired)) {
    return kStatusCompositionRecoveryRequired;
  }
  if (hr >= 0) {
    return kStatusCommitted;
  }
  if (hr == kHResultCancelled) {
    return static_cast<uint32_t>(hr);
  }
  if (mutated || dispatched_before_session || native_composition_owned) {
    return static_cast<uint32_t>(hr);
  }
  return kStatusNotDispatched;
}

inline CompositionAuthResult CheckCompositionAuthorization(
    EditOp op, uint32_t request_owner, uint32_t request_process_id,
    const CompositionOwnershipSnapshot &comp) {
  if (op == EditOp::kCommit) {
    if (comp.HasState()) {
      const bool restart_recovery =
          comp.owner_process_id != 0 && request_process_id != 0 &&
          comp.owner_process_id != request_process_id;
      if (restart_recovery) {
        return {false, true, static_cast<int32_t>(kStatusCompositionRecoveryRequired)};
      }
      return {false, true, static_cast<int32_t>(kStatusCompositionConflict)};
    }
    return {true, false, kHResultOk};
  }

  if (request_owner == 0) {
    return {false, false, kHResultInvalidArg};
  }

  if (!comp.HasState()) {
    if (op == EditOp::kUpdate) {
      return {true, false, kHResultOk};
    }
    // Cancellation is complete when the target confirms there is no
    // composition. Finishing still requires a real write. This distinguishes
    // an empty target from a failed PostMessage that never reached TSF.
    return {false, false, op == EditOp::kCancel ? kHResultOk : kHResultAbort};
  }

  if (comp.owner_token == 0) {
    return {false, true, static_cast<int32_t>(kStatusCompositionConflict)};
  }

  const bool cross_process =
      comp.owner_process_id != 0 && request_process_id != 0 &&
      comp.owner_process_id != request_process_id;
  const bool owner_mismatch = comp.owner_token != request_owner || cross_process;

  if (op == EditOp::kUpdate && owner_mismatch && cross_process) {
    return {false, true, static_cast<int32_t>(kStatusCompositionRecoveryRequired)};
  }
  if (owner_mismatch && !(op == EditOp::kCancel && cross_process)) {
    return {false, true, static_cast<int32_t>(kStatusCompositionConflict)};
  }
  return {true, true, kHResultOk};
}

template <typename EditFn>
int32_t ExecuteSingleShotEditSession(EditExecutionState *state, uint32_t attempt_id,
                                     EditFn &&edit_fn) {
  if (state != nullptr) {
    if (state->execution_claimed) {
      return kHResultCancelled;
    }
    if (state->cancelled || Clock::now() >= state->deadline) {
      state->cancelled = true;
      state->execution_claimed = true;
      state->active_attempt_id = 0;
      state->result = kHResultCancelled;
      state->completed = true;
      return kHResultCancelled;
    }
    if (attempt_id != 0 && state->active_attempt_id != attempt_id) {
      return kHResultCancelled;
    }
    state->execution_claimed = true;
    state->started = true;
  }

  const int32_t hr = edit_fn();
  if (state != nullptr) {
    state->result = hr;
    state->completed = true;
  }
  return hr;
}

struct SessionDispatchOutcome {
  bool async_pending = false;
  int32_t hr = kHResultUnexpected;
};

template <typename SyncRequestFn, typename AsyncRequestFn>
SessionDispatchOutcome RequestSyncThenAsyncSession(
    const std::shared_ptr<EditExecutionState> &state, SyncRequestFn &&request_sync,
    AsyncRequestFn &&request_async) {
  if (!state) {
    return {false, kHResultUnexpected};
  }
  if (state->cancelled || Clock::now() >= state->deadline) {
    state->active_attempt_id = 0;
    return {false, kHResultCancelled};
  }

  auto resolve_completed = [](int32_t request_hr, int32_t session_hr,
                              const EditExecutionState &s) -> int32_t {
    if (request_hr < 0) {
      return request_hr;
    }
    if (s.result != kHResultOk) {
      return s.result;
    }
    if (session_hr < 0) {
      return session_hr;
    }
    return kHResultOk;
  };

  constexpr uint32_t kSyncAttemptId = 1;
  constexpr uint32_t kAsyncAttemptId = 2;

  state->active_attempt_id = kSyncAttemptId;
  int32_t sync_edit_result = kHResultOk;
  const int32_t sync_hr = request_sync(kSyncAttemptId, &sync_edit_result);

  if (state->completed) {
    state->active_attempt_id = 0;
    return {false, resolve_completed(sync_hr, sync_edit_result, *state)};
  }
  if (state->execution_claimed || state->started || state->mutated) {
    state->active_attempt_id = 0;
    if (sync_hr < 0) {
      return {false, sync_hr};
    }
    if (sync_edit_result < 0) {
      return {false, sync_edit_result};
    }
    return {false, kHResultUnexpected};
  }

  if (state->cancelled || Clock::now() >= state->deadline) {
    state->active_attempt_id = 0;
    return {false, kHResultCancelled};
  }

  if (ShouldFallbackToAsync(sync_hr, sync_edit_result, *state)) {
    state->active_attempt_id = kAsyncAttemptId;
    int32_t async_edit_result = kHResultOk;
    const int32_t async_hr = request_async(kAsyncAttemptId, &async_edit_result);

    if (state->completed) {
      state->active_attempt_id = 0;
      return {false, resolve_completed(async_hr, async_edit_result, *state)};
    }
    if (state->execution_claimed || state->started || state->mutated) {
      state->active_attempt_id = 0;
      if (async_hr < 0) {
        return {false, async_hr};
      }
      if (async_edit_result < 0) {
        return {false, async_edit_result};
      }
      return {false, kHResultUnexpected};
    }
    if (async_hr < 0) {
      state->active_attempt_id = 0;
      return {false, async_hr};
    }
    if (async_edit_result != kHResultTfAsync) {
      state->active_attempt_id = 0;
      return {false, async_edit_result < 0 ? async_edit_result : kHResultAbort};
    }
    if (state->cancelled || Clock::now() >= state->deadline) {
      state->active_attempt_id = 0;
      return {false, kHResultCancelled};
    }
    return {true, kHResultOk};
  }

  // Handle a non-standard host that queued the TF_ES_SYNC request asynchronously.
  if (sync_hr >= 0 && sync_edit_result == kHResultTfAsync) {
    if (state->cancelled || Clock::now() >= state->deadline) {
      state->active_attempt_id = 0;
      return {false, kHResultCancelled};
    }
    return {true, kHResultOk};
  }

  state->active_attempt_id = 0;
  if (sync_hr < 0) {
    return {false, sync_hr};
  }
  if (sync_edit_result < 0) {
    return {false, sync_edit_result};
  }
  if (state->cancelled || Clock::now() >= state->deadline) {
    return {false, kHResultCancelled};
  }
  // RequestEditSession reported success without invoking DoEditSession or
  // queuing an async session; never falsely report committed.
  return {false, kHResultAbort};
}

struct AcceptDecision {
  uint32_t reply;
  // Only a new request needs a posted message. Retransmissions poll the original.
  uint32_t generation;
};

struct RunStartDecision {
  uint32_t generation = 0;
  RequestIdentity request;
  std::shared_ptr<EditExecutionState> execution;
};

// All methods run on the TSF owner thread, including callbacks that pump window
// messages reentrantly. A submit never supersedes a queued or running edit.
class SubmitCoordinator {
public:
  AcceptDecision Accept(RequestIdentity incoming, bool composition_owned) {
    Collect(composition_owned);
    const uint32_t sender = incoming.composition_process_id;
    const uint32_t status = Lookup(incoming.token, sender);
    if (status == kStatusPending || (sender != 0 && status != kStatusUnknownToken)) {
      return {kStatusAccepted, 0};
    }
    if (execution_) {
      return {kStatusBusy, 0};
    }
    // OLS1 had no sender identity. A restarted legacy client starts at
    // token one again. Never acknowledge its next edit using a stale receipt.
    if (sender == 0) {
      legacy_receipt_ = {};
    }

    auto execution = std::make_shared<EditExecutionState>();
    if (++generation_ == 0) {
      ++generation_;
    }
    execution->token = incoming.token;
    execution->generation = generation_;
    execution->op = incoming.op;
    execution->deadline = Clock::now() + kQueueLimit;
    sender_ = incoming.composition_process_id;
    queued_ = std::move(incoming);
    execution_ = std::move(execution);
    phase_ = Phase::Queued;
    return {kStatusAccepted, generation_};
  }

  void OnInitialPostFailed(uint32_t generation) {
    if (phase_ == Phase::Queued && generation == generation_) {
      Clear();
    }
  }

  RunStartDecision TryBeginRun(uint32_t token, uint32_t generation) {
    if (phase_ != Phase::Queued || generation_ != generation || execution_->token != token) {
      return {};
    }
    if (Expired()) {
      Complete(static_cast<uint32_t>(kHResultCancelled));
      return {};
    }
    // Move the only queued copy of the text out before a COM callback can reenter.
    phase_ = Phase::Running;
    return {generation_, std::move(queued_), execution_};
  }

  void FinishRun(const RunStartDecision &run, int32_t hr, bool async_pending,
                 bool dispatched_before_session, bool composition_owned) {
    if (phase_ != Phase::Running || execution_ != run.execution) {
      return; // Deactivated during a COM callback.
    }
    if (async_pending && !execution_->completed && !execution_->cancelled && hr >= 0) {
      phase_ = Phase::AwaitingCallback;
      return;
    }
    if (execution_->cancelled && !execution_->completed) {
      hr = kHResultCancelled;
    } else if (execution_->completed && hr >= 0) {
      hr = execution_->result;
    }
    Complete(Status(hr, dispatched_before_session, composition_owned));
  }

  uint32_t Query(uint32_t token, uint32_t sender, bool composition_owned) {
    Collect(composition_owned);
    return Lookup(token, sender);
  }

  void ResetAll() {
    Clear();
    receipts_ = {};
    legacy_receipt_ = {};
    next_receipt_ = 0;
  }

private:
  enum class Phase { Idle, Queued, Running, AwaitingCallback };
  struct Receipt {
    uint32_t token = 0;
    uint32_t sender = 0;
    uint32_t status = kStatusUnknownToken;
  };

  bool Expired() const {
    return !execution_->execution_claimed && Clock::now() >= execution_->deadline;
  }

  uint32_t Status(int32_t hr, bool dispatched, bool owned) const {
    return ClassifyEditStatus(execution_->op, hr, execution_->started, execution_->mutated,
                              dispatched || execution_->composition_owned_at_start, owned);
  }

  void Collect(bool composition_owned) {
    if (phase_ == Phase::AwaitingCallback && execution_->completed) {
      Complete(Status(execution_->result, false, composition_owned));
    } else if ((phase_ == Phase::Queued || phase_ == Phase::AwaitingCallback) && Expired()) {
      Complete(static_cast<uint32_t>(kHResultCancelled));
    }
  }

  uint32_t Lookup(uint32_t token, uint32_t sender) const {
    if (execution_ && execution_->token == token && sender_ == sender) {
      return kStatusPending;
    }
    if (sender == 0) {
      return token == legacy_receipt_.token ? legacy_receipt_.status : kStatusUnknownToken;
    }
    for (const auto &entry : receipts_) {
      if (entry.token == token && entry.sender == sender) {
        return entry.status;
      }
    }
    return kStatusUnknownToken;
  }

  void Complete(uint32_t status) {
    const Receipt receipt{execution_->token, sender_, status};
    if (sender_ == 0) {
      legacy_receipt_ = receipt;
    } else {
      receipts_[next_receipt_] = receipt;
      next_receipt_ = (next_receipt_ + 1) % receipts_.size();
    }
    Clear();
  }

  void Clear() {
    if (execution_ && !execution_->completed) {
      CancelExecution(execution_);
    }
    execution_.reset();
    queued_ = {};
    phase_ = Phase::Idle;
  }

  Phase phase_ = Phase::Idle;
  uint32_t generation_ = 0;
  uint32_t sender_ = 0;
  RequestIdentity queued_;
  std::shared_ptr<EditExecutionState> execution_;
  // The TSF DLL lives inside another application. Never retain transcript
  // bodies, ranges or window handles to answer a late result query.
  Receipt legacy_receipt_{};
  std::array<Receipt, 64> receipts_{};
  size_t next_receipt_ = 0;
};

} // namespace openless_tsf
