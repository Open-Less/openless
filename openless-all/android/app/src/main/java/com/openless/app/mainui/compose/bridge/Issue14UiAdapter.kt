package com.openless.app.mainui.compose.bridge

import android.content.Context
import android.os.Handler
import android.os.Looper
import com.openless.app.mainui.core.NativeCommandQueue
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/** Single owner of the Issue #14 state and effect streams. */
class Issue14UiAdapter(
    private val port: Issue14NativePort,
    private val eventSource: Issue14EventSource = NativeIssue14EventSource,
    private val stateSink: Issue14StateSink = Issue14StateSink { },
    private val effectSink: Issue14EffectSink = Issue14EffectSink { },
    private val uiExecutor: Executor = Issue14UiExecutors.main,
) : Issue14EventListener, AutoCloseable {
    var state: Issue14UiState = Issue14UiState()
        private set

    private var appContext: Context? = null
    private var scope: NativeCommandQueue.Scope? = null
    private var subscription: Issue14EventSubscription? = null
    private val calls = LinkedHashSet<NativeCommandQueue.Call>()
    private var pendingMutation: NativeCommandQueue.Call? = null
    private var generation = 0L
    private var vocabularyRequest = 0L
    private var active = false
    private var disposed = false

    fun start(context: Context) {
        if (disposed || active) return
        appContext = context.applicationContext
        active = true
        val current = ++generation
        scope = port.openScope()
        subscription = eventSource.observe(this)
        publish(state.copy(
            lifecycle = LifecycleState.STARTED,
            connection = ConnectionState.CONNECTING,
            capabilities = null,
            vocabularyLoading = false,
            mutation = MutationState.IDLE,
            error = null,
        ))
        val tracker = RequestTracker(calls, uiExecutor) { call ->
            handleUndelivered(current, RequestKind.INITIALIZE, call)
        }
        val request = port.initialize(requireNotNull(appContext), requireNotNull(scope)) { result ->
            tracker.callbackReceived()
            if (!isCurrent(current)) return@initialize
            if (result.isFailure) {
                failStartup(current, result.exceptionOrNull()!!)
            } else {
                loadCapabilities(current)
            }
        }
        tracker.attach(request)
    }

    fun dispatch(intent: Issue14UiIntent) {
        if (disposed) return
        when (intent) {
            Issue14UiIntent.RetryStartup -> if (active) restart()
            Issue14UiIntent.RefreshVocabulary -> if (
                active && state.connection == ConnectionState.READY && state.mutation == MutationState.IDLE &&
                    hasRequiredCommands()
            ) loadVocabulary(generation)
            is Issue14UiIntent.SetVocabularyEnabled -> setVocabularyEnabled(intent)
            is Issue14UiIntent.Navigate -> {
                val nextStack = if (state.route == intent.route && state.section == intent.section) {
                    state.backStack
                } else {
                    (state.backStack + "${state.route}:${state.section}").takeLast(32)
                }
                publish(state.copy(route = intent.route, section = intent.section, backStack = nextStack))
                effectSink.onEffect(Issue14UiEffect.Navigate(intent.route, intent.section))
            }
            is Issue14UiIntent.Restore -> publish(state.copy(
                route = intent.value.route,
                section = intent.value.section,
                scrollPositions = intent.value.scrollPositions.mapValues { it.value.coerceAtLeast(0) },
                backStack = intent.value.backStack.takeLast(32),
                uncertainMutation = state.uncertainMutation || intent.value.uncertainMutation,
            ))
            Issue14UiIntent.DismissError -> publish(state.copy(error = null))
        }
    }

    fun saveRestoration(): Issue14Restoration = Issue14Restoration(
        route = state.route,
        section = state.section,
        scrollPositions = state.scrollPositions.toMap(),
        backStack = state.backStack.toList(),
        uncertainMutation = state.uncertainMutation,
    )

    fun stop() {
        if (!active) return
        val uncertain = pendingMutation?.wasDispatched == true
        active = false
        generation++
        closeResources()
        publish(state.copy(
            lifecycle = LifecycleState.STOPPED,
            connection = ConnectionState.IDLE,
            capabilities = null,
            vocabularyLoading = false,
            mutation = MutationState.IDLE,
            uncertainMutation = state.uncertainMutation || uncertain,
            error = if (uncertain) Issue14UiError.MutationUncertain else state.error,
        ))
    }

    override fun close() {
        if (disposed) return
        stop()
        closeResources()
        disposed = true
        active = false
        generation++
        publish(state.copy(lifecycle = LifecycleState.DISPOSED, connection = ConnectionState.IDLE))
    }

    override fun onEvent(event: Issue14CoreEvent) {
        if (!active || disposed) return
        if (event is Issue14CoreEvent.Bootstrap && !event.dataReady) {
            markBackendUnavailable()
            return
        }
        if (event is Issue14CoreEvent.Bootstrap && state.connection == ConnectionState.FAILED) {
            restart()
            return
        }
        val readiness = event is Issue14CoreEvent.Bootstrap ||
            event == Issue14CoreEvent.BackendChanged || event == Issue14CoreEvent.Resync
        if (readiness && state.connection == ConnectionState.READY && state.mutation == MutationState.IDLE &&
            hasRequiredCommands()
        ) {
            loadVocabulary(generation)
        }
    }

    private fun restart() {
        val context = appContext ?: return
        stop()
        start(context)
    }


    private fun loadCapabilities(current: Long) {
        val tracker = RequestTracker(calls, uiExecutor) { call ->
            handleUndelivered(current, RequestKind.CAPABILITIES, call)
        }
        val request = port.loadCapabilities(requireNotNull(scope)) { result ->
            tracker.callbackReceived()
            if (!isCurrent(current)) return@loadCapabilities
            result.fold(
                onSuccess = { capabilities ->
                    if (!capabilities.commands.containsAll(REQUIRED_COMMANDS)) {
                        publish(state.copy(
                            connection = ConnectionState.FAILED,
                            capabilities = null,
                            vocabularyLoading = false,
                            error = Issue14UiError.ContractViolation(
                                "Required vocabulary commands are unavailable",
                            ),
                        ))
                    } else {
                        publish(state.copy(
                            connection = ConnectionState.READY,
                            capabilities = capabilities,
                            error = null,
                        ))
                        loadVocabulary(current)
                    }
                },
                onFailure = { failStartup(current, it) },
            )
        }
        tracker.attach(request)
    }

    private fun loadVocabulary(current: Long) {
        if (!isCurrent(current)) return
        val requestToken = ++vocabularyRequest
        publish(state.copy(vocabularyLoading = true, error = null))
        val tracker = RequestTracker(calls, uiExecutor) { call ->
            handleUndelivered(current, RequestKind.VOCABULARY, call, requestToken)
        }
        val call = port.loadVocabulary(requireNotNull(scope)) { result ->
            tracker.callbackReceived()
            if (!isCurrent(current) || requestToken != vocabularyRequest) return@loadVocabulary
            result.fold(
                onSuccess = { page -> publish(state.copy(
                    vocabulary = page.items,
                    vocabularyTotal = page.total,
                    vocabularyLoading = false,
                    uncertainMutation = false,
                    error = null,
                )) },
                onFailure = { publish(state.copy(
                    vocabularyLoading = false,
                    error = Issue14UiErrorMapper.map(it),
                )) },
            )
        }
        tracker.attach(call)
    }

    private fun setVocabularyEnabled(intent: Issue14UiIntent.SetVocabularyEnabled) {
        if (!active || state.connection != ConnectionState.READY || !hasRequiredCommands() ||
            state.mutation != MutationState.IDLE || state.vocabularyLoading
        ) return
        if (intent.id.isBlank()) {
            val error = Issue14UiError.ContractViolation("Vocabulary identity is required")
            publish(state.copy(error = error))
            effectSink.onEffect(Issue14UiEffect.ShowMessage("Vocabulary identity is required."))
            return
        }
        if (state.uncertainMutation) {
            publish(state.copy(error = Issue14UiError.MutationUncertain))
            effectSink.onEffect(Issue14UiEffect.ShowMessage("Refresh before retrying an uncertain mutation."))
            return
        }
        val current = generation
        publish(state.copy(mutation = MutationState.IN_FLIGHT, error = null))
        var terminalBeforePending = false
        val deferredResult = AtomicReference<Result<Boolean>?>()
        val tracker = RequestTracker(calls, uiExecutor) { call ->
            if (pendingMutation === call) {
                handleUndelivered(current, RequestKind.MUTATION, call)
            } else {
                terminalBeforePending = true
            }
        }
        val request = port.setVocabularyEnabled(requireNotNull(scope), intent.id, intent.enabled) { result ->
            tracker.callbackReceived()
            val call = tracker.call
            if (call == null) {
                deferredResult.set(result)
            } else {
                handleMutationResult(current, result, call.wasDispatched)
            }
        }
        tracker.attach(request)
        pendingMutation = request
        if (terminalBeforePending) uiExecutor.execute {
            handleUndelivered(current, RequestKind.MUTATION, request)
        }
        deferredResult.getAndSet(null)?.let { handleMutationResult(current, it, request.wasDispatched) }
    }

    private fun failStartup(current: Long, error: Throwable) {
        if (!isCurrent(current)) return
        publish(state.copy(
            connection = ConnectionState.FAILED,
            capabilities = null,
            vocabularyLoading = false,
            error = Issue14UiErrorMapper.map(error),
        ))
    }

    private fun isCurrent(current: Long): Boolean = active && !disposed && current == generation

    private fun hasRequiredCommands(): Boolean =
        state.capabilities?.commands?.containsAll(REQUIRED_COMMANDS) == true

    private fun handleMutationResult(current: Long, result: Result<Boolean>, wasDispatched: Boolean) {
        if (!isCurrent(current)) return
        pendingMutation = null
        result.fold(
            onSuccess = {
                publish(state.copy(mutation = MutationState.IDLE, uncertainMutation = false, error = null))
                loadVocabulary(current)
            },
            onFailure = { publish(state.copy(
                mutation = MutationState.IDLE,
                uncertainMutation = state.uncertainMutation || wasDispatched,
                error = Issue14UiErrorMapper.map(it),
            )) },
        )
    }

    private fun handleUndelivered(
        current: Long,
        kind: RequestKind,
        call: NativeCommandQueue.Call,
        requestToken: Long = 0L,
    ) {
        if (!isCurrent(current)) return
        when (kind) {
            RequestKind.INITIALIZE, RequestKind.CAPABILITIES -> publish(state.copy(
                connection = ConnectionState.FAILED,
                capabilities = null,
                vocabularyLoading = false,
                mutation = MutationState.IDLE,
                error = Issue14UiError.ExecutorRejected("Native UI result was not delivered"),
            ))
            RequestKind.VOCABULARY -> if (requestToken == vocabularyRequest) publish(state.copy(
                vocabularyLoading = false,
                error = Issue14UiError.ExecutorRejected("Native UI result was not delivered"),
            ))
            RequestKind.MUTATION -> if (pendingMutation === call) {
                if (call.wasDispatched) {
                    pendingMutation = null
                    publish(state.copy(
                        mutation = MutationState.IDLE,
                        uncertainMutation = true,
                        error = Issue14UiError.MutationUncertain,
                    ))
                } else {
                    pendingMutation = null
                    publish(state.copy(
                        mutation = MutationState.IDLE,
                        error = Issue14UiError.ExecutorRejected("Native UI request was not dispatched"),
                    ))
                }
            }
        }
    }

    private fun markBackendUnavailable() {
        val uncertain = pendingMutation?.wasDispatched == true
        generation++
        fenceRequests()
        publish(state.copy(
            connection = ConnectionState.FAILED,
            capabilities = null,
            vocabularyLoading = false,
            mutation = MutationState.IDLE,
            uncertainMutation = state.uncertainMutation || uncertain,
            error = Issue14UiError.NativeUnavailable,
        ))
    }

    private fun closeResources() {
        subscription?.close()
        subscription = null
        fenceRequests()
    }

    private fun fenceRequests() {
        vocabularyRequest++
        calls.toList().forEach { it.cancel() }
        calls.clear()
        pendingMutation = null
        scope?.close()
        scope = null
    }

    private fun publish(next: Issue14UiState) {
        if (disposed && next.lifecycle != LifecycleState.DISPOSED) return
        state = next
        stateSink.onStateChanged(next)
    }

    private enum class RequestKind { INITIALIZE, CAPABILITIES, VOCABULARY, MUTATION }

    private class RequestTracker(
        private val calls: MutableSet<NativeCommandQueue.Call>,
        private val uiExecutor: Executor,
        private val onUndelivered: (NativeCommandQueue.Call) -> Unit,
    ) {
        private val callbackSeen = AtomicBoolean(false)
        private val callRef = AtomicReference<NativeCommandQueue.Call?>()
        val call: NativeCommandQueue.Call? get() = callRef.get()

        fun callbackReceived() {
            callbackSeen.set(true)
            callRef.get()?.let { call -> uiExecutor.execute { calls.remove(call) } }
        }

        fun attach(call: NativeCommandQueue.Call) {
            callRef.set(call)
            call.addTerminalListener { terminalCall ->
                uiExecutor.execute {
                    calls.remove(terminalCall)
                    if (!callbackSeen.get()) onUndelivered(terminalCall)
                }
            }
            uiExecutor.execute {
                calls.add(call)
                if (call.isFinished) calls.remove(call)
            }
        }
    }

    private companion object {
        val REQUIRED_COMMANDS = setOf("list_vocab", "set_vocab_enabled")
    }

}

internal object Issue14UiExecutors {
    val main: Executor = Executor { command -> Handler(Looper.getMainLooper()).post(command) }
}
