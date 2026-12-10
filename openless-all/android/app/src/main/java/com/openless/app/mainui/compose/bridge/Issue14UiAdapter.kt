package com.openless.app.mainui.compose.bridge

import android.content.Context
import com.openless.app.mainui.core.NativeCommandQueue
import java.util.concurrent.atomic.AtomicReference

/** Single owner of the Issue #14 state and effect streams. */
class Issue14UiAdapter(
    private val port: Issue14NativePort,
    private val eventSource: Issue14EventSource = NativeIssue14EventSource,
    private val stateSink: Issue14StateSink = Issue14StateSink { },
    private val effectSink: Issue14EffectSink = Issue14EffectSink { },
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
        val requestRef = AtomicReference<NativeCommandQueue.Call?>()
        val request = port.initialize(requireNotNull(appContext), requireNotNull(scope)) { result ->
            complete(requestRef)
            if (!isCurrent(current)) return@initialize
            if (result.isFailure) {
                failStartup(current, result.exceptionOrNull()!!)
            } else {
                loadCapabilities(current)
            }
        }
        requestRef.set(request)
        calls.add(request)
    }

    fun dispatch(intent: Issue14UiIntent) {
        if (disposed) return
        when (intent) {
            Issue14UiIntent.RetryStartup -> restart()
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
        val requestRef = AtomicReference<NativeCommandQueue.Call?>()
        val request = port.loadCapabilities(requireNotNull(scope)) { result ->
            complete(requestRef)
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
        requestRef.set(request)
        calls.add(request)
    }

    private fun loadVocabulary(current: Long) {
        if (!isCurrent(current)) return
        val requestToken = ++vocabularyRequest
        publish(state.copy(vocabularyLoading = true, error = null))
        val requestRef = AtomicReference<NativeCommandQueue.Call?>()
        val call = port.loadVocabulary(requireNotNull(scope)) { result ->
            complete(requestRef)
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
        requestRef.set(call)
        calls.add(call)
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
        val requestRef = AtomicReference<NativeCommandQueue.Call?>()
        var terminalBeforePending = false
        val request = port.setVocabularyEnabled(requireNotNull(scope), intent.id, intent.enabled) { result ->
            val wasDispatched = requestRef.get()?.wasDispatched == true
            complete(requestRef)
            if (!isCurrent(current)) return@setVocabularyEnabled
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
        request.addTerminalListener { terminalCall ->
            if (!terminalCall.wasDispatched) return@addTerminalListener
            if (pendingMutation === terminalCall) {
                markUnknownMutation(terminalCall, current)
            } else {
                terminalBeforePending = true
            }
        }
        requestRef.set(request)
        pendingMutation = request
        calls.add(request)
        if (terminalBeforePending) markUnknownMutation(request, current)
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

    private fun markUnknownMutation(call: NativeCommandQueue.Call, current: Long) {
        if (!isCurrent(current) || pendingMutation !== call) return
        pendingMutation = null
        calls.remove(call)
        publish(state.copy(
            mutation = MutationState.IDLE,
            uncertainMutation = true,
            error = Issue14UiError.MutationUncertain,
        ))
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

    private fun complete(requestRef: AtomicReference<NativeCommandQueue.Call?>) {
        requestRef.get()?.let { request ->
            calls.remove(request)
            if (pendingMutation === request) pendingMutation = null
        }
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

    private companion object {
        val REQUIRED_COMMANDS = setOf("list_vocab", "set_vocab_enabled")
    }

}
