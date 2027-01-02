package com.openless.app

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Collections
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class ImeLiveSessionPreparePersonalTest {

    private class FakeNative(@Volatile var prepareOk: Boolean = true) {
        val ordered = Collections.synchronizedList(mutableListOf<String>())
        val configured = CountDownLatch(1)
        val prepareAttempts = AtomicInteger(0)
        @Volatile var enterEditorAllowLearning: Boolean? = null

        fun orderedSnapshot(): List<String> = synchronized(ordered) { ordered.toList() }

        private fun prepareReply(): String {
            prepareAttempts.incrementAndGet()
            ordered.add("prepare_personal")
            // ok=false makes ImeLiveSession.call() throw on either channel,
            // aborting start before any subsequent command.
            return if (prepareOk) "{\"ok\":true}"
            else "{\"ok\":false,\"error\":\"personal_recovery_failed\"}"
        }

        val fn: (String, String, String) -> String = { op, _, payload ->
            when (op) {
                "create" -> JSONObject().put("ok", true).put("handle", "7").toString()
                "capabilities" -> JSONObject().put("ok", true)
                    .put("android_full_pinyin_v1", false)
                    .put("rank", JSONObject().put("native_pinyin_ready", false)).toString()
                "prepare_personal" -> prepareReply()
                "dispatch", "dispatch_revoked" -> {
                    val command = JSONObject(payload).optJSONObject("command")
                    val name = command?.optString("command").orEmpty()
                    if (name == "configure_ux") configured.countDown()
                    ordered.add(name)
                    if (name == "enter_editor") enterEditorAllowLearning = command?.optBoolean("allow_learning", false)
                    JSONObject().put("ok", true).put("response", JSONObject().put("events", JSONArray()).toString()).toString()
                }
                else -> "{\"ok\":true}" // state, revoke, destroy, flush_personal
            }
        }
    }

    private class FakeEditorPort : ImeLivePort {
        override fun capture(): CompletableFuture<ImeLiveSnapshot?> =
            CompletableFuture.completedFuture(snapshot())
        override fun execute(grant: JSONObject, claim: (ImeLiveSnapshot) -> Boolean):
            CompletableFuture<ImeLiveReceipt> =
            CompletableFuture.completedFuture(ImeLiveReceipt("not_applied", snapshot(), ""))
        override fun legacyBackspace(): CompletableFuture<Unit> =
            CompletableFuture.completedFuture(Unit)
        private fun snapshot(): ImeLiveSnapshot = ImeLiveSnapshot(
            JSONObject().put("editor", "10").put("document_revision", "1")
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

    private fun config(personalDir: String?): String {
        val c = JSONObject().put("dataset", "11").put("replica", "auto")
        if (personalDir != null) c.put("personal_dir", personalDir)
        return c.toString()
    }

    /** Starts a session, waits for configuration or an error render, then
     *  drains the FIFO worker via close() so the recorded stream is final. */
    private fun startAndDrain(learning: Boolean, personalDir: String?, prepareOk: Boolean = true): FakeNative {
        val native = FakeNative(prepareOk = prepareOk)
        val startRendered = CountDownLatch(1)
        val model = ImeLiveSession(
            native.fn, FakeEditorPort(), FakeDecoder(),
            render = { _, _, _ -> startRendered.countDown() },
            exited = {},
            learning = learning,
            // contextEnabled makes the trailing predict() publish its render;
            // requireNativeFullPinyin=false keeps the fake path off real packs.
            contextEnabled = true,
            requireNativeFullPinyin = false)
        model.start(config(personalDir))
        assertTrue("start did not settle; ordered=${native.orderedSnapshot()}",
            (if (prepareOk) native.configured else startRendered).await(5, TimeUnit.SECONDS))
        model.close().get(5, TimeUnit.SECONDS)
        return native
    }

    private fun flow(native: FakeNative): List<String> =
        native.orderedSnapshot().filter { it in setOf("enter_editor", "prepare_personal", "refresh_context") }

    @Test fun learningWithPersonalDirOrderIsEnterPrepareRefresh() {
        val native = startAndDrain(learning = true, personalDir = "/fake/personal")
        assertEquals(1, native.prepareAttempts.get())
        assertEquals(listOf("enter_editor", "prepare_personal", "refresh_context"), flow(native))
        assertEquals(true, native.enterEditorAllowLearning)
        // Later configuration continues after a successful prepare.
        val ordered = native.orderedSnapshot()
        assertTrue("refresh_context must precede configure_pro: $ordered",
            ordered.indexOf("refresh_context") < ordered.indexOf("configure_pro"))
    }

    @Test fun prepareFailureStopsBeforeRefreshAndLaterConfiguration() {
        val native = startAndDrain(learning = true, personalDir = "/fake/personal", prepareOk = false)
        assertEquals(1, native.prepareAttempts.get())
        assertEquals(listOf("enter_editor", "prepare_personal"), flow(native))
        val ordered = native.orderedSnapshot()
        for (later in listOf("refresh_context", "configure_scene", "configure_pro", "configure_rank32", "configure_ux")) {
            assertFalse("'$later' must not run after prepare failure: $ordered", ordered.contains(later))
        }
    }

    @Test fun learningWithoutPersonalDirSkipsPrepare() {
        val native = startAndDrain(learning = true, personalDir = null)
        assertEquals(0, native.prepareAttempts.get())
        assertEquals(listOf("enter_editor", "refresh_context"), flow(native))
        assertEquals(true, native.enterEditorAllowLearning)
    }

    @Test fun learningDisabledWithPersonalDirSkipsPrepare() {
        val native = startAndDrain(learning = false, personalDir = "/fake/personal")
        assertEquals(0, native.prepareAttempts.get())
        assertEquals(listOf("enter_editor", "refresh_context"), flow(native))
        assertEquals(false, native.enterEditorAllowLearning)
    }
}
