package com.openless.app

import android.view.View

internal class StrokeInputController(private val service: OpenLessImeService) {
    private val strokeRepository by lazy { StrokeInputRepository(service) }

    private var strokeCode = ""
    private var strokeQueryEpoch = 0L
    private val wordSegments = mutableListOf<String>()
    private var lastStrokeCandidates: List<String> = emptyList()
    private var confirmedText = ""
    private var panel: ImeStrokePanel? = null
    private var candidateEntries = emptyList<CandidateSpec>()
    private var inputGeneration = 0L

    var strokeNumberMode = false
    private var numberSymbolMode = false
    private var symbolPageIndex = 0
    private val numberPanelSymbolPages = listOf(
        listOf("、", "。", "，", "；", "：", "？", "！", "…", "—", "～", "·", "（"),
        listOf("）", "《", "》", "“", "”", "‘", "’", "【", "】", "「", "」", "￥"),
        listOf("%", "#", "&", "*", "=", "/", "\\", "<", ">", "^", "_", "|"),
    )
    private var punctuationGroupIndex = 0
    private val punctuationGroups = listOf(
        listOf(",", "°", "?", "!", "~"),
        listOf(".", "、", ";", ":", "\""),
        listOf("(", ")", "[", "]", "-"),
        listOf("@", "#", "$", "%", "&"),
        listOf("*", "+", "=", "/", "_"),
    )

    fun preloadAsync() = strokeRepository.preloadAsync()

    fun shutdown() = strokeRepository.shutdown()

    fun resetForModeSwitch() {
        ++inputGeneration
        panel?.cancelInteractions()
        candidateEntries = emptyList()
        wordSegments.clear()
        lastStrokeCandidates = emptyList()
        strokeNumberMode = false
        numberSymbolMode = false
        symbolPageIndex = 0
        punctuationGroupIndex = 0
        strokeCode = ""
        strokeQueryEpoch++
        confirmedText = ""
    }

    fun resetForNewInputSession() {
        ++inputGeneration
        panel?.cancelInteractions()
        strokeNumberMode = false
        numberSymbolMode = false
        symbolPageIndex = 0
        confirmedText = ""
        strokeCode = ""
        strokeQueryEpoch++
        wordSegments.clear()
        lastStrokeCandidates = emptyList()
        candidateEntries = emptyList()
        refreshPanel()
    }

    fun clearAfterFieldEmptied() {
        confirmedText = ""
        if (service.inputMode == OpenLessImeService.InputMode.STROKE) abandonComposition()
    }

    fun buildStrokeView(): View = buildPanel()
    fun buildStrokeNumberView(): View = buildPanel()

    private fun buildPanel(): View {
        panel?.cancelInteractions()
        return ImeStrokePanel(
            service, service.keyboardPalette(), service.buildKeyboardHeader(), service.isEnglishKeyboardUi(),
            onCommand = ::handleCommand,
            onText = { text -> if (isCurrentPanel()) commitDirect(text) },
            onPunctuationPage = { step ->
                if (isCurrentPanel()) {
                    punctuationGroupIndex = (punctuationGroupIndex + step).mod(punctuationGroups.size)
                    refreshPanel()
                }
            },
            onFeedback = service::emitKeyFeedback,
            interactionPolicy = service.interactionPolicy(),
            onKeyboardChoice = service::selectKeyboardChoice,
        ).also {
            panel = it
            refreshPanel()
            if (strokeCode.isNotEmpty()) refreshStrokeCandidates(strokeCode)
        }
    }

    private fun isCurrentPanel(): Boolean =
        service.inputMode == OpenLessImeService.InputMode.STROKE && service.isInputViewShown && !service.isKeyboardEditingBlocked()

    fun cancelInteractions() { panel?.cancelInteractions() }
    fun applyInteractionPolicy(policy: ImeInteractionPolicy) { panel?.applyInteractionPolicy(policy) }
    fun setInteractionBlocked(blocked: Boolean) { panel?.setBlocked(blocked) }

    fun refreshPanel(): Boolean {
        val current = panel ?: return false
        val preview = android.text.TextUtils.concat(wordSegments.joinToString(""), service.displayStrokeCode(strokeCode))
        current.render(
            preview, service.traditionalOutput, strokeNumberMode, numberSymbolMode,
            symbolPageIndex, numberPanelSymbolPages.size,
            numberPanelSymbolPages[symbolPageIndex.coerceIn(numberPanelSymbolPages.indices)],
            punctuationGroups[punctuationGroupIndex],
        )
        val generation = inputGeneration
        current.submitCandidates(candidateEntries.map { entry ->
            ImeStrokePanel.Candidate(entry.label) {
                if (generation == inputGeneration && isCurrentPanel()) entry.action()
            }
        })
        current.setBlocked(service.isKeyboardEditingBlocked())
        return true
    }

    private fun handleCommand(command: String) {
        if (!isCurrentPanel()) return
        when (command) {
            "h", "s", "p", "n", "z", "*" -> appendStroke(command)
            "segment" -> segmentStroke()
            "script" -> {
                service.toggleScriptPreference()
                renderCandidateRow(lastStrokeCandidates)
            }
            "space" -> commitDirect(" ")
            "backspace" -> if (strokeNumberMode) service.deleteBackward() else deleteStroke()
            "enter" -> { abandonComposition(); service.sendEnterKey() }
            "clear" -> clearStrokes()
            "symbols" -> { strokeNumberMode = true; numberSymbolMode = true; symbolPageIndex = 0; refreshPanel() }
            "numbers" -> { strokeNumberMode = true; numberSymbolMode = false; symbolPageIndex = 0; refreshPanel() }
            "toggle_symbols" -> { numberSymbolMode = !numberSymbolMode; symbolPageIndex = 0; refreshPanel() }
            "prev" -> { symbolPageIndex = (symbolPageIndex - 1).mod(numberPanelSymbolPages.size); refreshPanel() }
            "next" -> { symbolPageIndex = (symbolPageIndex + 1).mod(numberPanelSymbolPages.size); refreshPanel() }
            "back" -> { strokeNumberMode = false; numberSymbolMode = false; symbolPageIndex = 0; refreshPanel() }
            "voice" -> {
                val startRecording = !strokeNumberMode
                strokeNumberMode = false
                numberSymbolMode = false
                symbolPageIndex = 0
                clearStrokes()
                service.inputMode = OpenLessImeService.InputMode.VOICE
                service.saveInputMode(service.inputMode)
                service.refreshInputView()
                if (startRecording && !service.recording) service.toggleDictation()
            }
        }
    }

    private fun appendStroke(stroke: String) {
        if (strokeCode.length >= 32) return
        if (strokeCode.isEmpty()) {
            lastStrokeCandidates = emptyList()
            renderCandidateRow(emptyList())
        }
        strokeCode += stroke
        updateStrokePreview()
        refreshStrokeCandidates(strokeCode)
    }

    private fun segmentStroke() {
        if (strokeCode.isEmpty()) return
        val candidate = lastStrokeCandidates.firstOrNull() ?: return
        wordSegments.add(candidate)
        strokeCode = ""
        strokeQueryEpoch++
        lastStrokeCandidates = emptyList()
        updateStrokePreview()
        renderCandidateRow(emptyList())
    }

    private fun updateStrokePreview() { refreshPanel() }

    private fun refreshStrokeCandidates(code: String) {
        val query = ++strokeQueryEpoch
        if (service.isSensitiveField(service.currentInputEditorInfo)) {
            renderCandidateRow(emptyList())
            return
        }
        val context = if (service.personalizedLearningAllowed() &&
            OpenLessAndroidPreferences.strokeAssociationEnabled(service)) {
            RimePrediction.append(confirmedText, wordSegments.joinToString(""))
        } else ""
        strokeRepository.searchAsync(code, context) { result ->
            if (query != strokeQueryEpoch || service.inputMode != OpenLessImeService.InputMode.STROKE) return@searchAsync
            lastStrokeCandidates = result
            renderCandidateRow(result)
        }
    }

    /** Renders the word-segment commit button followed by single-character candidates. */
    private fun renderCandidateRow(strokeMatches: List<String>) {
        val entries = mutableListOf<CandidateSpec>()
        if (wordSegments.isNotEmpty()) {
            val word = wordSegments.joinToString("")
            entries += CandidateSpec(service.outputScript(word)) { commitWord(word) }
        }
        strokeMatches.forEach { word ->
            entries += CandidateSpec(service.outputScript(word)) { commitStrokeCandidate(word) }
        }
        populateCandidateRow(entries)
    }

    private data class CandidateSpec(val label: String, val action: () -> Unit)

    private fun populateCandidateRow(specs: List<CandidateSpec>) {
        candidateEntries = specs
        refreshPanel()
    }

    private fun commitStrokeCandidate(candidate: String) {
        val code = strokeCode
        val wasTop = candidate == lastStrokeCandidates.firstOrNull()
        if (commitWord((wordSegments + candidate).joinToString("")) &&
            service.personalizedLearningAllowed() && OpenLessAndroidPreferences.strokeUsageEnabled(service) && code.isNotEmpty()) {
            strokeRepository.recordPick(code, candidate, wasTop)
        }
    }

    private fun commitWord(word: String): Boolean {
        if (word.isEmpty() || service.isSensitiveField(service.currentInputEditorInfo)) return false
        val connection = service.currentInputConnection ?: return false
        if (!connection.commitText(service.outputScript(word), 1)) return false
        confirmedText = if (service.personalizedLearningAllowed()) RimePrediction.append(confirmedText, word) else ""
        clearStrokes()
        return true
    }

    private fun deleteStroke() {
        if (strokeCode.isNotEmpty()) {
            strokeCode = strokeCode.dropLast(1)
            strokeQueryEpoch++
            updateStrokePreview()
            if (strokeCode.isNotEmpty()) {
                appendStroke("")
            } else {
                lastStrokeCandidates = emptyList()
                renderCandidateRow(emptyList())
            }
        } else if (wordSegments.isNotEmpty()) {
            wordSegments.removeAt(wordSegments.lastIndex)
            updateStrokePreview()
            renderCandidateRow(emptyList())
        } else {
            service.deleteBackward()
            confirmedText = ""
            populateCandidateRow(emptyList())
        }
    }

    private fun clearStrokes() {
        strokeCode = ""
        strokeQueryEpoch++
        wordSegments.clear()
        lastStrokeCandidates = emptyList()
        candidateEntries = emptyList()
        refreshPanel()
    }

    /** Clears pending stroke code, segments, and association context before direct field input. */
    private fun abandonComposition() {
        clearStrokes()
        confirmedText = ""
    }

    private fun commitDirect(text: String) {
        abandonComposition()
        service.currentInputConnection?.commitText(text, 1)
    }
}
