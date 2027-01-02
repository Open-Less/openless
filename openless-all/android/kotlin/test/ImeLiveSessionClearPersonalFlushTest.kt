package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * Pure fake-native regression for the clear-learning false-success path.
 *
 * The fake native layer is fully controllable: it can make the
 * `clear_rank32_learning` command emit a `rejected` / `rank32_persistence_failure`
 * event, and it can make the independent `flush_personal` operation reply ok or
 * fail. No Gradle runner, device, real user data, recording, or clipboard data
 * is involved; the session is driven through its real public entry points with
 * a fake editor port and a fake decoder.
 *
 * Assertions:
 *  - flush_personal ok AND no rejection => success callback fires exactly once.
 *  - rejected / rank32_persistence_failure event => success callback never
 *    fires (the persisted clear request stays unconsumed) and flush_personal
 *    is not even attempted.
 *  - flush_personal failure => success callback never fires, the request is
 *    retained, and there is exactly one flush attempt (no auto-retry/resend:
 *    no second flush, and the clear commands are dispatched exactly once).
 */
class ImeLiveSessionClearPersonalFlushTest {

    /** Controllable fake native host. Records every dispatch command name and
     *  every flush_personal attempt so tests can prove "no auto-retry/resend". */
    private class FakeNative(
        @Volatile var flushOk: Boolean = true,
        @Volatile var clearEvent: String? = null,
        val failingCommand: String = "clear_rank32_learning",
    ) {
        val dispatchCommands = java.util.Collections.synchronizedList(mutableListOf<String>())
        val flushAttempts = AtomicInteger(0)
        private var handleSeq = 0

        val fn: (String, String, String) -> String = { op, handle, payload ->
            when (op) {
                "create" -> JSONObject().put("ok", true).put("handle", "7").toString()
                "capabilities" -> JSONObject().put("ok", true)
                    .put("android_full_pinyin_v1", false)
                    .put("rank", JSONObject().put("native_pinyin_ready", false)).toString()
                "flush_personal" -> {
                    flushAttempts.incrementAndGet()
                    if (flushOk) "{\"ok\":true}"
                    else "{\"ok\":false,\"error\":\"personal_flush_failed\"}"
                }
                "destroy" -> "{\"ok\":true}"
                "state" -> "{\"ok\":true}"
                "dispatch", "dispatch_revoked" -> {
                    val command = JSONObject(payload).getJSONObject("command").optString("command")
                    dispatchCommands.add(command)
                    val events = JSONArray()
                    if (command == failingCommand && clearEvent != null) {
                        events.put(if (clearEvent == "unknown") JSONObject().put("event", "state").put("phase", "outcome_unknown")
                            else JSONObject().put("event", clearEvent))
                    }
                    JSONObject().put("ok", true)
                        .put("response", JSONObject().put("events", events).toString()).toString()
                }
                else -> "{\"ok\":true}"
            }
        }

        fun clearCommandCount(name: String): Int =
            dispatchCommands.count { it == name }
    }

    private class FakeEditorPort : ImeLivePort {
        var version = 1L
        override fun capture(): CompletableFuture<ImeLiveSnapshot?> =
            CompletableFuture.completedFuture(snapshot())
        override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean):
            CompletableFuture<ImeLiveReceipt> =
            CompletableFuture.completedFuture(ImeLiveReceipt("not_applied", snapshot(), ""))
        override fun legacyBackspace(): CompletableFuture<Unit> =
            CompletableFuture.completedFuture(Unit)
        private fun snapshot(): ImeLiveSnapshot = ImeLiveSnapshot(
            JSONObject().put("editor", "10").put("document_revision", version.toString())
                .put("selection", JSONObject().put("start", 0).put("end", 0))
                .put("field", "normal").put("verified", true)
                .put("composing_region", false).put("document", ""), "", "")
    }

    private class FakeDecoder : ImeLiveDecoder {
        override fun decode(raw: String): CompletableFuture<List<String>> =
            CompletableFuture.completedFuture(emptyList())
        override fun predict(before: String): CompletableFuture<List<String>> =
            CompletableFuture.completedFuture(emptyList())
    }

    private class Rig(native: FakeNative) {
        val hints = LinkedBlockingQueue<String>()
        val done = AtomicBoolean(false)
        val doneCount = AtomicInteger(0)
        val started = CountDownLatch(1)
        val model = ImeLiveSession(native.fn, FakeEditorPort(), FakeDecoder(),
            render = { _, _, hint -> hints.offer(hint) },
            exited = {},
            // requireNativeFullPinyin=false keeps the fake path off the real packs.
            requireNativeFullPinyin = false)

        init {
            model.start(JSONObject().put("dataset", "11").put("replica", "auto").toString())
        }

        fun awaitHintContaining(fragment: String): String {
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            var seen = ""
            while (System.nanoTime() < deadline) {
                val hint = hints.poll(100, TimeUnit.MILLISECONDS) ?: continue
                seen = hint
                if (hint.contains(fragment)) return hint
            }
            error("hint timeout waiting for '$fragment'; last='$seen'")
        }

        fun awaitDoneCount(expected: Int) {
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            while (System.nanoTime() < deadline) {
                if (doneCount.get() == expected) return
                Thread.sleep(10)
            }
            error("doneCount timeout; expected=$expected actual=${doneCount.get()}")
        }

        fun requestClear() {
            model.clearPersonal {
                doneCount.incrementAndGet()
                done.set(true)
            }
        }

        fun close() { model.close().get(5, TimeUnit.SECONDS) }
    }

    @Test fun flushOkAndNoRejectionInvokesSuccessCallbackOnce() {
        val native = FakeNative(flushOk = true, clearEvent = null)
        val rig = Rig(native)
        try {
            rig.requestClear()
            rig.awaitHintContaining("已清除")
            rig.awaitDoneCount(1)
            assertEquals(1, rig.doneCount.get())
            assertEquals(1, native.flushAttempts.get())
            assertEquals(1, native.clearCommandCount("clear_rank32_learning"))
            assertEquals(1, native.clearCommandCount("delete_all_learning"))
        } finally { rig.close() }
    }

    @Test fun rejectedClearEventNeverInvokesSuccessAndSkipsFlush() {
        val native = FakeNative(flushOk = true, clearEvent = "rejected")
        val rig = Rig(native)
        try {
            rig.requestClear()
            rig.awaitHintContaining("请求已保留")
            // Give any (wrong) success callback a chance to fire, then prove it did not.
            rig.close() // Wait for the serial worker to drain before asserting no callback.
            assertEquals(0, rig.doneCount.get())
            // Retained request: no flush attempted, no resend of the clear write.
            assertEquals(0, native.flushAttempts.get())
            assertEquals(1, native.clearCommandCount("clear_rank32_learning"))
            assertEquals(1, native.clearCommandCount("delete_all_learning"))
        } finally { rig.close() }
    }

    @Test fun rank32PersistenceFailureEventNeverInvokesSuccessAndSkipsFlush() {
        val native = FakeNative(flushOk = true, clearEvent = "rank32_persistence_failure")
        val rig = Rig(native)
        try {
            rig.requestClear()
            rig.awaitHintContaining("请求已保留")
            rig.close() // Wait for the serial worker to drain before asserting no callback.
            assertEquals(0, rig.doneCount.get())
            assertEquals(0, native.flushAttempts.get())
            assertEquals(1, native.clearCommandCount("clear_rank32_learning"))
        } finally { rig.close() }
    }

    @Test fun deletionFailureStopsBeforeRankResetAndFlush() {
        for (event in listOf("rank32_persistence_failure", "unknown")) {
            val native = FakeNative(clearEvent = event, failingCommand = "delete_all_learning")
            val rig = Rig(native)
            try {
                rig.requestClear()
                rig.awaitHintContaining("请求已保留")
            } finally { rig.close() }
            assertEquals(0, rig.doneCount.get())
            assertEquals(0, native.flushAttempts.get())
            assertEquals(0, native.clearCommandCount("clear_rank32_learning"))
        }
    }

    @Test fun flushFailureNeverInvokesSuccessRetainsRequestAndDoesNotRetry() {
        val native = FakeNative(flushOk = false, clearEvent = null)
        val rig = Rig(native)
        try {
            rig.requestClear()
            rig.awaitHintContaining("请求已保留")
            rig.close() // Wait for the serial worker to drain before asserting no callback.
            // Retained, not consumed: success callback never fired.
            assertEquals(0, rig.doneCount.get())
            // Exactly one flush attempt and exactly one dispatch of each clear
            // command: failure state is retained only, never auto-resent.
            assertEquals(1, native.flushAttempts.get())
            assertEquals(1, native.clearCommandCount("clear_rank32_learning"))
            assertEquals(1, native.clearCommandCount("delete_all_learning"))
            assertEquals(1, native.clearCommandCount("clear_touch_calibration"))
            assertEquals(1, native.clearCommandCount("clear_rejections"))
        } finally { rig.close() }
    }
}
