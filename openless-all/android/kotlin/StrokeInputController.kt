package com.openless.app

import android.view.View

/** Main-thread composition. Only an answer for the current prefix can be selected. */
internal class StrokeComposition(
    private val lookup: (String, String, (List<String>) -> Unit) -> Unit,
    private val commit: (String) -> Boolean,
    private val learn: (String, String, Boolean) -> Unit,
    private val changed: () -> Unit,
) {
    var code = ""; private set
    private data class Segment(val code: String, val word: String)
    private val segments = mutableListOf<Segment>()
    val prefix get() = segments.joinToString("") { it.word }
    private var committing = false
    var matches = emptyList<String>(); private set
    var revision = 0L; private set
    private var pending = false
    private val queued = ArrayDeque<() -> Unit>()

    fun reset() {
        queued.clear()
        clearCode()
        segments.clear()
        changed()
    }
    private fun clearCode() {
        revision++
        code = ""
        matches = emptyList()
        pending = false
    }
    fun append(key: String) {
        if (code.length < 32 && key.length == 1 && key[0] in "hspnz*") update(code + key)
    }
    fun backspace(): Boolean {
        when {
            code.isNotEmpty() -> update(code.dropLast(1))
            segments.isNotEmpty() -> update(segments.removeAt(segments.lastIndex).code.dropLast(1))
            else -> return false
        }
        return true
    }
    private fun update(value: String) {
        clearCode()
        code = value
        pending = value.isNotEmpty()
        val ticket = revision
        changed()
        if (pending) lookup(value, prefix) { result ->
            if (revision != ticket || !pending) return@lookup
            matches = result.filter { it.isNotBlank() }.distinct()
            pending = false
            changed()
            val replay = queued.toList()
            queued.clear()
            replay.forEach { it() }
        }
    }
    // Preserve order across a fast space/segment followed by more input, without
    // serializing ordinary strokes behind obsolete prefix queries.
    fun dispatch(boundary: Boolean, action: () -> Unit) {
        if (pending && (boundary || queued.isNotEmpty())) queued.addLast { dispatch(boundary, action) }
        else action()
    }
    fun segment() {
        segments.add(Segment(code, matches.firstOrNull() ?: return))
        clearCode()
        changed()
    }
    fun select(ticket: Long, word: String): Boolean {
        if (ticket != revision || pending || committing) return false
        if (code.isEmpty() && word.isNotEmpty() || code.isNotEmpty() && word !in matches) return false
        val value = prefix + word
        if (value.isEmpty()) return false
        committing = true
        try {
            if (!commit(value)) return false
            // An editor may synchronously start a new field inside commitText.
            if (ticket == revision) {
                val selectedCode = code
                val top = word == matches.firstOrNull()
                reset()
                if (selectedCode.isNotEmpty()) learn(selectedCode, word, top)
            }
            return true
        } finally { committing = false }
    }
    val composing get() = code.isNotEmpty() || segments.isNotEmpty()
    fun confirm(): Boolean = select(revision, matches.firstOrNull().orEmpty())
}

internal class StrokeInputController(private val service: OpenLessImeService) {
    private val strokeRepository by lazy { StrokeInputRepository(service) }
    private var confirmedText = ""
    private var panel: ImeStrokePanel? = null
    private val input = StrokeComposition(::lookup, ::commitWord, { code, word, top ->
        if (service.personalizedLearningAllowed() && OpenLessAndroidPreferences.strokeUsageEnabled(service))
            strokeRepository.recordPick(code, word, top)
    }) { refreshPanel() }
    var strokeNumberMode = false
    private var numberSymbolMode = false
    private var symbolPageIndex = 0
    private val numberPanelSymbolPages = listOf(
        listOf("、", "。", "，", "；", "：", "？", "！", "…", "—", "～", "·", "（"),
        listOf("）", "《", "》", "“", "”", "‘", "’", "【", "】", "「", "」", "￥"),
        listOf("%", "#", "&", "*", "=", "/", "\\", "<", ">", "^", "_", "|"),
    )
    fun preloadAsync() = strokeRepository.preloadAsync()
    fun shutdown() = strokeRepository.shutdown()
    fun resetForModeSwitch() {
        panel?.cancelInteractions()
        panel = null
        resetForNewInputSession()
    }
    fun resetForNewInputSession() {
        panel?.cancelInteractions()
        strokeNumberMode = false
        numberSymbolMode = false
        symbolPageIndex = 0
        confirmedText = ""
        input.reset()
    }
    fun clearAfterFieldEmptied() {
        confirmedText = ""
        input.reset()
    }
    fun buildStrokeView(): View = buildPanel()
    fun buildStrokeNumberView(): View = buildPanel()
    private fun buildPanel(): View {
        panel?.cancelInteractions()
        return ImeStrokePanel(
            service, service.keyboardPalette(), service.buildKeyboardHeader(), service.isEnglishKeyboardUi(),
            onCommand = ::handleCommand,
            onText = { text -> input.dispatch(true) {
                if (isCurrentPanel() && (!input.composing || input.confirm())) commitDirect(text)
            } },
            onPunctuationPage = {},
            onFeedback = service::emitKeyFeedback,
            interactionPolicy = service.interactionPolicy(),
            onKeyboardChoice = service::selectKeyboardChoice,
            selectedKeyboard = service::selectedKeyboardChoice,
            onSystemInputMethod = service::showSystemInputMethodPicker,
        ).also { panel = it; refreshPanel() }
    }
    private fun isCurrentPanel() = service.inputMode == OpenLessImeService.InputMode.STROKE &&
        service.isInputViewShown && !service.isKeyboardEditingBlocked()
    fun cancelInteractions() { panel?.cancelInteractions() }
    fun applyInteractionPolicy(policy: ImeInteractionPolicy) { panel?.applyInteractionPolicy(policy) }
    fun setInteractionBlocked(blocked: Boolean) { panel?.setBlocked(blocked) }
    fun refreshPanel(): Boolean {
        val current = panel ?: return false
        current.render(input.prefix + service.displayStrokeCode(input.code), service.traditionalOutput,
            strokeNumberMode, numberSymbolMode, symbolPageIndex, numberPanelSymbolPages.size,
            numberPanelSymbolPages[symbolPageIndex], emptyList())
        val ticket = input.revision
        val words = if (input.code.isEmpty() && input.prefix.isNotEmpty()) listOf("") else input.matches.distinctBy(service::outputScript)
        current.submitCandidates(words.map { word ->
            ImeStrokePanel.Candidate(service.outputScript(input.prefix + word)) {
                if (current === panel && isCurrentPanel()) input.select(ticket, word)
            }
        })
        current.setBlocked(service.isKeyboardEditingBlocked())
        return true
    }
    private fun handleCommand(command: String) {
        if (!isCurrentPanel()) return
        if (command == "clear") { input.reset(); return }
        // A voice hold must never be replayed after the pointer has gone up.
        if (command == "voice" || command == "voice_hold") {
            service.startPanelVoice(hold = command == "voice_hold")
            return
        }
        input.dispatch(command == "segment" || command == "space" || command == "enter") {
            if (!isCurrentPanel()) return@dispatch
            when (command) {
                "h", "s", "p", "n", "z", "*" -> input.append(command)
                "segment" -> input.segment()
                "script" -> { service.toggleScriptPreference(); refreshPanel() }
                "space" -> if (input.composing) input.confirm() else commitDirect(" ")
                "backspace" -> if (!input.backspace()) { service.deleteBackward(); confirmedText = "" }
                "enter" -> if (input.composing) input.confirm() else service.sendEnterKey()
                "symbols", "numbers", "back", "toggle_symbols" -> {
                    strokeNumberMode = command != "back"
                    numberSymbolMode = command == "symbols" || command == "toggle_symbols" && !numberSymbolMode
                    symbolPageIndex = 0
                    refreshPanel()
                }
                "prev", "next" -> {
                    symbolPageIndex = (symbolPageIndex + if (command == "prev") -1 else 1).mod(numberPanelSymbolPages.size)
                    refreshPanel()
                }
            }
        }
    }
    private fun lookup(code: String, prefix: String, deliver: (List<String>) -> Unit) {
        if (service.isSensitiveField(service.currentInputEditorInfo)) { deliver(emptyList()); return }
        val context = if (service.personalizedLearningAllowed() && OpenLessAndroidPreferences.strokeAssociationEnabled(service))
            RimePrediction.append(confirmedText, prefix) else ""
        strokeRepository.searchAsync(code, context, deliver)
    }
    private fun commitWord(word: String): Boolean {
        if (!isCurrentPanel() || service.isSensitiveField(service.currentInputEditorInfo)) return false
        if (service.currentInputConnection?.commitText(service.outputScript(word), 1) != true) return false
        confirmedText = if (service.personalizedLearningAllowed()) RimePrediction.append(confirmedText, word) else ""
        return true
    }
    private fun commitDirect(text: String) {
        confirmedText = ""
        service.currentInputConnection?.commitText(text, 1)
    }
}
