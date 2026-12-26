#ifdef NDEBUG
#undef NDEBUG
#endif
#ifdef _WIN32
#include <windows.h>
#endif
#include "../src/tsf_session_state.h"

#include <cassert>
#include <cstdio>
#include <iostream>
#include <string>

namespace {

using namespace openless_tsf;

RequestIdentity MakeCommit(uint32_t token, std::wstring text, uint32_t pid = 1001,
                           uint64_t hwnd = 0x1234, bool legacy = false) {
  RequestIdentity req;
  req.token = token;
  req.op = EditOp::kCommit;
  req.composition_owner = 0;
  req.composition_process_id = legacy ? 0 : pid;
  req.target_window = legacy ? 0 : hwnd;
  req.text = std::move(text);
  return req;
}

RequestIdentity MakeCompositionReq(uint32_t token, EditOp op, uint32_t owner, uint32_t pid,
                                   std::wstring text, uint64_t hwnd = 0x1234) {
  RequestIdentity req;
  req.token = token;
  req.op = op;
  req.composition_owner = owner;
  req.composition_process_id = pid;
  req.target_window = hwnd;
  req.text = std::move(text);
  return req;
}

void TestSyncCommitSingleExecutionAndMultilineIdentity() {
  SubmitCoordinator coordinator;
  // Exact 99-char multiline payload (with LF and CRLF) must survive intact and execute once.
  const std::wstring multiline_99 =
      L"line one 01234567890123456789012\n"
      L"line two 0123456789012345678901\r\n"
      L"line three 0123456789012345678901";
  assert(multiline_99.size() == 99);

  const auto req = MakeCommit(10, multiline_99);
  const auto accept = coordinator.Accept(req, false);
  assert(accept.generation != 0);
  assert(accept.generation != 0);
  assert(coordinator.Query(10, 1001, false) == kStatusPending);

  const auto start = coordinator.TryBeginRun(10, accept.generation);
  assert(start.execution);
  assert(start.request.text == multiline_99);

  int executions = 0;
  int async_requests = 0;
  const auto outcome = RequestSyncThenAsyncSession(
      start.execution,
      [&](uint32_t attempt_id, int32_t *session_hr) {
        *session_hr = ExecuteSingleShotEditSession(start.execution.get(), attempt_id, [&]() {
          ++executions;
          start.execution->mutated = true;
          return kHResultOk;
        });
        return kHResultOk;
      },
      [&](uint32_t, int32_t *) {
        ++async_requests;
        return kHResultOk;
      });

  assert(!outcome.async_pending);
  assert(outcome.hr == kHResultOk);
  assert(executions == 1);
  assert(async_requests == 0);

  coordinator.FinishRun(start, outcome.hr, outcome.async_pending, false, false);

  // Last-result polling remains stable across repeated queries.
  assert(coordinator.Query(10, 1001, false) == kStatusCommitted);
  assert(coordinator.Query(10, 1001, false) == kStatusCommitted);
  assert(coordinator.Query(11, 1001, false) == kStatusUnknownToken);
}

void TestSyncToAsyncFallbackOnlyWhenLockRejectedBeforeExecution() {
  // Case A: Lock rejected (S_OK + TF_E_SYNCHRONOUS) and execution never began -> fallback allowed.
  {
    SubmitCoordinator coordinator;
    const auto req = MakeCommit(20, L"word async commit\nsecond line");
    const auto accept = coordinator.Accept(req, false);
    const auto start = coordinator.TryBeginRun(20, accept.generation);
    assert(start.execution);

    int sync_calls = 0;
    int async_calls = 0;
    int edit_runs = 0;
    uint32_t captured_sync_attempt = 0;
    uint32_t captured_async_attempt = 0;

    const auto outcome = RequestSyncThenAsyncSession(
        start.execution,
        [&](uint32_t attempt_id, int32_t *session_hr) {
          ++sync_calls;
          captured_sync_attempt = attempt_id;
          *session_hr = kHResultTfSynchronous;
          return kHResultOk;
        },
        [&](uint32_t attempt_id, int32_t *session_hr) {
          ++async_calls;
          captured_async_attempt = attempt_id;
          *session_hr = kHResultTfAsync;
          return kHResultOk;
        });

    assert(sync_calls == 1);
    assert(async_calls == 1);
    assert(outcome.async_pending);
    assert(outcome.hr == kHResultOk);

    coordinator.FinishRun(start, outcome.hr,
                          outcome.async_pending, false, false);
    assert(coordinator.Query(20, 1001, false) == kStatusPending);

    // Even if a rogue host invokes the superseded sync attempt later, it is blocked
    // without poisoning the pending async attempt.
    const int32_t rogue_sync_hr = ExecuteSingleShotEditSession(
        start.execution.get(), captured_sync_attempt, [&]() {
          ++edit_runs;
          return kHResultOk;
        });
    assert(rogue_sync_hr == kHResultCancelled);
    assert(edit_runs == 0);
    assert(coordinator.Query(20, 1001, false) == kStatusPending);

    // The queued async attempt runs once and completes cleanly.
    const int32_t async_hr = ExecuteSingleShotEditSession(
        start.execution.get(), captured_async_attempt, [&]() {
          ++edit_runs;
          start.execution->mutated = true;
          return kHResultOk;
        });
    assert(async_hr == kHResultOk);
    assert(edit_runs == 1);

    // Duplicate DoEditSession callback on the same async session is ignored and preserves result.
    const int32_t dup_hr = ExecuteSingleShotEditSession(
        start.execution.get(), captured_async_attempt, [&]() {
          ++edit_runs;
          return kHResultFail;
        });
    assert(dup_hr == kHResultCancelled);
    assert(edit_runs == 1);
    assert(start.execution->result == kHResultOk);

    assert(coordinator.Query(20, 1001, false) == kStatusCommitted);
    assert(coordinator.Query(20, 1001, false) == kStatusCommitted);
  }

  // Case B: Direct TF_E_SYNCHRONOUS return value (request_hr) before execution -> fallback allowed.
  {
    auto exec = std::make_shared<EditExecutionState>();
    int async_calls = 0;
    const auto outcome = RequestSyncThenAsyncSession(
        exec,
        [&](uint32_t, int32_t *session_hr) {
          *session_hr = kHResultOk;
          return kHResultTfSynchronous;
        },
        [&](uint32_t, int32_t *session_hr) {
          ++async_calls;
          *session_hr = kHResultTfAsync;
          return kHResultOk;
        });
    assert(async_calls == 1);
    assert(outcome.async_pending);
  }

  // Case C: Execution ALREADY began and mutated, then returned TF_E_SYNCHRONOUS -> NO async fallback!
  {
    SubmitCoordinator coordinator;
    const auto req = MakeCommit(21, L"must not duplicate");
    const auto accept = coordinator.Accept(req, false);
    const auto start = coordinator.TryBeginRun(21, accept.generation);
    assert(start.execution);

    int edit_runs = 0;
    int async_calls = 0;
    const auto outcome = RequestSyncThenAsyncSession(
        start.execution,
        [&](uint32_t attempt_id, int32_t *session_hr) {
          *session_hr = ExecuteSingleShotEditSession(start.execution.get(), attempt_id, [&]() {
            ++edit_runs;
            start.execution->mutated = true;
            return kHResultTfSynchronous;
          });
          return kHResultOk;
        },
        [&](uint32_t, int32_t *) {
          ++async_calls;
          return kHResultOk;
        });

    assert(edit_runs == 1);
    assert(async_calls == 0);
    assert(!outcome.async_pending);
    assert(outcome.hr == kHResultTfSynchronous);

    coordinator.FinishRun(start, outcome.hr,
                          outcome.async_pending, false, false);
    // Partial edit failed with TF_E_SYNCHRONOUS; must never be downgraded to NotDispatched.
    assert(coordinator.Query(21, 1001, false) == static_cast<uint32_t>(kHResultTfSynchronous));
  }

  // Case D: Execution began (even before mutation) and returned TF_E_SYNCHRONOUS -> NO async fallback!
  {
    auto exec = std::make_shared<EditExecutionState>();
    int edit_runs = 0;
    int async_calls = 0;
    const auto outcome = RequestSyncThenAsyncSession(
        exec,
        [&](uint32_t attempt_id, int32_t *session_hr) {
          *session_hr = ExecuteSingleShotEditSession(exec.get(), attempt_id, [&]() {
            ++edit_runs;
            return kHResultTfSynchronous;
          });
          return kHResultOk;
        },
        [&](uint32_t, int32_t *) {
          ++async_calls;
          return kHResultOk;
        });
    assert(edit_runs == 1);
    assert(async_calls == 0);
    assert(!outcome.async_pending);
    assert(outcome.hr == kHResultTfSynchronous);
  }

  // Case E: Non-standard host queues TF_ES_SYNC asynchronously (S_OK + TF_S_ASYNC) -> wait async, never commit early.
  {
    auto exec = std::make_shared<EditExecutionState>();
    int async_calls = 0;
    uint32_t sync_attempt = 0;
    const auto outcome = RequestSyncThenAsyncSession(
        exec,
        [&](uint32_t attempt_id, int32_t *session_hr) {
          sync_attempt = attempt_id;
          *session_hr = kHResultTfAsync;
          return kHResultOk;
        },
        [&](uint32_t, int32_t *) {
          ++async_calls;
          return kHResultOk;
        });
    assert(async_calls == 0);
    assert(outcome.async_pending);
    assert(!exec->completed);

    int runs = 0;
    assert(ExecuteSingleShotEditSession(exec.get(), sync_attempt, [&]() {
             ++runs;
             exec->mutated = true;
             return kHResultOk;
           }) == kHResultOk);
    assert(runs == 1);
    assert(exec->completed);
  }

  // Case F: Host returns S_OK + S_OK without invoking DoEditSession -> never falsely committed, disarmed.
  {
    auto exec = std::make_shared<EditExecutionState>();
    uint32_t sync_attempt = 0;
    const auto outcome = RequestSyncThenAsyncSession(
        exec,
        [&](uint32_t attempt_id, int32_t *session_hr) {
          sync_attempt = attempt_id;
          *session_hr = kHResultOk;
          return kHResultOk;
        },
        [&](uint32_t, int32_t *) { return kHResultFail; });
    assert(!outcome.async_pending);
    assert(outcome.hr == kHResultAbort);
    assert(ClassifyEditStatus(EditOp::kCommit, outcome.hr, exec->started, exec->mutated, false,
                              false) == kStatusNotDispatched);

    int late_runs = 0;
    assert(ExecuteSingleShotEditSession(exec.get(), sync_attempt, [&]() {
             ++late_runs;
             return kHResultOk;
           }) == kHResultCancelled);
    assert(late_runs == 0);
  }

  // Case G: TF_ES_ASYNC executes synchronously inside RequestEditSession -> resolves immediately.
  {
    auto exec = std::make_shared<EditExecutionState>();
    int runs = 0;
    const auto outcome = RequestSyncThenAsyncSession(
        exec,
        [&](uint32_t, int32_t *session_hr) {
          *session_hr = kHResultTfSynchronous;
          return kHResultOk;
        },
        [&](uint32_t attempt_id, int32_t *session_hr) {
          *session_hr = ExecuteSingleShotEditSession(exec.get(), attempt_id, [&]() {
            ++runs;
            exec->mutated = true;
            return kHResultOk;
          });
          return kHResultOk;
        });
    assert(runs == 1);
    assert(!outcome.async_pending);
    assert(outcome.hr == kHResultOk);
  }
}

void TestReplayProtectionBoundToRequestIdentityAndLastResultPolling() {
  SubmitCoordinator coordinator;
  const auto first = MakeCommit(100, L"first\nrequest", 5001);
  const auto pending = coordinator.Accept(first, false);
  assert(pending.reply == kStatusAccepted && pending.generation != 0);
  assert(coordinator.Accept(first, false).generation == 0);
  assert(coordinator.Query(100, 5002, false) == kStatusUnknownToken);

  auto second = MakeCommit(100, L"next request", 5002);
  assert(coordinator.Accept(second, false).reply == kStatusBusy);
  const auto run = coordinator.TryBeginRun(100, pending.generation);
  assert(run.execution);
  assert(!coordinator.TryBeginRun(100, pending.generation).execution);
  run.execution->active_attempt_id = 1;
  const auto result = ExecuteSingleShotEditSession(run.execution.get(), 1, [&]() {
    run.execution->mutated = true;
    assert(coordinator.Accept(first, false).generation == 0);
    assert(coordinator.Accept(second, false).reply == kStatusBusy);
    assert(!run.execution->cancelled);
    return kHResultFail;
  });
  coordinator.FinishRun(run, result, false, false, false);
  assert(coordinator.Query(100, 5001, false) == static_cast<uint32_t>(kHResultFail));

  // A new process can reuse a token. Replies remain bound to the original sender.
  auto next = coordinator.Accept(second, false);
  assert(next.generation != 0 && next.generation != pending.generation);
  assert(!coordinator.TryBeginRun(100, pending.generation).execution);
  assert(coordinator.Query(100, 5002, false) == kStatusPending);
  assert(coordinator.Query(100, 5001, false) == static_cast<uint32_t>(kHResultFail));
  coordinator.OnInitialPostFailed(next.generation);
  assert(coordinator.Query(100, 5002, false) == kStatusUnknownToken);
  assert(coordinator.Query(100, 5001, false) == static_cast<uint32_t>(kHResultFail));

  // The first accepted (sender, token) wins even if retry text differs.
  assert(coordinator.Accept(MakeCommit(100, L"different", 5001), false).generation == 0);
  next = coordinator.Accept(second, false);
  auto run2 = coordinator.TryBeginRun(100, next.generation);
  assert(run2.execution);
  run2.execution->active_attempt_id = 1;
  ExecuteSingleShotEditSession(run2.execution.get(), 1, []() { return kHResultOk; });
  coordinator.FinishRun(run2, kHResultOk, false, false, false);
  assert(coordinator.Query(100, 5002, false) == kStatusCommitted);
  assert(coordinator.Query(100, 5001, false) == static_cast<uint32_t>(kHResultFail));
  for (uint32_t token = 1; token < 12; ++token) {
    const auto accepted = coordinator.Accept(MakeCommit(token, std::wstring(70000, L'x')), false);
    auto edit = coordinator.TryBeginRun(token, accepted.generation);
    coordinator.FinishRun(edit, kHResultAbort, false, false, false);
  }
  assert(coordinator.Accept(first, false).generation == 0);
  assert(coordinator.Query(100, 5002, false) == kStatusCommitted);
}

void TestCancellationAndReentrancyPreservePartialEditSafety() {
  SubmitCoordinator coordinator;
  const auto update = MakeCompositionReq(201, EditOp::kUpdate, 7, 9, L"partial");
  const auto contender = MakeCommit(202, L"unrelated", 9);
  const auto accepted = coordinator.Accept(update, true);
  auto run = coordinator.TryBeginRun(201, accepted.generation);
  assert(run.execution);
  run.execution->active_attempt_id = 2;
  coordinator.FinishRun(run, kHResultOk, true, true, true);
  assert(coordinator.Accept(contender, true).reply == kStatusBusy);
  assert(!run.execution->cancelled);
  const auto hr = ExecuteSingleShotEditSession(run.execution.get(), 2, [&]() {
    assert(coordinator.Accept(contender, true).reply == kStatusBusy);
    assert(coordinator.Query(201, 9, true) == kStatusPending);
    assert(!run.execution->cancelled);
    run.execution->mutated = true;
    return kHResultOk;
  });
  assert(hr == kHResultOk);
  assert(coordinator.Query(201, 9, true) == kStatusCommitted);

  auto edit = coordinator.Accept(contender, false);
  auto cancelled = coordinator.TryBeginRun(202, edit.generation);
  cancelled.execution->active_attempt_id = 2;
  CancelExecution(cancelled.execution);
  coordinator.FinishRun(cancelled, kHResultOk, true, false, false);
  assert(coordinator.Query(202, 9, false) == static_cast<uint32_t>(kHResultCancelled));

  edit = coordinator.Accept(MakeCommit(203, L"delayed", 9), false);
  auto delayed = coordinator.TryBeginRun(203, edit.generation);
  delayed.execution->active_attempt_id = 2;
  coordinator.FinishRun(delayed, kHResultOk, true, false, false);
  delayed.execution->deadline = Clock::now();
  assert(coordinator.Query(203, 9, false) == static_cast<uint32_t>(kHResultCancelled));
  int writes = 0;
  assert(ExecuteSingleShotEditSession(delayed.execution.get(), 2, [&]() {
           ++writes;
           return kHResultOk;
         }) == kHResultCancelled);
  assert(writes == 0);

  // A success return without a callback or TF_S_ASYNC cannot authorize a late edit.
  auto state = std::make_shared<EditExecutionState>();
  auto refused = RequestSyncThenAsyncSession(state,
      [](uint32_t, int32_t *) { return kHResultTfSynchronous; },
      [](uint32_t, int32_t *) { return kHResultOk; });
  assert(!refused.async_pending && refused.hr == kHResultAbort);
  assert(ExecuteSingleShotEditSession(state.get(), 2, [&]() {
           ++writes;
           return kHResultOk;
         }) == kHResultCancelled);
  assert(writes == 0);
  coordinator.ResetAll();
  assert(coordinator.Query(201, 9, false) == kStatusUnknownToken);
}

void TestCompositionOwnershipAndTerminalFailureClassification() {
  const CompositionOwnershipSnapshot empty{};
  const CompositionOwnershipSnapshot live_owner_a{true, true, false, 42, 9001};
  const CompositionOwnershipSnapshot terminated_owner_a{false, true, true, 42, 9001};

  // Plain commit: allowed when empty, conflicts same process, recovery required cross-process.
  {
    const auto ok = CheckCompositionAuthorization(EditOp::kCommit, 0, 9001, empty);
    assert(ok.allowed);

    const auto conflict = CheckCompositionAuthorization(EditOp::kCommit, 0, 9001, live_owner_a);
    assert(!conflict.allowed && conflict.dispatched &&
           conflict.hr == static_cast<int32_t>(kStatusCompositionConflict));

    const auto recovery = CheckCompositionAuthorization(EditOp::kCommit, 0, 9002, live_owner_a);
    assert(!recovery.allowed && recovery.dispatched &&
           recovery.hr == static_cast<int32_t>(kStatusCompositionRecoveryRequired));
  }

  // Update: starts on empty, allowed for owner, conflicts same-process other owner, recovery cross-process.
  {
    assert(CheckCompositionAuthorization(EditOp::kUpdate, 42, 9001, empty).allowed);
    assert(CheckCompositionAuthorization(EditOp::kUpdate, 42, 9001, live_owner_a).allowed);

    const auto other_same_proc =
        CheckCompositionAuthorization(EditOp::kUpdate, 43, 9001, live_owner_a);
    assert(!other_same_proc.allowed && other_same_proc.dispatched &&
           other_same_proc.hr == static_cast<int32_t>(kStatusCompositionConflict));

    const auto other_proc = CheckCompositionAuthorization(EditOp::kUpdate, 43, 9002, live_owner_a);
    assert(!other_proc.allowed && other_proc.dispatched &&
           other_proc.hr == static_cast<int32_t>(kStatusCompositionRecoveryRequired));

    // Even if owner token collides across restarted process, require recovery.
    const auto colliding_owner_other_proc =
        CheckCompositionAuthorization(EditOp::kUpdate, 42, 9002, live_owner_a);
    assert(!colliding_owner_other_proc.allowed && colliding_owner_other_proc.dispatched &&
           colliding_owner_other_proc.hr ==
               static_cast<int32_t>(kStatusCompositionRecoveryRequired));
  }

  // Finish: pre-dispatch abort on empty, allowed only for owner (live or terminated), never another owner/process.
  {
    const auto no_comp = CheckCompositionAuthorization(EditOp::kFinish, 42, 9001, empty);
    assert(!no_comp.allowed && !no_comp.dispatched && no_comp.hr == kHResultAbort);

    assert(CheckCompositionAuthorization(EditOp::kFinish, 42, 9001, live_owner_a).allowed);
    assert(CheckCompositionAuthorization(EditOp::kFinish, 42, 9001, terminated_owner_a).allowed);

    const auto other_owner = CheckCompositionAuthorization(EditOp::kFinish, 43, 9001, live_owner_a);
    assert(!other_owner.allowed && other_owner.dispatched &&
           other_owner.hr == static_cast<int32_t>(kStatusCompositionConflict));

    const auto other_proc = CheckCompositionAuthorization(EditOp::kFinish, 42, 9002, live_owner_a);
    assert(!other_proc.allowed && other_proc.dispatched &&
           other_proc.hr == static_cast<int32_t>(kStatusCompositionConflict));
  }

  // A verified empty target has already met the cancel postcondition.
  {
    const auto no_comp = CheckCompositionAuthorization(EditOp::kCancel, 42, 9001, empty);
    assert(!no_comp.allowed && !no_comp.dispatched && no_comp.hr == kHResultOk);
    assert(ClassifyEditStatus(EditOp::kCancel, no_comp.hr, false, false, false, false) ==
           kStatusCommitted);

    assert(CheckCompositionAuthorization(EditOp::kCancel, 42, 9001, live_owner_a).allowed);
    assert(CheckCompositionAuthorization(EditOp::kCancel, 99, 9002, live_owner_a).allowed);

    const auto other_same_proc =
        CheckCompositionAuthorization(EditOp::kCancel, 43, 9001, live_owner_a);
    assert(!other_same_proc.allowed && other_same_proc.dispatched &&
           other_same_proc.hr == static_cast<int32_t>(kStatusCompositionConflict));
  }

  // Terminal vs transient failure classification.
  assert(IsTerminalCompositionFailure(kHResultTfDisconnected));
  assert(IsTerminalCompositionFailure(kHResultCoObjNotConnected));
  assert(IsTerminalCompositionFailure(kHResultRpcDisconnected));
  assert(IsTerminalCompositionFailure(kHResultTfInvalidPos));
  assert(IsTerminalCompositionFailure(kHResultHandle));
  assert(IsTerminalCompositionFailure(kHResultNoInterface));

  assert(!IsTerminalCompositionFailure(kHResultOk));
  assert(!IsTerminalCompositionFailure(kHResultTfSynchronous));
  assert(!IsTerminalCompositionFailure(kHResultFail));
  assert(!IsTerminalCompositionFailure(kHResultOutOfMemory));
  assert(!IsTerminalCompositionFailure(kHResultCancelled));
}

void TestFinishAndCancelAsyncCompletionPreservedAcrossSubsequentAccept() {
  SubmitCoordinator coordinator;
  const auto finish_req =
      MakeCompositionReq(300, EditOp::kFinish, 77, 9001, L"final multiline\ntext");
  const auto a_finish = coordinator.Accept(finish_req, true);
  assert(a_finish.generation != 0);

  const auto start = coordinator.TryBeginRun(300, a_finish.generation);
  assert(start.execution);
  start.execution->composition_owned_at_start = true;

  uint32_t async_attempt = 0;
  const auto outcome = RequestSyncThenAsyncSession(
      start.execution,
      [&](uint32_t, int32_t *session_hr) {
        *session_hr = kHResultTfSynchronous;
        return kHResultOk;
      },
      [&](uint32_t attempt_id, int32_t *session_hr) {
        async_attempt = attempt_id;
        *session_hr = kHResultTfAsync;
        return kHResultOk;
      });
  assert(outcome.async_pending);
  coordinator.FinishRun(start, outcome.hr, true, true,
                        true);

  // Async finish completes before caller polls Query(300).
  int finish_runs = 0;
  assert(ExecuteSingleShotEditSession(start.execution.get(), async_attempt, [&]() {
           ++finish_runs;
           start.execution->mutated = true;
           return kHResultOk;
         }) == kHResultOk);
  assert(finish_runs == 1);

  // Replay arriving right after async completion recognizes the same receipt
  // without re-posting or re-executing, preserving Query(300) == kStatusCommitted.
  assert(coordinator.Accept(finish_req, false).generation == 0);

  // Even if another request arrives before Query(300), Accept archives req 300's result.
  const auto next_req = MakeCommit(301, L"next dictation");
  const auto a_next = coordinator.Accept(next_req, false);
  assert(a_next.generation != 0);
  assert(coordinator.Query(300, 9001, false) == kStatusCommitted);
  assert(coordinator.Query(301, 1001, false) == kStatusPending);

  // Replaying finish_req does not re-execute or disturb next_req.
  assert(coordinator.Accept(finish_req, false).generation == 0);
  assert(coordinator.Query(300, 9001, false) == kStatusCommitted);
  assert(coordinator.Query(301, 1001, false) == kStatusPending);

  coordinator.OnInitialPostFailed(a_next.generation);

  // Cancel async failure with stale reset still reports failed HRESULT, never NotDispatched.
  const auto cancel_req = MakeCompositionReq(302, EditOp::kCancel, 78, 9001, L"");
  const auto a_cancel = coordinator.Accept(cancel_req, true);
  const auto start_cancel = coordinator.TryBeginRun(302, a_cancel.generation);
  start_cancel.execution->composition_owned_at_start = true;
  uint32_t cancel_attempt = 0;
  const auto cancel_outcome = RequestSyncThenAsyncSession(
      start_cancel.execution,
      [&](uint32_t, int32_t *session_hr) {
        *session_hr = kHResultTfSynchronous;
        return kHResultOk;
      },
      [&](uint32_t attempt_id, int32_t *session_hr) {
        cancel_attempt = attempt_id;
        *session_hr = kHResultTfAsync;
        return kHResultOk;
      });
  assert(cancel_outcome.async_pending);
  coordinator.FinishRun(start_cancel, cancel_outcome.hr, true, true, true);
  assert(ExecuteSingleShotEditSession(start_cancel.execution.get(), cancel_attempt, [&]() {
           return kHResultTfDisconnected;
         }) == kHResultTfDisconnected);
  // Stale composition was released on terminal failure (native_composition_owned == false now),
  // yet Query(302) must still return TF_E_DISCONNECTED rather than NotDispatched.
  assert(coordinator.Query(302, 9001, false) == static_cast<uint32_t>(kHResultTfDisconnected));
}

void TestLegacyRestartAndExpiryDuringSyncRequest() {
  SubmitCoordinator coordinator;
  for (const auto *text : {L"old process", L"new process"}) {
    const auto legacy = MakeCommit(1, text, 0, 0, true);
    const auto accepted = coordinator.Accept(legacy, false);
    assert(accepted.generation != 0);
    assert(coordinator.Accept(legacy, false).generation == 0);
    const auto run = coordinator.TryBeginRun(1, accepted.generation);
    assert(run.execution && run.request.text == text);
    assert(coordinator.Query(1, 0, false) == kStatusPending);
    coordinator.FinishRun(run, kHResultOk, false, false, false);
    assert(coordinator.Query(1, 0, false) == kStatusCommitted);
  }

  auto state = std::make_shared<EditExecutionState>();
  const auto result = RequestSyncThenAsyncSession(
      state,
      [&](uint32_t, int32_t *session_hr) {
        state->deadline = Clock::now();
        *session_hr = kHResultTfSynchronous;
        return kHResultOk;
      },
      [](uint32_t, int32_t *) {
        assert(false && "expired edit must never be enqueued");
        return kHResultOk;
      });
  assert(!result.async_pending && result.hr == kHResultCancelled);
  assert(state->active_attempt_id == 0);
}

} // namespace

int main() {
  TestLegacyRestartAndExpiryDuringSyncRequest();
  TestSyncCommitSingleExecutionAndMultilineIdentity();
  TestSyncToAsyncFallbackOnlyWhenLockRejectedBeforeExecution();
  TestReplayProtectionBoundToRequestIdentityAndLastResultPolling();
  TestCancellationAndReentrancyPreservePartialEditSafety();
  TestCompositionOwnershipAndTerminalFailureClassification();
  TestFinishAndCancelAsyncCompletionPreservedAcrossSubsequentAccept();
  std::cout << "openless_tsf_session_state_test: all tests passed\n";
  return 0;
}
