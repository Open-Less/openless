package com.openless.app

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class ImeBackendExecutorTest {
    private val scope = ImeBackendScope("1", "1", "1")
    private fun state() = ImeBackendState("10", "1", 1, 4, "normal", false, true)
    private fun write() = ImeBackendWrite(scope, ImeBackendToken("1", "1", "1"), state(), "你好", 5)
    private class Fake(var actual: ImeBackendState) : ImeInputConnectionPort {
        var fault = "normal"
        var text = "甲旧内容乙"
        var commits = 0; var begins = 0; var ends = 0; var forbidden = 0
        var expired = false; var recovery = false
        var beforeCommit: (() -> Unit)? = null
        override fun onEditorThread() = fault != "wrong_thread"
        override fun inspect(): ImeBackendState { if (fault == "read_exception") error("read"); return actual }
        override fun beginBatchEdit(): Boolean {
            begins++
            if (fault == "throw_before") error("begin")
            if (fault == "focus_during_begin") actual = actual.copy(editor = "20")
            return fault != "batch_fail"
        }
        override fun commitText(expected: ImeBackendState, text: String, stillAuthorized: () -> Boolean): ImeBackendResult {
            beforeCommit?.invoke()
            if (fault == "native_focus_during_commit") actual = actual.copy(editor = "20")
            if (!stillAuthorized() || actual != expected) return ImeBackendResult.NOT_APPLIED
            if (fault == "not_applied") return ImeBackendResult.NOT_APPLIED
            commits++
            val value = if (fault == "partial") text.take(1) else text
            this.text = this.text.substring(0, this.text.offsetByCodePoints(0, expected.start.toInt())) + value +
                this.text.substring(this.text.offsetByCodePoints(0, expected.end.toInt()))
            val caret = expected.start + value.codePointCount(0, value.length)
            actual = actual.copy(documentRevision = "2", start = caret, end = caret)
            if (fault == "throw_after") error("already changed")
            if (fault == "timeout_after") expired = true
            return if (fault == "partial") ImeBackendResult.OUTCOME_UNKNOWN else ImeBackendResult.APPLIED
        }
        override fun undoCommit(expected: ImeBackendState, start: Long, end: Long, text: String,
            expectedInserted: String, stillAuthorized: () -> Boolean): ImeBackendResult {
            beforeCommit?.invoke()
            if (!stillAuthorized() || actual != expected) return ImeBackendResult.NOT_APPLIED
            val begin = this.text.offsetByCodePoints(0, start.toInt())
            val finish = this.text.offsetByCodePoints(0, end.toInt())
            if (this.text.substring(begin, finish) != expectedInserted) return ImeBackendResult.NOT_APPLIED
            commits++
            val replacement = if (fault == "partial") text.take(1) else text
            this.text = this.text.substring(0, begin) + replacement + this.text.substring(finish)
            val caret = start + replacement.codePointCount(0, replacement.length)
            actual = actual.copy(documentRevision = "3", start = caret, end = caret)
            return if (fault == "partial") ImeBackendResult.OUTCOME_UNKNOWN else ImeBackendResult.APPLIED
        }
        override fun endBatchEdit(): Boolean { ends++; if (fault == "end_exception") error("end"); return fault != "end_fail" }
        override fun setComposingText(text: String): Boolean { forbidden++; return false }
        override fun deleteSurroundingText(beforeUtf16: Int, afterUtf16: Int): Boolean { forbidden++; return false }
        override fun recoveryReady(token: ImeBackendToken) = recovery
    }
    @Test fun sharedParityFixtureCoversBatchMutationEvidenceAndNoFakeRollback() {
        val root = generateSequence(File(requireNotNull(System.getProperty("user.dir")))) { it.parentFile }
            .first { File(it, "scripts/fixtures/ime-backend-parity.tsv").exists() }
        val fixtures = File(root, "scripts/fixtures/ime-backend-parity.tsv").readLines().filter { it.isNotBlank() }
        assertEquals(20, fixtures.size)
        for (line in fixtures) {
            val (fault, expected) = line.split('\t')
            val fake = Fake(state()).apply { this.fault = fault }
            val executor = ImeBackendExecutor(fake, true); executor.bindScope(scope)
            var grant = write()
            when (fault) {
                "local_composition" -> grant = grant.copy(text = "你", consumeEnd = 2)
                "system_composition" -> fake.actual = fake.actual.copy(composing = true)
                "unverified" -> fake.actual = fake.actual.copy(verified = false)
                "focus_before" -> fake.actual = fake.actual.copy(editor = "20")
                "privacy_changed" -> fake.actual = fake.actual.copy(field = "password")
                "scope_during_commit" -> fake.beforeCommit = { executor.bindScope(scope.copy(generation = "2")) }
                "timeout_before" -> fake.expired = true
            }
            val result = executor.execute(grant) { fake.expired }
            assertEquals(fault, expected, result.name.lowercase())
            assertEquals("no composing/delete rollback: $fault", 0, fake.forbidden)
            assertTrue(fake.commits <= 1)
            assertEquals(fake.begins, fake.ends)
            if (fault == "normal") assertEquals("甲你好乙", fake.text)
            if (fault == "local_composition") assertEquals("甲你乙", fake.text)
            if (result == ImeBackendResult.OUTCOME_UNKNOWN) {
                assertEquals(ImeBackendResult.BUSY, executor.execute(grant.copy(token = grant.token.copy(transaction = "2"))))
                assertFalse(executor.reconcile(grant.token))
                fake.recovery = true
                assertTrue(executor.reconcile(grant.token))
                assertEquals(ImeBackendResult.DUPLICATE, executor.execute(grant))
            } else assertEquals(ImeBackendResult.DUPLICATE, executor.execute(grant))
        }
    }
    @Test fun defaultOffBoundsAndConcurrentExecutionAreFailClosed() {
        val fake = Fake(state()); val grant = write()
        assertEquals(ImeBackendResult.DISABLED, ImeBackendExecutor(fake).execute(grant))
        val executor = ImeBackendExecutor(fake, true); executor.bindScope(scope)
        assertEquals(ImeBackendResult.INVALID_GRANT, executor.execute(grant.copy(text = "")))
        val entered = CountDownLatch(1); val release = CountDownLatch(1)
        fake.beforeCommit = { entered.countDown(); check(release.await(5, TimeUnit.SECONDS)) }
        var result: ImeBackendResult? = null
        val task = Thread { result = executor.execute(grant) }; task.start()
        assertTrue(entered.await(5, TimeUnit.SECONDS))
        assertEquals(ImeBackendResult.BUSY, executor.execute(grant))
        release.countDown(); task.join(5000)
        assertEquals(ImeBackendResult.APPLIED, result); assertEquals(1, fake.commits)
    }
    @Test fun trustedUndoRestoresExactSpanAndAllowsOnlyUndoToDeleteEmptyText() {
        for (replaced in listOf("旧内容", "")) {
            val fake = Fake(state())
            val normal = if (replaced.isEmpty()) write().copy(expected = state().copy(end = 1)) else write()
            fake.actual = normal.expected
            if (replaced.isEmpty()) fake.text = "甲乙"
            val executor = ImeBackendExecutor(fake, true); executor.bindScope(scope)
            assertEquals(ImeBackendResult.APPLIED, executor.execute(normal))
            val after = scope.copy(revision = "2"); executor.bindScope(after)
            val undo = ImeBackendWrite(after, ImeBackendToken("1", "2", "1"), fake.actual, replaced, 0,
                "undo", 1, 3, "你好")
            assertEquals(ImeBackendResult.APPLIED, executor.execute(undo))
            assertEquals(if (replaced.isEmpty()) "甲乙" else "甲旧内容乙", fake.text)
            assertEquals(2, fake.commits); assertEquals(0, fake.forbidden)
        }
        val gate = ImeBackendSignals(true)
        val options = ImeBackendOptions(learning = true, advanced = true)
        gate.bind(scope, "normal", options)
        for (operation in listOf("spatial", "glide", "prediction", "undo_commit", "calibration", "calibration_stats")) assertTrue(gate.authorize(scope, operation))
        gate.bind(scope, "normal", options.copy(learning = false)); assertFalse(gate.authorize(scope, "calibration")); assertTrue(gate.authorize(scope, "prediction"))
        for (field in listOf("password", "unknown")) {
            gate.bind(scope, field, options)
            for (operation in listOf("spatial", "glide", "prediction", "undo_commit", "calibration", "calibration_stats")) assertFalse(gate.authorize(scope, operation))
        }
    }
    @Test fun nativeBooleanRequiresIndependentCompleteWriteEvidence() {
        for (receipt in listOf(false, true)) {
            for (confirmed in listOf(false, true)) {
                var calls = 0
                val api = object : ImeInputConnectionApi {
                    override fun onEditorThread() = true
                    override fun snapshot() = state()
                    override fun beginBatchEdit() = true
                    override fun endBatchEdit() = true
                    override fun setComposingText(text: String): Boolean = error("not authorized")
                    override fun deleteSurroundingText(beforeUtf16: Int, afterUtf16: Int): Boolean = error("not authorized")
                    override fun commitText(text: String): Boolean { calls++; return receipt }
                    override fun confirmedApplied(expected: ImeBackendState, text: String) = confirmed
                    override fun recoveryReady(token: ImeBackendToken) = false
                }
                val adapter = ImeInputConnectionAdapter(api)
                assertEquals(ImeBackendResult.NOT_APPLIED, adapter.commitText(state(), "你") { false })
                assertEquals(0, calls)
                val executor = ImeBackendExecutor(adapter, true); executor.bindScope(scope)
                assertEquals(if (receipt && confirmed) ImeBackendResult.APPLIED else ImeBackendResult.OUTCOME_UNKNOWN, executor.execute(write()))
                assertEquals(1, calls)
            }
        }
    }
    @Test fun privacyFeaturesAndStatsAreGatedBeforeAnyRead() {
        val gate = ImeBackendSignals(true)
        val options = ImeBackendOptions(true, true, true, true, true, false)
        for (field in listOf("password", "unknown")) {
            gate.bind(scope, field, options)
            for (op in listOf("learning", "stats", "rejection", "rerank", "cloud_asr", "local_asr")) assertFalse(gate.authorize(scope, op))
        }
        gate.bind(scope, "normal", options)
        for (op in listOf("learning", "stats", "rejection", "rerank", "cloud_asr", "local_asr")) assertTrue(gate.authorize(scope, op))
        assertFalse(gate.authorize(scope.copy(revision = "2"), "stats"))
        gate.bind(scope, "normal", options.copy(learning = false))
        assertFalse(gate.authorize(scope, "stats")); assertFalse(gate.authorize(scope, "rejection"))
        gate.bind(scope, "normal", options, hostBusy = true); assertFalse(gate.authorize(scope, "cloud_asr"))
        gate.bind(scope, "password", options.copy(sensitiveLocal = true)); assertTrue(gate.authorize(scope, "local_asr"))
        assertFalse(gate.authorize(scope, "cloud_asr"))
    }
    @Test fun asrRelayKeepsFullAudioAndDropsLateOrDuplicateResults() {
        val signals = ImeBackendSignals(true)
        val opts = ImeBackendOptions(cloudConsent = true, localSpeech = true)
        signals.bind(scope, "normal", opts)
        var callback: ((String?) -> Unit)? = null
        var finalGuard: (() -> Boolean)? = null
        var results = 0; var cancels = 0
        val port = object : ImeBackendAsrPort {
            override fun enqueue(ticket: ImeBackendAsrTicket, pcm: ShortArray, stillAuthorized: () -> Boolean, complete: (String?) -> Unit) {
                assertArrayEquals(shortArrayOf(1,2,3,4,5,6), pcm); finalGuard = stillAuthorized; callback = complete
            }
            override fun result(ticket: ImeBackendAsrTicket, finalText: String?) { results++ }
            override fun cancel(ticket: ImeBackendAsrTicket) { cancels++ }
        }
        val relay = ImeBackendAsrRelay(signals, port)
        val ticket = ImeBackendAsrTicket(scope, "1", "1", "cloud")
        val pcm = shortArrayOf(1,2,3,4,5,6)
        assertTrue(relay.dispatch(ticket, pcm)); assertTrue(requireNotNull(finalGuard).invoke())
        val cloudCallback = requireNotNull(callback)
        cloudCallback(null); cloudCallback("duplicate"); assertEquals(1, results)
        assertFalse(relay.dispatch(ticket, pcm))
        val local = ticket.copy(attempt = "2", backend = "local")
        assertTrue(relay.dispatch(local, pcm))
        signals.bind(scope.copy(revision = "2"), "normal", opts)
        assertFalse(requireNotNull(finalGuard).invoke()); requireNotNull(callback).invoke("stale"); assertEquals(1, results); assertEquals(1, cancels)
        signals.bind(scope, "password", opts)
        assertFalse(relay.dispatch(ticket.copy(recording = "2"), pcm))
    }
}
