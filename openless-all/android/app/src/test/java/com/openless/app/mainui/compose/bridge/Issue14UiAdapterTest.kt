package com.openless.app.mainui.compose.bridge

import android.app.Application
import android.content.Context
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import java.util.ArrayDeque
import java.util.concurrent.Executor
import java.util.concurrent.RejectedExecutionException
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.robolectric.RuntimeEnvironment

@org.junit.runner.RunWith(org.robolectric.RobolectricTestRunner::class)
@org.robolectric.annotation.Config(application = Application::class, sdk = [28])
class Issue14UiAdapterTest {
    private class Steps : Executor {
        private val tasks = ArrayDeque<Runnable>()
        override fun execute(command: Runnable) { tasks.addLast(command) }
        fun next() { tasks.removeFirst().run() }
        fun last() { tasks.removeLast().run() }
        fun drain() { while (tasks.isNotEmpty()) next() }
        fun isEmpty() = tasks.isEmpty()
    }

    private class FixtureGateway(
        private val worker: Steps,
        private val ui: Steps,
        private val failInitialization: Boolean = false,
        failMutation: Boolean = false,
        private val missingVocabularyCommands: Boolean = false,
    ) : NativeUiGateway {
        val commands = mutableListOf<String>()
        var rejectDelivery = false
        private var vocabularyReply = 0
        private var mutationFailuresRemaining = if (failMutation) 1 else 0
        private val delivery = Executor { command ->
            if (rejectDelivery) throw RejectedExecutionException("fixture delivery rejection")
            ui.execute(command)
        }
        private val queue = NativeCommandQueue(worker, delivery) { command, _ ->
            commands += command
            if (failInitialization && command == "initialize") throw LinkageError("fixture binding")
            if (command == "set_vocab_enabled" && mutationFailuresRemaining > 0) {
                mutationFailuresRemaining--
                throw IllegalStateException("fixture mutation reply failure")
            }
            JSONObject().put("value", when (command) {
                "initialize" -> JSONObject()
                "get_native_capabilities" -> JSONObject()
                    .put("contractVersion", "2.0.0")
                    .put("supportedCommands", JSONArray().apply {
                        put("list_vocab")
                        if (!missingVocabularyCommands) put("set_vocab_enabled")
                    })
                    .put("platform", JSONObject())
                    .put("portStatus", JSONObject().put("readyForDistribution", false))
                "list_vocab" -> JSONArray().put(JSONObject()
                    .put("id", "v${++vocabularyReply}").put("phrase", "hello").put("note", "").put("enabled", true))
                "set_vocab_enabled" -> JSONObject.NULL
                else -> error("unexpected command: $command")
            }).toString()
        }

        override fun openScope(): NativeCommandQueue.Scope = queue.openScope()

        override fun initialize(
            context: Context,
            scope: NativeCommandQueue.Scope,
            onResult: (Result<JSONObject>) -> Unit,
        ): NativeCommandQueue.Call = queue.submitDecoded(scope, "initialize", "{}", {
            JSONObject(it).get("value") as JSONObject
        }, onResult)

        override fun <T> invoke(
            scope: NativeCommandQueue.Scope,
            command: String,
            args: JSONObject,
            decode: (Any) -> T,
            onResult: (Result<T>) -> Unit,
        ): NativeCommandQueue.Call = queue.submitDecoded(scope, command, args.toString(), {
            decode(JSONObject(it).get("value"))
        }, onResult)
    }

    private fun app(): Application = RuntimeEnvironment.getApplication()

    private fun settle(worker: Steps, ui: Steps) {
        repeat(8) {
            worker.drain(); ui.drain()
            if (worker.isEmpty() && ui.isEmpty()) return
        }
    }

    private class TestEvents : Issue14EventSource {
        private var listener: Issue14EventListener? = null
        override fun observe(listener: Issue14EventListener): Issue14EventSubscription {
            this.listener = listener
            return Issue14EventSubscription { this.listener = null }
        }
        fun emit(event: Issue14CoreEvent) { listener?.onEvent(event) }
    }

    private fun noEvents() = Issue14EventSource { Issue14EventSubscription { } }

    @Test fun retryStartupAfterStopDoesNotReopenTheStoppedLifecycle() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(gateway), noEvents())
        adapter.onStart(); settle(worker, ui)
        adapter.onStop()
        val before = gateway.commands.toList()
        adapter.dispatch(Issue14UiIntent.RetryStartup)
        worker.drain(); ui.drain()
        assertEquals(LifecycleState.STOPPED, adapter.state.lifecycle)
        assertEquals(before, gateway.commands)
    }

    @Test fun backendEventBeforeReadyDoesNotSubmitVocabularyCommand() {
        val worker = Steps(); val ui = Steps(); val events = TestEvents()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(app(), GatewayIssue14NativePort(gateway), events)
        adapter.onStart()
        events.emit(Issue14CoreEvent.BackendChanged)
        worker.drain()
        assertEquals(listOf("initialize"), gateway.commands)
    }

    @Test fun refreshBeforeReadyDoesNotSubmitVocabularyCommand() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(gateway), noEvents())
        adapter.onStart()
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        worker.drain()
        assertEquals(listOf("initialize"), gateway.commands)
    }

    @Test fun bootstrapDataNotReadyDoesNotRefreshReadyAdapter() {
        val worker = Steps(); val ui = Steps(); val events = TestEvents()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(app(), GatewayIssue14NativePort(gateway), events)
        adapter.onStart(); settle(worker, ui)
        val before = gateway.commands.toList()
        events.emit(Issue14CoreEvent.Bootstrap(false, null, null))
        worker.drain()
        assertEquals(before, gateway.commands)
    }

    @Test fun malformedAndUnknownNativeEventsAreDroppedBeforeTheAdapterBoundary() {
        assertNull(decodeIssue14CoreEvent("backend:bootstrap", "{}"))
        assertNull(decodeIssue14CoreEvent("backend:bootstrap", "{\"dataReady\":true,\"dataReady\":false}"))
        assertNull(decodeIssue14CoreEvent("backend:event", "not-json"))
        assertNull(decodeIssue14CoreEvent("backend:unknown", "{}"))
        assertEquals(Issue14CoreEvent.BackendChanged, decodeIssue14CoreEvent("backend:event", "{}"))
    }

    @Test fun bootstrapNotReadyFencesExplicitRefreshAndMutationUntilRecovery() {
        val worker = Steps(); val ui = Steps(); val events = TestEvents()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(app(), GatewayIssue14NativePort(gateway), events)
        adapter.onStart(); settle(worker, ui)
        events.emit(Issue14CoreEvent.Bootstrap(false, false, "backend unavailable"))
        val before = gateway.commands.toList()
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        worker.drain()
        assertEquals(ConnectionState.FAILED, adapter.state.connection)
        assertEquals(before, gateway.commands)

        events.emit(Issue14CoreEvent.Bootstrap(true, false, null))
        settle(worker, ui)
        assertEquals(ConnectionState.READY, adapter.state.connection)
    }

    @Test fun typedReadyBootstrapRefreshesReadyAdapter() {
        val worker = Steps(); val ui = Steps(); val events = TestEvents()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(app(), GatewayIssue14NativePort(gateway), events)
        adapter.onStart(); settle(worker, ui)
        val before = gateway.commands.size
        events.emit(Issue14CoreEvent.Bootstrap(true, false, null))
        worker.drain()
        assertEquals(before + 1, gateway.commands.size)
        assertEquals("list_vocab", gateway.commands.last())
    }

    @Test fun incompleteCapabilitiesFailClosedWithoutVocabularyCommands() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui, missingVocabularyCommands = true)
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(gateway), noEvents())
        adapter.onStart(); settle(worker, ui)
        assertEquals(ConnectionState.FAILED, adapter.state.connection)
        assertEquals(Issue14UiError.ContractViolation("Required vocabulary commands are unavailable"), adapter.state.error)
        assertEquals(listOf("initialize", "get_native_capabilities"), gateway.commands)
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        settle(worker, ui)
        assertEquals(listOf("initialize", "get_native_capabilities"), gateway.commands)
    }

    @Test fun completedRequestsAreRemovedFromAdapterCallSet() {
        val worker = Steps(); val ui = Steps()
        val adapter = Issue14UiAdapter(
            GatewayIssue14NativePort(FixtureGateway(worker, ui)), noEvents())
        adapter.start(app()); settle(worker, ui)
        val field = Issue14UiAdapter::class.java.getDeclaredField("calls")
        field.isAccessible = true
        assertTrue((field.get(adapter) as Set<*>).isEmpty())
    }

    @Test fun staleReplyFromStoppedGenerationCannotOverwriteNewGeneration() {
        val worker = Steps(); val ui = Steps()
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(FixtureGateway(worker, ui)), noEvents())
        adapter.onStart()
        worker.next() // old initialize dispatches and queues its UI delivery
        adapter.onStop()
        adapter.onStart()
        settle(worker, ui)
        assertEquals(ConnectionState.READY, adapter.state.connection)
        assertEquals(listOf("v1"), adapter.state.vocabulary.map { it.id })
        assertEquals(LifecycleState.STARTED, adapter.state.lifecycle)
    }

    @Test fun dispatchedMutationStoppedBeforeCallbackRemainsUncertain() {
        val worker = Steps(); val ui = Steps()
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(FixtureGateway(worker, ui)), noEvents())
        adapter.onStart(); settle(worker, ui)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        worker.next() // native mutation has happened; delivery is still queued
        adapter.onStop()
        assertTrue(adapter.state.uncertainMutation)
        assertEquals(Issue14UiError.MutationUncertain, adapter.state.error)
    }

    @Test fun staleRestoreCannotClearUncertainMutationFence() {
        val worker = Steps(); val ui = Steps()
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(FixtureGateway(worker, ui)), noEvents())
        adapter.onStart(); settle(worker, ui)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        worker.next()
        adapter.onStop()
        adapter.dispatch(Issue14UiIntent.Restore(Issue14Restoration(
            route = "overview", section = "my-styles", scrollPositions = emptyMap(),
            backStack = emptyList(), uncertainMutation = false)))
        assertTrue(adapter.state.uncertainMutation)
    }

    @Test fun mutationDoesNotDispatchWhileVocabularyReconciliationLoads() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(gateway), noEvents())
        adapter.onStart(); settle(worker, ui)
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        assertTrue(adapter.state.vocabularyLoading)
        val before = gateway.commands.toList()
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        assertEquals(MutationState.IDLE, adapter.state.mutation)
        assertEquals(before, gateway.commands)
    }

    @Test fun successfulRefreshAfterStopReconcilesUncertainMutation() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(gateway), noEvents())
        adapter.onStart(); settle(worker, ui)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        worker.next()
        adapter.onStop()
        assertTrue(adapter.state.uncertainMutation)

        adapter.onStart(); settle(worker, ui)
        assertFalse(adapter.state.uncertainMutation)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        settle(worker, ui)
        assertEquals(MutationState.IDLE, adapter.state.mutation)
        assertTrue(gateway.commands.count { it == "set_vocab_enabled" } >= 1)
    }

    @Test fun olderVocabularyReplyCannotOverwriteNewerReplyInSameLifecycle() {
        val worker = Steps(); val ui = Steps()
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(FixtureGateway(worker, ui)), noEvents())
        adapter.onStart(); settle(worker, ui)
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        worker.next()
        worker.next()
        ui.last()
        assertEquals(listOf("v3"), adapter.state.vocabulary.map { it.id })
        ui.next()
        assertEquals(listOf("v3"), adapter.state.vocabulary.map { it.id })
    }

    @Test fun blankVocabularyIdDoesNotThrowOrEnterFlight() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(gateway), noEvents())
        adapter.onStart(); settle(worker, ui)
        val before = gateway.commands.toList()
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("   ", false))
        assertEquals(MutationState.IDLE, adapter.state.mutation)
        assertEquals(Issue14UiError.ContractViolation("Vocabulary identity is required"), adapter.state.error)
        assertEquals(before, gateway.commands)
    }

    @Test fun dispatchedMutationFailureFencesNextMutationUntilRefresh() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui, failMutation = true)
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(gateway), noEvents())
        adapter.onStart(); settle(worker, ui)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        worker.next()
        ui.drain()
        assertTrue(adapter.state.uncertainMutation)
        assertEquals(MutationState.IDLE, adapter.state.mutation)
        val afterFailure = gateway.commands.count { it == "set_vocab_enabled" }

        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", true))
        assertEquals(afterFailure, gateway.commands.count { it == "set_vocab_enabled" })
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        settle(worker, ui)
        assertFalse(adapter.state.uncertainMutation)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", true))
        settle(worker, ui)
        assertTrue(gateway.commands.count { it == "set_vocab_enabled" } > afterFailure)
    }

    @Test fun finishedCallWithoutDeliveryStillFencesMutationUntilRefresh() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14UiAdapter(
            GatewayIssue14NativePort(gateway), noEvents(), uiExecutor = ui)
        adapter.start(app()); settle(worker, ui)
        gateway.rejectDelivery = true
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        worker.next()
        adapter.stop()
        assertTrue(adapter.state.uncertainMutation)
        val afterRejectedDelivery = gateway.commands.count { it == "set_vocab_enabled" }
        gateway.rejectDelivery = false
        adapter.start(app()); settle(worker, ui)
        assertFalse(adapter.state.uncertainMutation)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", true))
        settle(worker, ui)
        assertTrue(gateway.commands.count { it == "set_vocab_enabled" } > afterRejectedDelivery)
    }

    @Test fun activeFinishedCallWithoutDeliveryReturnsToUncertainIdleForRecovery() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14UiAdapter(
            GatewayIssue14NativePort(gateway), noEvents(), uiExecutor = ui)
        adapter.start(app()); settle(worker, ui)
        gateway.rejectDelivery = true
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", false))
        worker.next()
        ui.drain()
        assertEquals(MutationState.IDLE, adapter.state.mutation)
        assertTrue(adapter.state.uncertainMutation)

        gateway.rejectDelivery = false
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        settle(worker, ui)
        assertFalse(adapter.state.uncertainMutation)
        adapter.dispatch(Issue14UiIntent.SetVocabularyEnabled("v1", true))
        settle(worker, ui)
        assertEquals(MutationState.IDLE, adapter.state.mutation)
    }

    @Test fun undeliveredInitializeAndVocabularyRequestsLeaveSafeNonLoadingState() {
        val worker = Steps(); val ui = Steps()
        val gateway = FixtureGateway(worker, ui)
        val adapter = Issue14UiAdapter(
            GatewayIssue14NativePort(gateway), noEvents(), uiExecutor = ui)
        gateway.rejectDelivery = true
        adapter.start(app())
        worker.next()
        ui.drain()
        assertEquals(ConnectionState.FAILED, adapter.state.connection)
        assertEquals(MutationState.IDLE, adapter.state.mutation)
        assertFalse(adapter.state.vocabularyLoading)

        gateway.rejectDelivery = false
        adapter.stop()
        adapter.start(app())
        settle(worker, ui)
        gateway.rejectDelivery = true
        adapter.dispatch(Issue14UiIntent.RefreshVocabulary)
        worker.next()
        ui.drain()
        assertFalse(adapter.state.vocabularyLoading)
        assertEquals(Issue14UiError.ExecutorRejected("Native UI result was not delivered"), adapter.state.error)
    }

    @Test fun linkageErrorMapsToStableUnavailableErrorWithoutRetry() {
        val worker = Steps(); val ui = Steps()
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(FixtureGateway(worker, ui, failInitialization = true)), noEvents())
        adapter.onStart(); settle(worker, ui)
        assertEquals(ConnectionState.FAILED, adapter.state.connection)
        assertEquals(Issue14UiError.NativeUnavailable, adapter.state.error)
    }

    @Test fun restorationIsTypedAndDoesNotCreateAnEffectStateMirror() {
        val worker = Steps(); val ui = Steps()
        val effects = mutableListOf<Issue14UiEffect>()
        val adapter = Issue14LifecycleAdapter(
            app(), GatewayIssue14NativePort(FixtureGateway(worker, ui)), noEvents(),
            effectSink = Issue14EffectSink { effects += it })
        adapter.dispatch(Issue14UiIntent.Restore(Issue14Restoration(
            route = "settings", section = "general", scrollPositions = mapOf("settings" to -4),
            backStack = listOf("overview:my-styles"), uncertainMutation = true)))
        assertEquals("settings", adapter.state.route)
        assertEquals(0, adapter.state.scrollPositions["settings"])
        assertTrue(adapter.state.uncertainMutation)
        assertTrue(effects.isEmpty())
    }
}
