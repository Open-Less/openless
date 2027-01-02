package com.openless.app

import android.Manifest
import android.content.Context
import android.content.res.Configuration
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.icu.text.Transliterator
import android.inputmethodservice.InputMethodService
import android.os.Handler
import android.os.Looper
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast

/** Stable system IME surface; the native host optionally supplies scoped voice transport. */
class OpenLessImeService : InputMethodService(), OpenLessOverlayBridge.OverlayStateListener {
    internal enum class InputMode { VOICE, STROKE, CLIPBOARD, ENGLISH }
    private enum class ShiftState { OFF, SHIFT_ONCE, CAPS_LOCK }
    // Mirrors iOS's own ABC/123/#+= three-layer model exactly (see
    // buildKeyboardView()) instead of the old two-state symbolMode boolean,
    // which only ever had room for one merged symbol page.
    private enum class EnglishLayer { LETTERS, NUMBERS, SYMBOLS }
    // The English QWERTY panel's letter-input semantics — ENGLISH commits
    // each letter immediately (see commitEnglishChar()), PINYIN instead
    // routes letters into RimePinyinController's own encoding buffer and
    // only ever commits a chosen candidate. Long-press space toggles this
    // (see buildKeyboardView()'s spaceButton); the panel/View tree itself
    // is never rebuilt into a second layout for PINYIN — see
    // docs/pinyin-lite/phase-0-audit.md section 7.
    internal enum class LatinInputMode {
        ENGLISH,
        PINYIN;

        fun toggled(): LatinInputMode = if (this == ENGLISH) PINYIN else ENGLISH
    }

    private var liveIme: ImeLiveSession? = null
        set(value) {
            if (field !== value) toolLease = null
            field = value
        }
    private var toolLease: (() -> Boolean)? = null
    private var liveImePort: AndroidImeLivePort? = null
    private var liveImeDecoder: ImeLiveRimeDecoder? = null
    private var liveImeSerial = 0L
    private val liveWriterOwner = ImeWriterOwner()
    @Volatile private var liveQuarantined = false
        get() = field || liveWriterOwner.blocked
        set(value) { field = value; if (value) liveWriterOwner.quarantine() else liveWriterOwner.newEditor() }

    private var keyboardSwitchGeneration = 0L
    private var pendingKeyboardChoice: (() -> Unit)? = null

    private fun localChineseMode(): String? {
        if (inputMode != InputMode.ENGLISH || latinInputMode != LatinInputMode.PINYIN ||
            liveIme != null || draftPurpose == DraftPurpose.PHRASE) return null
        val type = currentInputEditorInfo?.inputType ?: return null
        if (type and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT || ImeLearningPolicy.isPassword(type)) return null
        return getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("ime_keyboard_choice", null)
            ?.takeIf { it in ImeChineseCodes.modes }
    }
    private fun writeInk(first: String): ((String) -> Unit)? {
        if (dictationEditingLocked() || pendingKeyboardChoice != null || localChineseMode() != "handwriting") return null
        if (commitPinyinText(first) != ImePendingWrite.Outcome.APPLIED) {
            updateStatus("上屏未确认，请检查输入框")
            return null
        }
        val output = outputScript(first)
        val anchor = runCatching { currentEnglishWordAnchor(output) }.getOrNull()
        return correct@{ alternative ->
            if (dictationEditingLocked() || pendingKeyboardChoice != null || liveQuarantined || localChineseMode() != "handwriting") return@correct
            // Select only the last committed code point. Never backspace at a moved cursor.
            if (anchor == null || anchor != runCatching { currentEnglishWordAnchor(output) }.getOrNull()) {
                updateStatus("输入框已变化，未替换手写字")
                return@correct
            }
            val connection = anchor.editor.connection
            val end = anchor.editor.offset
            val start = end - Character.charCount(output.codePointBefore(output.length))
            connection.beginBatchEdit()
            try {
                if (connection.setSelection(start, end)) {
                    commitPinyinText(alternative.takeLast(Character.charCount(alternative.codePointBefore(alternative.length))))
                }
            } finally { connection.endBatchEdit() }
        }
    }
    private val localChinese by lazy {
        ImeLocalChineseSession(this, ::localChineseMode, { typingPanel }, autoWrite = ::writeInk,
            onUnhandled = ::handleTypingAction) { text ->
            if (!dictationEditingLocked() && pendingKeyboardChoice == null && localChineseMode() != null) {
                commitPinyinText(text).also {
                    if (it != ImePendingWrite.Outcome.APPLIED) updateStatus("上屏未确认，请检查输入框")
                }
            } else ImePendingWrite.Outcome.NOT_SENT
        }
    }
    private fun stopLiveIme(preservePresentation: Boolean = false) {
        localChinese.reset()
        keyboardSwitchGeneration++
        pendingKeyboardChoice = null
        presentationBeforeConfiguration=presentationBeforeConfiguration?.copy(tools=false,feature=false,ai=false,ink=false,computer=false,session=null)
        restoreComputerLanguage()
        temporaryFeature=null
        keyboardModeBeforeFeature=null
        // Establish closing synchronously, before detaching the old renderer. Completion
        // drains off the UI thread; all writer admission stays barred meanwhile.
        liveIme?.let { liveWriterOwner.retire(it) }
        typingPanel?.clearExperiment(preservePresentation = preservePresentation)
        liveIme = null; liveImePort = null
        typingPanel?.setClipboardSuggestion(null,{},{})
        typingPanel?.setLiveSuggestionChips(emptyList())
        typingPanel?.submitCandidates(emptyList(),null,null)
        liveImeDecoder?.close(); liveImeDecoder = null
    }
    private fun liveHandoff(preservePresentation:Boolean=false): Boolean {
        if (liveQuarantined) return false
        val active = liveIme ?: return true
        if (!active.handoffIdle()) { updateStatus("请先确认事务草稿或检查目标文本"); return false }
        liveIme = null; liveImePort = null; typingPanel?.clearExperiment(preservePresentation=preservePresentation,preserveTouch=preservePresentation); liveImeDecoder?.close(); liveImeDecoder = null
        typingPanel?.setLiveSuggestionChips(emptyList());typingPanel?.setClipboardSuggestion(null,{},{})
        return true
    }
    @Volatile private var temporaryFeature: String? = null
    private var beforeComputerLanguage: LatinInputMode? = null
    private fun restoreComputerLanguage() {
        beforeComputerLanguage?.let { latinInputMode = it }
        beforeComputerLanguage = null
    }
    private fun computerOpen() = temporaryFeature == "computer" || typingPanel?.computerPanelShowing == true
    internal fun exitTypingFeature() {
        restoreComputerLanguage()
        val actor=liveIme
        val restore=keyboardModeBeforeFeature
        keyboardModeBeforeFeature=null
        if (actor == null) { temporaryFeature=null; return }
        val toolsOnly = temporaryFeature != null
        // Revoke before leaveTool can schedule work. A private port is never reusable.
        temporaryFeature=null
        toolLease=null
        actor.leaveTool(toolsOnly)
        // A tool that replaced a local 九键/双拼/五笔/手写/笔画 keyboard must hand the
        // surface back to that local session, not keep a tool-only actor that would
        // render the 26-key layout after the panel closes.
        if (toolsOnly) restoreKeyboardAfterFeature(restore)
    }
    // Only display work is conflated. Decoder operations and
    // every InputConnection/native write remain on their original ordered paths.
    private val displayMain = android.os.Handler(Looper.getMainLooper())
    internal val displayTrace = ImeUiTrace()
    private val displayMailbox = ImeFrameMailbox<() -> Unit>(
        { frame -> displayMain.post { android.view.Choreographer.getInstance().postFrameCallback { frame() } } },
        { it() }, displayTrace)
    internal fun allowLiveCursorContext(computer: Boolean): Boolean =
        !computer && currentInputEditorInfo?.let {
            ImePrivacyPolicy.allowsCursorContext(it.inputType, it.imeOptions, it.packageName)
        } == true && OpenLessAndroidPreferences.cursorContextEnabled(this)

    private fun startLiveImeIfAllowed() {
        // Phrase drafts use the local draft connection, never an actor bound to the host.
        val feature = temporaryFeature
        // Ordinary English uses commitText plus anchored word suggestions, not an actor draft.
        if (latinInputMode == LatinInputMode.ENGLISH && feature == null) return
        val computer = feature == "computer"
        val tool = feature == "polish" || feature == "translation" || computer
        if (draftPurpose == DraftPurpose.PHRASE || (localChineseMode() != null &&
            (!tool || localChinese.composing))) return
        if (liveIme != null || liveQuarantined || inputMode != InputMode.ENGLISH || recording || processing) return
        val prefs = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
        // Ordinary keyboard decoding is first-class. The experiment flag controls extras,
        // not whether a selected local keyboard can produce candidates.
        if (currentInputEditorInfo == null ||
            (currentInputEditorInfo.inputType and InputType.TYPE_MASK_CLASS) != InputType.TYPE_CLASS_TEXT ||
            !ImeLearningPolicy.allowsLearning(currentInputEditorInfo.inputType,currentInputEditorInfo.imeOptions) ||
            ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0) ||
            ImeEditorFieldPolicy.prefersNumeric(currentInputEditorInfo?.inputType ?: 0)) return
        if (!rimePinyinController.isEmpty()) return
        val connection = currentInputConnection ?: return
        if (runCatching { org.json.JSONObject(OpenLessNative.nativeImeActorLiveCall("capabilities", "", "")).optBoolean("ok", false) }.getOrDefault(false).not()) return
        val serial = ++liveImeSerial
        val contactsLease = ImeContactNames.lease(this)
        val port = AndroidImeLivePort(connection, serial.toString(),
            alive = { liveImeSerial == serial && currentInputConnection === connection && contactsLease.valid() },
            normalField = { currentInputEditorInfo != null && ((currentInputEditorInfo?.inputType ?: 0) and InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT && ImeLearningPolicy.allowsLearning(currentInputEditorInfo?.inputType ?: 0,currentInputEditorInfo?.imeOptions ?: 0) })
        // Only ordinary transactional input needs a verifiable host document. Extension
        // requests operate on the panel's own document, never the host selection.
        var toolOwner: ImeLiveSession? = null
        val activeTool: () -> Boolean = activeTool@{
            val owner = toolOwner ?: return@activeTool false
            if (liveImeSerial != serial || temporaryFeature != feature || liveIme !== owner) return@activeTool false
            if (!computer && liveIme?.editingToolDraft != true) return@activeTool false
            if (currentInputConnection !== connection || !contactsLease.valid()) return@activeTool false
            val editor = currentInputEditorInfo ?: return@activeTool false
            if (editor.inputType and InputType.TYPE_MASK_CLASS != InputType.TYPE_CLASS_TEXT) return@activeTool false
            if (!ImeLearningPolicy.allowsLearning(editor.inputType, editor.imeOptions)) return@activeTool false
            if (ImeLearningPolicy.isPassword(editor.inputType)) return@activeTool false
            true
        }
        val sessionPort = if (computer) {
            // Private empty document: neither existing host text nor unconfirmed spelling is transmitted.
            ImeToolPort(serial.toString(), activeTool, computer = true) { text ->
                typingPanel?.computerStrip?.accept(text) == true
            }
        } else if (tool) ImeToolPort(serial.toString(), activeTool) { connection.commitText(it, 1) } else {
            if (runCatching { port.readNow() }.getOrNull() == null) return
            port
        }
        rimePinyinController.clear(); englishComposingWord.clear(); invalidateEnglishCandidates()
        val proConfig = ImeKeyboardModeConfig.sessionConfig(prefs, temporaryFeature).apply {
            put("traditional", ImeScriptPreference.read(this@OpenLessImeService))
        }
        val scheme = proConfig.optString("scheme", "full")
        val pinyin = computer || latinInputMode == LatinInputMode.PINYIN
        val decoder = ImeLiveRimeDecoder(this, pinyin, scheme,
            fullPinyinRecall = pinyin && scheme == "full" && !proConfig.optBoolean("t9"),
            toolEditor = proConfig.optBoolean("tool_editor"),
            allowSavedPhrases = personalizedLearningAllowed())
        lateinit var model: ImeLiveSession
        model = ImeLiveSession(OpenLessNative::nativeImeActorLiveCall, sessionPort, decoder,
            render = { draft, rows, hint ->
                ImeFrameTrace.mark("OL.ime.engine")
                val presentation = model.presentationSequence
                val formatted = model.presentedSpelling
                displayMailbox.offer display@{
                if (liveIme !== model || !model.canPresent(presentation)) return@display
                if(!contactsLease.valid()){liveQuarantined=true;stopLiveIme();updateStatus("联系人来源或授权已变更，请重新聚焦");return@display}
                typingPanel?.setStudioOwner(model)
                typingPanel?.showHandwritingKeyboard(model.handwritingEnabled && prefs.getString("ime_keyboard_choice", null) == "handwriting")
                val spelling = if (feature == "translation" && !model.t9Enabled) model.toolPinyinTail(draft) else draft
                val cursor = model.draftCursor
                typingPanel?.setDraftCursor(if (cursor < 0) cursor else (cursor - (draft.length - spelling.length)).coerceIn(0, spelling.length), resubmit = false)
                if (model.blocked) liveQuarantined = true
                typingPanel?.setExperimentalHistory(rows.filter{it.id.startsWith("clip")}.map{row->ImeTypingPanel.Candidate(row.text,{model.clipboardAction(row)})})
                typingPanel?.setExperimentalT9(model.t9Enabled,rows.filter{it.id.startsWith("t9:")}.map{row->ImeTypingPanel.Candidate(row.text,{model.selectT9(row)})})
                val candidateRevision = rows.firstOrNull()?.revision
                typingPanel?.setRetryableCandidatePagination(model.retryablePageLoader(candidateRevision), model to candidateRevision)
                val visibleRows = rows.filterNot { it.id.startsWith("suggestion:") || it.id.startsWith("t9:") || it.id.startsWith("clip") }
                // Ordinary pinyin only: extension/tool drafts and sensitive fields stay untraced.
                val tracePinyin = pinyin && feature == null && draft.isNotEmpty() && draft.all { it in 'a'..'z' || it == '\'' }
                if (tracePinyin) {
                    ImeDebugTrace.pinyinSegment(draft)
                    ImeDebugTrace.candidateConsumption(draft.length, visibleRows.map { it.consumeEnd })
                }
                typingPanel?.submitCandidates(visibleRows.mapIndexed { index, row ->
                    val identity = ImeCandidateIdentity(row.text,"actor:${row.id.substringBefore(':')}","${row.id}:${row.text}",Triple(model,row.id,row.revision))
                    ImeTypingPanel.Candidate(
                    if (row.handwriting && prefs.getBoolean(ImeInkOptions.PINYIN, false)) ImeInkReader.label(row.text)
                    else decoder.label(draft, row.text), {
                    if (tracePinyin) ImeDebugTrace.candidatePick(index, identity.source, visibleRows.size, consumeEnd = row.consumeEnd)
                    when { row.id=="clear_recall" -> model.clearField(true); row.id=="delete_recall" -> model.deleteGesture(0,true,true); row.id.startsWith("clip") -> model.clipboardAction(row); row.id.startsWith("t9:") -> model.selectT9(row); row.id.startsWith("suggestion:") -> model.chooseSuggestion(row); row.id=="glide" -> model.chooseGlide(row); row.id=="prediction" -> model.choosePrediction(row); else -> model.choose(row) }
                }, if(row.id.toLongOrNull()?.let{it>0}==true) ({ showLiveCandidateActions(model,row) }) else null,
                    identity) },
                    spelling.takeIf { it.isNotEmpty() }, hint, composition = spelling.takeIf { it.isNotEmpty() }?.let { Triple(model, it, candidateRevision) },
                    displayFrame = true, formatted = formatted)
                // The strip refreshes its Send gate from the actor draft. A local
                // computer commit only retires that draft after this render, and
                // the port's insert callback ran earlier, so re-evaluate it here.
                // Defer one main-loop turn: the actor's own queue slot is still
                // occupied while this frame is posted, so a direct check would
                // read the pre-commit busy state and leave Send disabled.
                if (typingPanel?.computerPanelShowing == true) {
                    android.os.Handler(android.os.Looper.getMainLooper()).post {
                        typingPanel?.computerStrip?.refreshState()
                    }
                }
                typingPanel?.submitExperimentActions(model, draft.isEmpty(), {requestLiveHistory(model)}, {requestSystemCode(model)})
                // onUpdateSelection may run during a native write, before its ACK clears raw.
                calculation = if (draft.isEmpty() && inlineAllowed()) port.last?.let { snapshot ->
                    val selection = snapshot.state.getJSONObject("selection")
                    if (selection.getInt("start") == selection.getInt("end")) ImeCalculation.from(snapshot.before) else null
                } else null
                typingPanel?.setLiveSuggestionChips(rows.filter{it.id.startsWith("suggestion:")}.map{row->ImeTypingPanel.Candidate(row.text,{if(liveIme===model)model.chooseSuggestion(row)})})
                renderClipboardQuickChip()
                if (model.blocked) updateStatus(hint)
            } },
            exited = { android.os.Handler(Looper.getMainLooper()).post { if (liveIme === model) { temporaryFeature=null;liveIme = null; liveImePort = null
                // Keep the current keyboard form/font instead of snapping back to the
                // plain 26-key Normal layout, then repaint the mode the user is on.
                typingPanel?.clearExperiment(preservePresentation = true); decoder.close(); liveImeDecoder = null
                renderTypingKeyboard(); refreshLatinCandidateBar() } } },
            learning = !computer && prefs.getBoolean("ime_actor_enabled", false) && prefs.getBoolean("ime_actor_learning", false) && personalizedLearningAllowed() && ImeContactNames.names(this).isEmpty(),
            // Computer and tool panels own a private empty document, not the host composition.
            localDocument = tool,
            // Cursor context / next-word prediction: password fields, hosts with
            // IME_FLAG_NO_PERSONALIZED_LEARNING and sensitive packages stay out.
            contextEnabled = allowLiveCursorContext(computer),
            calibration = !computer && prefs.getBoolean("ime_actor_enabled", false) && prefs.getBoolean("ime_actor_calibration", false), english = !computer && latinInputMode == LatinInputMode.ENGLISH,
            hostScene = currentInputEditorInfo?.let { ImeHostScene.classify(it.packageName, it.inputType, it.imeOptions) },
            rank32Enabled = prefs.getBoolean("ime_actor_enabled", false) && prefs.getBoolean("ime_rank32_enabled", false),
            proConfig = proConfig.toString(),
            // Private tool text is not an uncommitted host composition.
            preserveDraft = { text, reason -> if (!computer) android.os.Handler(Looper.getMainLooper()).post {
                if (tool && (liveIme !== model || !activeTool())) return@post
                val recoverable = !tool && text.isNotEmpty()
                if(recoverable) (getSystemService(CLIPBOARD_SERVICE) as android.content.ClipboardManager).setPrimaryClip(android.content.ClipData.newPlainText("OpenLess 未提交草稿",text))
                val message=reason+if(recoverable)"；未提交草稿已复制，可粘贴继续" else ""
                updateStatus(message)
                android.widget.Toast.makeText(this,message,android.widget.Toast.LENGTH_LONG).show()
            } },
            writerOwner = liveWriterOwner,
            recognizeHandwriting = { strokes -> ImeInkReader.recognize(this, strokes).map { it.text to it.confidence } },
            scriptChanged = { value -> android.os.Handler(Looper.getMainLooper()).post {
                traditionalOutput=value;ImeScriptPreference.write(this,value)
            } },
            studio = {state->android.os.Handler(Looper.getMainLooper()).post{if(liveIme===model){typingPanel?.setStudioOwner(model);typingPanel?.renderStudio(state)}}},
            cloudTranslate = {handle,frame->OpenLessNative.nativeInvoke("ime_translate",org.json.JSONObject().put("handle",handle).put("frame",frame).toString())},
            cloudAi = {handle,frame->OpenLessNative.nativeInvoke("ime_ai",org.json.JSONObject().put("handle",handle).put("frame",frame).toString())},
            clipboardHistory = {val now=System.currentTimeMillis();org.json.JSONArray().also{array->OpenLessClipboardHistory.load(this).filter{it.timestamp in 1..now}.sortedWith(compareByDescending<ClipboardEntry>{it.favorite}.thenByDescending{it.timestamp}).take(20).forEach{array.put(org.json.JSONObject().put("text",it.text).put("age_ms",now-it.timestamp).put("pinned",it.favorite))}}})
        model.doubleSpaceEnabled=!computer && prefs.getBoolean("ime_double_space",false)
        model.autoSpaceLetters=prefs.getBoolean("ime_auto_space_letters",false)
        model.autoSpaceDigits=prefs.getBoolean("ime_auto_space_digits",false)
        liveIme = model; liveImePort = port.takeUnless { tool }; liveImeDecoder = decoder
        if (tool) {
            toolOwner = model
            toolLease = activeTool
        }
        typingPanel?.onPresentationChanged={window?.window?.decorView?.requestLayout()}
        typingPanel?.onLocalCard={owner->if(liveIme===owner&&!owner.blocked)owner.localCardSource{text,snapshot->android.os.Handler(Looper.getMainLooper()).post {
            val anchor=typingPanel?:return@post
            val info=currentInputEditorInfo?:return@post
            val alive={liveIme===owner&&!owner.blocked&&currentInputConnection===connection&&contactsLease.valid()}
            if(!alive())return@post
            val insert:((java.io.File)->String)?=if(ImeTextCard.accepts(info))({file->
                val current=port.readNow()
                if(!alive()||!owner.imageInsertionReady(text)||current?.state?.toString()!=snapshot.state.toString())"输入框已变化，请重新预览"
                else if(!owner.handoffImage(text))"事务尚未移交，未插入图片"
                else {
                    // Image writes have no textual readback. Revoke the actor before dispatch;
                    // exception/false/Unknown never trigger legacy insertion or an automatic retry.
                    liveQuarantined=true;stopLiveIme()
                    runCatching{if(ImeTextCard.insert(this,connection,info,file))"已请求插入，请检查宿主" else "宿主拒绝图片；可保存或分享"}.getOrElse{"插入结果未知，请检查宿主；未重试"}
                }
            })else null
            ImeTextCard.preview(anchor,text,{currentInputConnection===connection&&liveImeSerial==serial&&contactsLease.valid()&&!isSensitiveField(currentInputEditorInfo)},insert)
        }}}

        val lexiconDir = java.io.File(filesDir, "ime-native-assets-v1")
        model.start(org.json.JSONObject().put("dataset", "11").put("replica", "auto")
            .put("asset_dir", lexiconDir.absolutePath)
            .put("native_asset_dir", lexiconDir.absolutePath)
            .put("personal_dir", java.io.File(filesDir, "ime-native-personal-v1").apply { mkdirs() }.absolutePath).toString()) {
            // Runs on the actor worker, not the UI thread. No runtime network access.
            OpenLessRime.prepareNativeLexicon(this)
        }
        // Attach immediately so overlay handwriting is available before the first
        // asynchronous render callback (which otherwise leaves studioOwner null).
        typingPanel?.setStudioOwner(model)
        if (prefs.getBoolean("ime_actor_clear_requested", false)) model.clearPersonal {
            prefs.edit().putBoolean("ime_actor_clear_requested", false).apply()
            android.os.Handler(Looper.getMainLooper()).post { if(liveIme===model)typingPanel?.refreshSymbolLayouts(model) }
        }
    }

    private var lastCancelledImeRequest = 0L
    private var imeRequestId = 0L
    private var imeSessionId: String? = null
    private var typingVoiceOwner: ImeRequestOwner? = null
    private var activeImeOwner: ImeRequestOwner? = null
    private val imeFrameGate = ImeScopedFrameGate()
    private var externalVoiceSessionId: String? = null
    private var imeStopRequested = false
    private var imeCaptureEnded = false
    private var externalRecording = false
    private var externalProcessing = false
    private var microphoneGranted = false
    private var pendingCloudArm = false
    private var pendingImeStop = false
    private var cloudNoteDestination: Pair<String, String>? = null
    private val nativeProducerBridge: OpenLessProducerCaptureBridge?
        get() = (application as? OpenLessProducerCaptureOwner)?.producerCaptureBridge
    private val producerBinding by lazy { ImeProducerCaptureBinding(nativeProducerBridge) }
    private var producerViewActive = false
    private val handler = Handler(Looper.getMainLooper())
    private val transcript = ImeTranscript()
    private var streamingPreview: ImeStreamingPreview? = null
    private fun discardStreamingPreview() {
        val preview = streamingPreview ?: return
        streamingPreview = null
        preview.finish(currentInputConnection, null)
    }
    private var speechDraft: ImeSpeechDraft? = null
    private var speechPreedit: AndroidSpeechPreedit? = null
    private var speechFrame: ImeSpeechFrame? = null
    private var speechPreview: TextView? = null
    private var speechConfirm: android.widget.Button? = null
    private var speechWords:android.widget.LinearLayout?=null
    private var speechWriteRevision = 0L
    private var speechWritten = ""
    private var speechFinished = false
    private var speechNativeAllowed = true
    private fun closeSpeechDraft() {
        // [cfix] Clear our composing span before dropping the owner so a
        // cancelled partial does not remain in the editor (revoke alone
        // only flips a flag). Drift cases revoke without deleting text.
        speechPreedit?.clearComposing();speechPreedit=null
        speechDraft?.close();speechDraft=null;speechFrame=null
        speechPreview?.visibility=View.GONE;speechConfirm?.visibility=View.GONE;speechWords?.removeAllViews()
    }
    private fun beginSpeechDraft(start:()->Unit): Boolean {
        closeSpeechDraft()
        val prefs=getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
        if(liveQuarantined || nativeProducerBridge==null || !prefs.getBoolean("ime_actor_enabled",false) ||
            !prefs.getBoolean("ime_speech_draft",false) || draftEdit!=null || cloudNoteArmed || quickNoteArmed || isSensitiveField(currentInputEditorInfo))return false
        val connection=currentInputConnection?:return false
        val epoch=sessionEpoch
        speechWriteRevision=0;speechWritten="";speechFinished=false;speechNativeAllowed=true
        val p=AndroidSpeechPreedit(connection,epoch.coerceAtLeast(1),imeRequestId,
            {sessionEpoch==epoch && currentInputConnection===connection && isInputViewShown},
            {!isSensitiveField(currentInputEditorInfo)},enabled=true)
        speechPreedit=p
        speechNativeAllowed=p.acquire()
        lateinit var owner:ImeSpeechDraft
        owner=ImeSpeechDraft(epoch.coerceAtLeast(1),OpenLessNative::nativeImeActorLiveCall,OpenLessNative::nativeInvoke,
            {frame->handler.post {
                if(speechDraft!==owner || sessionEpoch!=epoch)return@post
                if(isSensitiveField(currentInputEditorInfo)){cancelImeSession();closeSpeechDraft();return@post}
                speechFrame=frame
                if(speechNativeAllowed && !frame.revoked && !speechFinished && frame.text.isNotEmpty() &&
                    (frame.text!=speechWritten || frame.settled)) {
                    if(p.apply(++speechWriteRevision,frame.text,frame.settled)) {
                        speechWritten=frame.text;if(frame.settled)speechFinished=true
                    }else if(!p.staleFrame){ p.revoke();speechNativeAllowed=false;if(p.touched){liveQuarantined=true;owner.revoke()} }
                }
                paintSpeechPreview()
            }}, {handler.post { if(speechDraft===owner){
                if(isSensitiveField(currentInputEditorInfo)){cancelImeSession();return@post}
                if(imeSessionId==null && speechFrame==null){cancelImeSession();setState("error","实时草稿需独立 ASR 渠道，请检查设置")}
                else updateStatus("语音草稿保留，润色不可用")
            } }}, {handler.post {if(speechDraft===owner && sessionEpoch==epoch){
                if(isSensitiveField(currentInputEditorInfo)||currentInputConnection!==connection){cancelImeSession();return@post}
                speechNativeAllowed=speechNativeAllowed && p.bindCore(owner::lease)
                start()
            }}}, allowed={sessionEpoch==epoch && currentInputConnection===connection && !isSensitiveField(currentInputEditorInfo)})
        speechDraft=owner
        return true
    }
    private fun paintSpeechPreview() {
        val f=speechFrame?:return
        speechPreview?.apply { text=if(f.suggestion!=null) "${f.text}\n迟到润色建议（未采用）：${f.suggestion}" else f.text
            visibility=if(text.isNotEmpty())View.VISIBLE else View.GONE }
        speechWords?.apply {
            removeAllViews()
            if(!f.revoked)f.words.forEachIndexed{word,w->addView(android.widget.Button(this@OpenLessImeService).apply{text=w.original;setOnClickListener{
                val owner=speechDraft?:return@setOnClickListener
                val labels=(listOf(w.original)+w.alternatives).toTypedArray()
                val dialog=android.app.AlertDialog.Builder(this@OpenLessImeService).setTitle("词级替代：${w.original}").setItems(labels){_,choice->
                    if(speechDraft===owner&&speechFrame?.revision==f.revision){val evidence=if(speechNativeAllowed)speechPreedit?.choiceEvidence()else null;if(!speechNativeAllowed||evidence!=null)owner.chooseWord(f.revision,word,choice,evidence)}
                }.create()
                dialog.window?.setType(android.view.WindowManager.LayoutParams.TYPE_APPLICATION_ATTACHED_DIALOG);dialog.window?.attributes=dialog.window?.attributes?.apply{token=windowToken};dialog.show()
            }})}
        }
        speechConfirm?.apply {
            if(f.words.isNotEmpty()&&!f.settled){visibility=View.VISIBLE;isEnabled=true;text="完成词级选择";setOnClickListener{speechDraft?.finishWords()};return@apply}
            setOnClickListener{confirmSpeechDraft()}
            visibility=if(f.settled && f.target.isNotEmpty() && !speechFinished)View.VISIBLE else View.GONE
            isEnabled=speechPreedit?.touched!=true
            val canConfirm=!liveQuarantined&&speechNativeAllowed&&speechPreedit?.valid==true
            text=if(!isEnabled)"仅预览：请检查编辑器，不重复写入" else if(canConfirm)"确认草稿上屏" else "复制草稿（不写入编辑器）"
            if(!canConfirm)setOnClickListener{copySpeechDraft()}
        }
    }
    private fun confirmSpeechDraft() {
        val f=speechFrame?:return
        if(isSensitiveField(currentInputEditorInfo)){cancelImeSession();closeSpeechDraft();return}
        if(!f.settled || f.target.isEmpty() || speechPreedit?.touched==true)return
        val p=speechPreedit
        if(liveQuarantined || !speechNativeAllowed || p?.valid!=true){
            // Revocation after painting a confirm button is preview-only. Never silently
            // change that tap into clipboard export; a separately labelled tap is required.
            speechNativeAllowed=false;paintSpeechPreview();return
        }
        // Re-read the original anchor and consume a one-shot native/Core lease plan.
        if(p.confirmOnce(++speechWriteRevision,f.target)){
            speechFinished=true;closeSpeechDraft()
        }else{
            speechNativeAllowed=false
            if(p.touched){liveQuarantined=true;speechDraft?.revoke()}
            paintSpeechPreview()
        }
    }

    private fun copySpeechDraft() {
        val f=speechFrame?:return
        if(isSensitiveField(currentInputEditorInfo)){cancelImeSession();closeSpeechDraft();return}
        if(!f.settled || f.target.isEmpty() || speechPreedit?.touched==true)return
        getSystemService(android.content.ClipboardManager::class.java)
            ?.setPrimaryClip(android.content.ClipData.newPlainText("语音草稿",f.target))
        closeSpeechDraft()
    }

    private fun updateProducerTarget(attribute: EditorInfo?, newTarget: Boolean = false) {
        if (nativeProducerBridge == null) return
        val known = attribute != null && attribute.inputType != InputType.TYPE_NULL &&
            !attribute.packageName.isNullOrBlank()
        val attached = currentInputConnection != null
        val sensitive = !known || isSensitiveField(attribute) ||
            ImeLearningPolicy.isPassword(attribute?.inputType ?: InputType.TYPE_NULL)
        if (newTarget) producerBinding.bindTarget(known, attached, sensitive)
        else producerBinding.update(producerViewActive, known, attached, sensitive)
    }

    private fun revokeProducerTarget() {
        if (nativeProducerBridge == null) return
        producerViewActive = false
        producerBinding.revoke()
    }

    private fun sendImeCommand(action: String, cursorContext: AndroidCursorContext? = null): Boolean = try {
        check(speechDraft==null || action in listOf("start","stop","cancel"))
        val request = org.json.JSONObject().apply {
            put("action", action)
            put("requestId", imeRequestId)
            imeSessionId?.let { put("sessionId", it) }
            if (action == "stop") floatingRelease?.writeTo(this)
            if (action == "stop" && floatingRelease == null && polishStyleId != null) put("styleId", polishStyleId)
            put("translation", typingVoiceRelease == ImeVoiceSlide.Target.TRANSLATE)
            put("raw", rawModeArmed || speechDraft!=null)
            put("polish", action == "stop" && typingVoiceRelease == ImeVoiceSlide.Target.POLISH && speechDraft == null)
            put("quickNote", quickNoteArmed && speechDraft==null)
            put("cloud", cloudNoteArmed && speechDraft==null)
            // Core builds the prompt envelope; only the session's "start" carries the snapshot.
            if (action == "start" && cursorContext != null) {
                cursorContext.packageName?.let { put("frontApp", it) }
                put("cursorBefore", cursorContext.before)
                put("cursorAfter", cursorContext.after)
            }
        }
        val json = request.toString()
        val reply = if (nativeProducerBridge != null) {
            // queued is admission only; actual session identity still comes from imeSessionListener.
            if (action != "cancel") updateProducerTarget(currentInputEditorInfo)
            producerBinding.command(action, json) { OpenLessNative.nativeImeCommand(it) }
        } else OpenLessNative.nativeImeCommand(json)
        val response = org.json.JSONObject(reply)
        check(response.optBoolean("ok")) { response.optString("error", "IME command failed") }
        true
    } catch (_: Throwable) {
        setState("error", ui("语音操作失败，请重试", "Voice operation failed; please retry"))
        false
    }

    /** Snapshot of the text around the caret for this recording; must run when recording starts, never at stop. Logs metadata only. */
    private fun captureCursorContext(): AndroidCursorContext? {
        if (!OpenLessAndroidPreferences.cursorContextEnabled(this)) return null
        val started = android.os.SystemClock.elapsedRealtime()
        val editor = currentInputEditorInfo
        val connection = currentInputConnection
        val captured = if (editor == null || connection == null) null else ImePrivacyPolicy.captureCursorContext(
            enabled = true, inputType = editor.inputType, imeOptions = editor.imeOptions, packageName = editor.packageName,
            readBefore = { connection.getTextBeforeCursor(it, 0) }, readAfter = { connection.getTextAfterCursor(it, 0) })
        android.util.Log.i("OpenLessImeService", "cursor-context android status=${if (captured == null) "none" else "ok"} " +
            "source=input_connection before_chars=${captured?.before?.length ?: 0} after_chars=${captured?.after?.length ?: 0} " +
            "package=${editor?.packageName} elapsed_ms=${android.os.SystemClock.elapsedRealtime() - started}")
        return captured
    }

    private fun cancelImeSession() {
        discardStreamingPreview()
        transcript.clear()
        closeSpeechDraft()
        if (imeRequestId != 0L) { lastCancelledImeRequest = imeRequestId; sendImeCommand("cancel") }
        imeRequestId = 0L
        imeSessionId = null
        typingVoiceOwner = null
        imeFrameGate.finish(activeImeOwner)
        activeImeOwner = null
        imeStopRequested = false
        imeCaptureEnded = false
        recording = false
        processing = false
        pendingImeStop = false
        cloudNoteDestination = null
        pendingCloudArm = false
        cloudNoteSubmitting = false
        renderVoiceUi()
    }

    private fun stopImeSession() {
        transcript.clear()
        if(isSensitiveField(currentInputEditorInfo)){cancelImeSession();return}
        imeStopRequested = true
        imeCaptureEnded = true
        if (imeSessionId == null) pendingImeStop = true
        else if (!sendImeCommand("stop")) { discardStreamingPreview(); recording = false; processing = false }
    }

    private fun onImeSessionEvent(json: String) {
        val event = runCatching { org.json.JSONObject(json) }.getOrNull() ?: return
        if (event.optLong("requestId") != imeRequestId || imeRequestId == 0L) {
            event.optString("sessionId").takeIf { it.isNotBlank() }?.let(imeFrameGate::retire)
            if (event.optLong("requestId") == lastCancelledImeRequest && event.optString("error") == "Persistence") {
                Toast.makeText(this, ui("录音清理失败，重新打开应用后重试", "Recording cleanup failed; reopen the app to retry"), Toast.LENGTH_SHORT).show()
            }
            return
        }
        when (event.optString("kind")) {
            "started" -> {
                val identity = event.optString("sessionId")
                val owner = activeImeOwner
                if (owner == null || !owner.matches(sessionEpoch, imeRequestId)) {
                    if (identity.isNotBlank()) imeFrameGate.retire(identity)
                    return
                }
                if (imeSessionId == identity && imeFrameGate.isBound(owner, identity)) {
                    // Replayed acknowledgements cannot reapply cloud mode or
                    // resubmit stop after finalization has already begun.
                    updateStatus(currentMessage)
                    return
                }
                val buffered = imeFrameGate.bind(owner, identity)
                if (!imeFrameGate.isBound(owner, identity)) {
                    cancelImeSession()
                    setState("error", ui("无法确认听写会话，请重试", "Could not identify the dictation session; retry"))
                    return
                }
                imeSessionId = identity
                speechDraft?.bind(identity)
                if (!ImeVoiceFramePolicy.canApplyQueuedStartActions(buffered?.state)) {
                    // The backend already stopped/failed before this ack. Stop is
                    // not idempotent: never send another stop just to obtain text.
                    pendingImeStop = false
                    pendingCloudArm = false
                    imeStopRequested = false
                    buffered?.let { onCapsuleStateChangedWithSession(it.state, it.message, it.level, it.sessionId) }
                    updateStatus(currentMessage)
                    return
                }
                if (pendingCloudArm) { pendingCloudArm = false; cloudNoteArmed = true }
                if (cloudNoteArmed && !sendImeCommand("cloud")) { cancelImeSession(); return }
                if (pendingImeStop) { pendingImeStop = false; stopImeSession() }
                buffered?.let { onCapsuleStateChangedWithSession(it.state, it.message, it.level, it.sessionId) }
                updateStatus(currentMessage)
            }
            "partial" -> {
                if (!ownsImeRequest() || event.optString("sessionId") != imeSessionId || !recording ||
                    imeCaptureEnded || imeStopRequested || !isInputViewShown || speechDraft != null ||
                    isSensitiveField(currentInputEditorInfo)) return
                val text = event.opt("text") as? String ?: return
                if (transcript.update(event.optLong("offset", -1), text)) {
                    if (!cloudNoteArmed && !pendingCloudArm && !quickNoteArmed && draftEdit == null &&
                        liveIme == null && !liveQuarantined) {
                        val editor = currentInputConnection
                        if (streamingPreview == null && editor != null) streamingPreview = ImeStreamingPreview(editor)
                        streamingPreview?.update(editor, transcript.text)
                    }
                    renderVoiceUi()
                }
            }
            "completed" -> {
                if (!ownsImeRequest() || event.optString("sessionId") != imeSessionId) return
                transcript.clear()
                val destination = cloudNoteDestination
                val reviewCloudNote = cloudNoteReviewArmed
                typingVoiceOwner = null
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                imeStopRequested = false
                imeCaptureEnded = false
                imeSessionId = null
                recording = false
                processing = false
                cloudNoteArmed = false
                if (event.optBoolean("cloud") || event.optBoolean("quickNote") || speechDraft != null ||
                    isSensitiveField(currentInputEditorInfo)) discardStreamingPreview()
                if (event.optBoolean("cloud")) {
                    if (reviewCloudNote) openCloudNoteDraft(event.optString("text"), destination)
                    else submitCloudNoteText(event.optString("text"), destination, imeRequestId)
                }
                else if (event.optBoolean("quickNote")) setState("done", ui("笔记已记录", "Note saved"))
                else if(speechDraft!=null) {
                    if(isSensitiveField(currentInputEditorInfo)){cancelImeSession();closeSpeechDraft()}
                    else {
                        val words = event.optJSONArray("wordAlternatives")
                        val text = (event.opt("text") as? String).orEmpty()
                        // Word alternatives reference exact original offsets.
                        speechDraft?.finalText(if (words == null) ImeSpeechOutput.punctuate(text) else text, words)
                    }
                    setState("done", "草稿已保留，正在最终润色")
                } else if (!isSensitiveField(currentInputEditorInfo)) {
                    val text = (event.opt("text") as? String).orEmpty()
                    commitImeText(if (typingVoiceRelease == ImeVoiceSlide.Target.TRANSLATE) text else ImeSpeechOutput.punctuate(text))
                    if (event.optBoolean("polishFailed")) Toast.makeText(this,
                        ui("在线润色不可用，已回退到转写原文", "Polish unavailable; using transcript"), Toast.LENGTH_SHORT).show()
                }
            }
            "error" -> {
                discardStreamingPreview()
                transcript.clear()
                if(isSensitiveField(currentInputEditorInfo))closeSpeechDraft() else speechDraft?.finalText(null)
                typingVoiceOwner = null
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                imeStopRequested = false
                imeCaptureEnded = false
                recording = false
                processing = false
                imeSessionId = null
                pendingImeStop = false
                pendingCloudArm = false
                if (event.optString("error") == "Cancelled") setState("cancelled", ui("已取消", "Cancelled"))
                else setState("error", CaptureFailureNotice.imeMessage(event.optString("error"), englishUi))
            }
        }
    }

    private var sessionEpoch = 0L
    // Guards the delayed "settle back to Tap to speak" callback — see
    // scheduleRevertToIdle().
    private var statusRevertToken = 0L
    internal var recording = false
    private var processing = false
    // Armed by the mic button's swipe-up gesture while recording is still
    // in progress (see onCreateInputView()'s voice-panel branch) — recording
    // itself keeps going, this only changes what happens once it eventually
    // stops (skip the LLM polish step). Reset whenever a fresh recording
    // starts or is cancelled, so it never leaks into a later utterance.
    private var typingVoiceRelease = ImeVoiceSlide.Target.NORMAL
    // Chosen polish pack for a slide-up 润色 release; sent with the stop command.
    private var polishStyleId: String? = null
    private var floatingRelease: ImeFloatingRelease? = null
    private var rawModeArmed = false
        set(value) {
            if (value) pendingCloudArm = false
            if (value && cloudNoteArmed) { cloudNoteArmed = false; if (cloudNoteArmed) return }
            field = value
            voiceButton?.rawModeActive = value
            // The RAW gesture changes the mode while the recording prompt is
            // already visible. Refresh the text color immediately in both
            // directions so yellow cannot leak into the next normal session.
            status?.setTextColor(recordingAccentColor())
        }
    // Armed by the mic button's swipe-left gesture while recording is still
    // in progress, or set directly by its idle-swipe-left start — mirrors
    // rawModeArmed exactly (see that field's own doc comment), except the
    // eventual stop calls nativeStopDictationAsQuickNote() instead of the
    // normal/raw stop: the dictation ends, gets archived as a standalone
    // note, and is never inserted into the input field (see
    // quickNoteDictation()).
    private var quickNoteArmed = false
        set(value) {
            if (value) pendingCloudArm = false
            if (value && cloudNoteArmed) { cloudNoteArmed = false; if (cloudNoteArmed) return }
            field = value
            voiceButton?.quickNoteActive = value
            status?.setTextColor(recordingAccentColor())
        }
    // The Core session owns retention; this field only displays the accepted destination.
    private var cloudNoteArmed = false
        set(value) {
            if (!value) {
                pendingCloudArm = false
                cloudNoteReviewArmed = false
            }
            if (value && imeRequestId != 0L && imeSessionId == null) {
                pendingCloudArm = true
                updateStatus(ui("正在准备云笔记", "Preparing cloud note"))
                return
            }
            if (field == value) return
            val previous = field
            field = value
            if (imeSessionId != null && !sendImeCommand("cloud")) { field = previous; return }
            if (value) {
                rawModeArmed = false
                quickNoteArmed = false
                val prefs = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
                cloudNoteDestination = (prefs.getString("key_cloud_note_webhook_url", "") ?: "").trim() to
                    (prefs.getString("key_cloud_note_webhook_token", "") ?: "").trim()
            }
            voiceButton?.cloudNoteActive = value || cloudNoteSubmitting
            status?.setTextColor(recordingAccentColor())
        }
    // Set by a swipe up on the mic while a Cloud notes recording is in
    // progress, which also ends that recording: the recognized text then
    // opens in the draft bar for editing (see openCloudNoteDraft()) instead
    // of going straight to the webhook, as it does after a plain tap.
    // Only ever true alongside cloudNoteArmed, whose setter clears it.
    private var cloudNoteReviewArmed = false
    // The webhook POST that follows a Cloud notes dictation (see
    // submitCloudNoteText()). cloudNoteArmed is already back to false by
    // then — the Core session it mirrors has completed — so this is what
    // keeps the red accent up until the submit itself finishes. Display
    // only: unlike `processing`, it never blocks a new mic tap.
    private var cloudNoteSubmitting = false

    /** Accent of whichever gesture mode is armed — orange for Raw, green for Quick notes, red for Cloud notes (including its submit step) — or null for an ordinary dictation. Single source of truth for the status line, the hint row and the link indicator, so they can never disagree on which mode currently owns the color. */
    private fun armedAccentColor(): Int? = when {
        rawModeArmed -> LINK_COLOR_RECORDING_RAW
        quickNoteArmed -> LINK_COLOR_QUICK_NOTE
        cloudNoteArmed || cloudNoteSubmitting -> LINK_COLOR_CLOUD_NOTE
        else -> null
    }

    /** True from the start of a recording through the "thinking" step that follows it — the span an armed mode keeps its accent for. */
    private fun dictationInProgress(): Boolean = voiceUiState().editorLocked

    /** Status text color while a recording or thinking prompt is showing — the armed mode's accent, normal otherwise. */
    private fun recordingAccentColor(): Int =
        if (dictationInProgress()) armedAccentColor() ?: statusNormalColor else statusNormalColor
    internal var inputMode = InputMode.ENGLISH
    private var englishLayer = EnglishLayer.LETTERS
    // Persisted across sessions the same way inputMode is (see
    // restoreLatinInputMode()/saveLatinInputMode()) — long-pressing space
    // toggles it (see buildKeyboardView()'s spaceButton). The space key's
    // own small hint label always names the mode long-press would switch
    // TO, not the current one — i.e. it reads "拼音" while latinInputMode
    // is ENGLISH, and "英文" while it's PINYIN.
    private var latinInputMode = LatinInputMode.ENGLISH
    private val rimePinyinController by lazy { RimePinyinController(this) }
    private var quickChipPayload: String? = null
    private var quickChipLabel: String? = null
    private var quickChipExpiresAtMs: Long = 0L
    private var quickChipIsUndoDelete: Boolean = false
    // Current undo-delete offer instance; null once revoked (expired, field
    // switch, sensitive field, or superseded). Clicks, expiry and dismiss
    // only act while this exact instance still matches (reference identity,
    // imeUndoOfferIsCurrent): a value-equal same-millisecond replacement is
    // a different offer and a stale callback must not commit or clear it.
    private var undoOffer: ImeUndoOffer? = null
    private val undoExpiry = ImeUndoExpiry(
        { task, delay -> handler.postDelayed(task, delay) },
        { handler.removeCallbacks(it) },
    ) {
        // Identity-checked by the callback itself (see dismissUndoQuickChip):
        // only the still-current offer instance may expire.
        dismissUndoQuickChip(undoOffer)
    }
    // The word currently being typed on the English keyboard — appended to
    // per letter, trimmed per backspace, cleared at every word boundary
    // (space/return/punctuation/candidate tap/mode or panel switch). Never
    // touches currentInputConnection itself: every letter is still
    // committed immediately, same as before this feature: this buffer only
    // tracks what to re-query/replace for candidates.
    private val englishComposingWord = StringBuilder()
    private var englishCandidateQueryEpoch = 0L
    // Lazy, not eager: the base dictionary/trie only gets built the first
    // time the English keyboard is actually opened (see
    // EnglishCandidateProvider.ensureLoaded()), so switching to English
    // never pays for it until that mode is first used, and other modes
    // never pay for it at all. Held as the raw Lazy (not just its .value)
    // so onDestroy() below can skip shutdown() when it was never touched.
    private val englishCandidateProviderLazy = lazy { EnglishCandidateProvider(this) }
    private val englishCandidateProvider get() = englishCandidateProviderLazy.value
    internal var traditionalOutput = false
    // Clipboard panel state: whether ← → ↑ ↓ extend the selection (like
    // holding Shift on a physical keyboard) instead of just moving the
    // cursor, whether the history browser sub-panel is showing instead of
    // the direction-pad grid, and which category tab is selected there.
    private var clipboardSelectionMode = false
    // The fixed end and the moving end of the in-progress selection, set the
    // first time an arrow key is pressed after the "选择" (Select) key turns
    // on; cleared
    // whenever selection mode turns off so the next selection starts fresh
    // from wherever the cursor happens to be then.
    private var clipboardSelectionAnchor = -1
    private var clipboardSelectionActive = -1
    private var shiftState = ShiftState.OFF
    // SHIFT_ONCE that updateAutoShift() turned on for a sentence start, as
    // opposed to the user's own Shift tap — only this kind is turned back off
    // when the caret leaves the sentence start.
    private var autoShift = false
    // The space selectEnglishCandidate() appended, still right before the
    // caret: sentence punctuation typed next takes its place ("word, ").
    private data class EnglishEditAnchor(val connection: android.view.inputmethod.InputConnection, val offset: Int)
    private var englishAutoSpace: EnglishEditAnchor? = null
    private var lastEnglishSpace: EnglishEditAnchor? = null
    private var lastEnglishSpaceAt = 0L
    private var state = "idle"
    private var currentMessage = "点击开始说话"
    private var latestVoiceLevel = 0f
    private var status: TextView? = null
    private var voiceRawHint: TextView? = null
    private var statusNormalColor = Color.GRAY
    // Last height_dp:raise_dp baked into the cached input view — compared in
    // onStartInputView so leaving keyboard settings and refocusing rebuilds
    // when the footprint prefs changed.
    private var appliedKeyboardFootprintKey: String? = null
    private var surfaceHost: ImeSurfaceHost? = null
    private var keyboardSurface: View? = null
    private var panelMotion: ImePanelMotion? = null
    private var draftBar: ImeDraftBar? = null
    private var voiceButton: ImeVoiceButton? = null
    // Silence-detection for the main voice panel: if the mic capture never
    // reports a meaningful level for a while after recording starts, the
    // audio link is probably broken upstream (muted mic, dead capture
    // session, etc.) even though the UI otherwise looks like it's recording.
    private var voiceLinkWarning: TextView? = null
    // Small always-on status dot next to the Logo (every panel's header
    // rebuilds this via buildBrandView()) — a glance-able "is the backend
    // voice link actually alive right now" signal, for the symptom where
    // tapping the mic silently did nothing (no waveform movement) because
    // the link had quietly dropped, then recovered on its own moments
    // later. Reassigned on every panel rebuild, same pattern as
    // voiceButton/status below.
    private var backendLinkIndicator: View? = null
    private var keyboardHeader: ImeKeyboardHeader? = null
    // Which recognizer the next dictation uses, as nativeAsrRoute() reports
    // it ("cloud", "local", "localRaw", "unavailable"). The idle dot shows
    // local in dark green and pure-local raw output (no usable polish
    // channel, or no network to reach it) in light white. Refreshed off the
    // main thread by refreshAsrRoute().
    private var asrRoute = "cloud"
    private var networkAvailable = true
    private val asrRouteRefreshing = java.util.concurrent.atomic.AtomicBoolean(false)
    // Updated only by the heartbeat check (see startBackendHeartbeat()),
    // not by the normal recording/processing/done states — those already
    // take priority in updateBackendLinkIndicator(). False means the most
    // recent heartbeat found isBackendReady() false.
    private var backendLinkHealthy = true
    private val backendHeartbeatHandler = Handler(Looper.getMainLooper())
    private val backendHeartbeatRunnable = object : Runnable {
        override fun run() {
            runBackendHeartbeatCheck()
            backendHeartbeatHandler.postDelayed(this, BACKEND_HEARTBEAT_INTERVAL_MS)
        }
    }
    private var recordingStartedAtMs = 0L
    private var maxObservedLevelThisSession = 0f
    // The exact text this dictation session committed, so the undo/redo
    // toggle can remove/restore precisely that span rather than guessing.
    private var lastDictationText: String? = null
    private var lastDictationEpoch: Long = -1
    private var dictationTextUndone = false
    private var undoRedoButton: TextView? = null
    private var editResultButton: TextView? = null
    // The row holding undoRedoButton/editResultButton, toggled as a whole so
    // it stays visible any time there's a result to act on (not just while
    // state == "done"), directly above the @/backspace footer row.
    private var dictationResultRow: LinearLayout? = null
    private var englishUi = false
    private val simplifiedToTraditional by lazy { Transliterator.getInstance("Hans-Hant") }
    // Packaged as an asset (not a drawable resource) so it survives the
    // native Gradle source staging, alongside the separately validated Rime assets.
    private val brandLogoBitmap: android.graphics.Bitmap? by lazy {
        try {
            assets.open("openless_wordmark.png").use { android.graphics.BitmapFactory.decodeStream(it) }
        } catch (error: Exception) {
            android.util.Log.w("OpenLessIme", "failed to load brand logo asset", error)
            null
        }
    }
    // Owns everything specific to the stroke panel — encode entry, the
    // 字候选/联想候选 pipeline, and the number/symbol sub-panel — split out of
    // this class into its own file; see StrokeInputController's own doc
    // comment for the shared-vs-owned boundary.
    private val strokeController by lazy { StrokeInputController(this) }

    /**
     * True when the keyboard should render its dark palette — follows the
     * OpenLess app's OWN Settings > Appearance choice, written by native
     * settings into `openless_ime_ui`'s "theme_mode", not the raw OS
     * dark-mode setting. An absent/system preference follows the OS.
     * Re-read on every call, never cached, so a change is picked up on the
     * next panel rebuild.
     */
    private val isDarkTheme: Boolean
        get() {
            val mirrored = getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("theme_mode", null)
            return when (mirrored) {
                "light" -> false
                "dark" -> true
                else -> (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) != Configuration.UI_MODE_NIGHT_NO
            }
        }

    /** Picks `dark` or `light` for the current system theme — the one place every themed color in this file goes through. */
    internal fun tone(dark: Int, light: Int): Int = if (isDarkTheme) dark else light
    internal fun ui(zh: String, en: String) = if (englishUi) en else zh

    internal fun keyboardPalette(): ImePalette = ImePalette.resolve(isDarkTheme)
    internal fun interactionPolicy(): ImeInteractionPolicy = ImeInteractionPolicy.fromStoredRepeat(keyRepeatIntervalMs())
    internal fun emitKeyFeedback() { performKeyHaptic() }

    private fun refreshInteractionPolicy() {
        val policy = interactionPolicy()
        typingPanel?.applyInteractionPolicy(policy)
        strokeController.applyInteractionPolicy(policy)
    }

    internal fun isKeyboardEditingBlocked(): Boolean = dictationEditingLocked()
    internal fun buildKeyboardHeader(): View = buildVoiceHeader()
    internal fun isEnglishKeyboardUi(): Boolean = englishUi


    internal fun outputScript(text: String): String {
        if (!traditionalOutput) return text
        return runCatching { simplifiedToTraditional.transliterate(text) }.getOrDefault(text)
    }

    internal fun displayStrokeCode(code: String): String = buildString {
        for (key in code) append("一丨丿丶乙？".getOrNull("hspnz*".indexOf(key)) ?: key)
    }

    private fun restoreScriptPreference() {
        traditionalOutput = ImeScriptPreference.read(this)
    }

    internal fun toggleScriptPreference() {
        liveIme?.let { it.toggleScript();return }
        traditionalOutput = !ImeScriptPreference.read(this)
        ImeScriptPreference.write(this,traditionalOutput)
        refreshInputView()
    }

    private fun restoreInputMode() {
        // The keyboard always reopens on the main keyboard. Clipboard, stroke
        // and other temporary panels are session-only and must never be
        // restored across a fresh show. The stored value is kept only for
        // compatibility with older versions.
        inputMode = InputMode.ENGLISH
    }

    internal fun saveInputMode(mode: InputMode) {
        getSharedPreferences("openless_ime_ui", MODE_PRIVATE).edit()
            .putString("input_mode", mode.name.lowercase())
            .apply()
    }

    private fun restoreLatinInputMode() {
        val stored = getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("latin_input_mode", null)
        latinInputMode = when (stored) {
            "pinyin" -> LatinInputMode.PINYIN
            "english" -> LatinInputMode.ENGLISH
            else -> if (englishUi) LatinInputMode.ENGLISH else LatinInputMode.PINYIN
        }
    }

    private var pickerSelection: String? = null

    internal fun showSystemInputMethodPicker() {
        if (!dictationEditingLocked()) (getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager).showInputMethodPicker()
    }

    internal fun selectedKeyboardChoice(): String {
        if (inputMode == InputMode.STROKE) return "stroke"
        localChineseMode()?.let { return it }
        if (liveIme?.handwritingEnabled == true && getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("ime_keyboard_choice", null) == "handwriting") return "handwriting"
        if (latinInputMode == LatinInputMode.ENGLISH) return "english"
        val config = ImeKeyboardModeConfig.read(getSharedPreferences("openless_ime_ui", MODE_PRIVATE))
        return when {
            liveIme == null -> "pinyin26"
            config.optString("scheme").startsWith("wubi") -> "wubi"
            config.optString("scheme", "full") != "full" -> "double"
            config.optBoolean("t9") -> "pinyin9"
            else -> "pinyin26"
        }
    }

    internal fun selectKeyboardChoice(choice: String) {
        if (choice != "english" && ImeKeyboardChoices.all.none { it.id == choice }) return
        if (dictationEditingLocked()) return
        afterPinyinCommit { applyKeyboardChoice(choice) }
    }

    private var pendingSwitchReplacesPanel = false

    private fun afterPinyinCommit(replacePanel: Boolean = false, switch: () -> Unit) {
        pendingSwitchReplacesPanel = replacePanel
        if (pendingKeyboardChoice != null) { pendingKeyboardChoice = switch; return }
        val previous = liveIme
        val generation = ++keyboardSwitchGeneration
        pendingKeyboardChoice = switch
        fun finish(ok: Boolean) {
            if (generation != keyboardSwitchGeneration) return
            val next = pendingKeyboardChoice
            pendingKeyboardChoice = null
            pendingSwitchReplacesPanel = false
            if (ok && !liveQuarantined) next?.invoke() else updateStatus("拼音未能安全上屏，请检查输入框")
        }
        if (previous != null) {
            val main = Handler(Looper.getMainLooper())
            previous.finishPinyinForSwitch().whenComplete { ok, error -> main.post {
                if (generation != keyboardSwitchGeneration) return@post
                if (error != null || ok != true || liveIme !== previous) { finish(false); return@post }
                liveIme = null; liveImePort = null; temporaryFeature = null
                liveImeDecoder?.close(); liveImeDecoder = null
                // When the pending switch replaces the whole panel (clipboard/stroke),
                // keep the visible typing panel frozen until it is swapped out. Resetting
                // its font/form/candidates here made the main keyboard visibly flash
                // before the clipboard panel appeared.
                if (!pendingSwitchReplacesPanel) {
                    typingPanel?.closeTransientUi(); typingPanel?.clearExperiment()
                    clearLatinCandidatePresentation()
                }
                liveWriterOwner.retire(previous).whenComplete { _, failure -> main.post { finish(failure == null) } }
            } }
        } else if (latinInputMode == LatinInputMode.PINYIN && rimePinyinController.hasCompositionWork()) {
            rimePinyinController.finishPinyinForSwitch({ renderPinyinCandidates(it) }, ::finish)
        } else {
            val raw = localChinese.rawPinyin
            finish(raw.isEmpty() || commitPinyinText(raw) == ImePendingWrite.Outcome.APPLIED)
        }
    }

    private fun applyKeyboardChoice(choice: String) {
        keyboardHeader?.cancelInteractions(); typingPanel?.cancelInteractions()
        pickerSelection = null
        if (choice == "stroke") {
            getSharedPreferences("openless_ime_ui", MODE_PRIVATE).edit().putString("ime_last_chinese_keyboard", "stroke").apply()
            applyInputMode(InputMode.STROKE, null)
        } else {
            val prefs = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
            ImeKeyboardModeConfig.activate(prefs, choice)
            if (choice != "english") prefs.edit().putString("ime_last_chinese_keyboard", if (choice == "pinyin14") "pinyin26" else choice).apply()
            latinInputMode = if (choice == "english") LatinInputMode.ENGLISH else LatinInputMode.PINYIN
            saveLatinInputMode(latinInputMode)
            applyInputMode(InputMode.ENGLISH, null)
            typingPanel?.showHandwritingKeyboard(choice == "handwriting" && liveIme?.handwritingEnabled == true)
        }
        val message = when {
            choice == "pinyin14" -> "十四键尚未接入，已切换至拼音二十六键"
            selectedKeyboardChoice() != choice -> "当前输入框或引擎暂不支持该方案，已保留可用键盘；请在普通文本框中重试"
            choice == "english" -> "已切换至英文"
            choice == "double" -> "已切换至双拼键盘（小鹤双拼）"
            choice == "wubi" -> "已切换至五笔键盘（五笔86）"
            else -> "已切换至${ImeKeyboardChoices.all.single { it.id == choice }.label}"
        }
        updateStatus(message)
        OpenLessNativeNotice.makeText(this, message, Toast.LENGTH_SHORT).show()
    }

    private fun saveLatinInputMode(mode: LatinInputMode) {
        getSharedPreferences("openless_ime_ui", MODE_PRIVATE).edit()
            .putString("latin_input_mode", mode.name.lowercase())
            .apply()
    }

    /**
     * Long-press-space entry point (see buildKeyboardView()'s spaceButton).
     * Commit raw pinyin before invalidating the old candidate presentation.
     */
    private fun toggleLatinInputMode() {
        if (computerOpen()) {
            if (temporaryFeature == "computer" && liveIme?.imageInsertionReady("") == true) {
                latinInputMode = latinInputMode.toggled()
                shiftState = ShiftState.OFF
                autoShift = false
                renderTypingKeyboard()
            }
            return
        }
        if (localChineseMode() != null || liveIme != null || pendingKeyboardChoice != null || latinInputMode == LatinInputMode.ENGLISH) {
            selectKeyboardChoice(if (latinInputMode == LatinInputMode.PINYIN) "english" else
                getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getString("ime_last_chinese_keyboard", "pinyin26") ?: "pinyin26")
            return
        }
        afterPinyinCommit { applyLatinToggle() }
    }

    private fun applyLatinToggle() {
        if (!liveHandoff()) return
        englishComposingWord.clear()
        invalidateEnglishCandidates()
        discardPinyinDraft()
        latinInputMode = latinInputMode.toggled()
        saveLatinInputMode(latinInputMode)
        clearEnglishAutoText()
        refreshLatinCandidateBar()
        performKeyHaptic()
        updateAutoShift(refresh = false)
        refreshInputView()
        startLiveImeIfAllowed()
    }

    /**
     * Populates/hides the shared candidate bar for whichever of
     * English/Pinyin mode is current — used both on a cold panel build and
     * right after toggleLatinInputMode() switches modes. Pinyin's own bar
     * visibility isn't gated by englishSuggestionsEnabled() (a separate,
     * English-word-completion-specific preference); its candidates are core
     * to the mode, not an optional suggestion feature.
     */
    private fun refreshLatinCandidateBar() {
        if (localChineseMode() != null) { localChinese.render(); return }
        liveIme?.let { it.repaint();return }
        if (latinInputMode == LatinInputMode.PINYIN) {
            rimePinyinController.refresh { renderPinyinCandidates(it) }
        } else {
            updateEnglishCandidates()
        }
    }

    internal fun refreshLanguage() {
        val locale = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
            .getString("locale", null) ?: resources.configuration.locales[0].toLanguageTag()
        englishUi = !locale.startsWith("zh", ignoreCase = true)
    }

    private var clipOffer: ImeClipOffer? = null
    // Only a real change callback can date a clip without an OS timestamp.
    private var clipboardChangedAtMs = 0L
    private var consumedClip = 0L
    private var calculation: ImeCalculation? = null

    private fun clipRemaining(stamp: Long): Long {
        // ClipDescription normally uses wall time; a few implementations report uptime.
        val uptime = android.os.SystemClock.uptimeMillis()
        val now = if (stamp in 1..uptime) uptime else System.currentTimeMillis()
        return ImeClipOffer.remaining(stamp, now, consumedClip)
    }

    private fun readFreshClip(): ImeClipOffer? = runCatching {
        if (!isInputViewShown || currentInputConnection == null || liveQuarantined || isSensitiveField(currentInputEditorInfo)) return null
        val description = clipboardManager.primaryClipDescription ?: return null
        val stamp = description.timestamp.takeIf { it > 0L } ?: clipboardChangedAtMs
        if (clipRemaining(stamp) == 0L ||
            !description.hasMimeType("text/*") || clipboardSourceSensitive()) return null
        val clip = clipboardManager.primaryClip ?: return null
        if (clip.itemCount == 0 || clip.description.timestamp != description.timestamp ||
            clip.description.extras?.getBoolean("android.content.extra.IS_SENSITIVE") == true) return null
        val text = clip.getItemAt(0).text ?: return null
        if (text.length > 4096 || text.isBlank()) return null
        ImeClipOffer(stamp, text.toString())
    }.getOrNull()

    private fun refreshClipOffer() {
        clipboardExpiry.clear()
        clipOffer = readFreshClip()?.also {
            clipboardExpiry.refresh(clipRemaining(it.timestamp))
        }
        renderClipboardQuickChip()
    }
    private val clipboardExpiry = ImeClipboardExpiry(
        { task, delay -> handler.postDelayed(task, delay) }, { handler.removeCallbacks(it) },
    ) {
        clipOffer = null
        renderClipboardQuickChip()
    }
    private val clipboardManager by lazy { getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager }
    private var privateClipTimestamp = 0L
    private var clipboardImportSequence = 0L
    private val clipboardHistoryListener = android.content.ClipboardManager.OnPrimaryClipChangedListener {
        structuredClipboard = emptyList()
        clipboardChangedAtMs = System.currentTimeMillis()
        if (privateClipboardContext()) {
            consumedClip = runCatching { clipboardManager.primaryClipDescription?.timestamp }.getOrNull()?.takeIf { it > 0 } ?: clipboardChangedAtMs
            privateClipTimestamp = consumedClip
        }
        handler.removeCallbacks(retryClipboardRead)
        captureClipboard()
        // Only preview work may be conflated, never the history snapshot.
        if (isInputViewShown) refreshClipOffer()
    }
    private val retryClipboardRead = Runnable { captureClipboard(catchUp = true) }
    private fun readHistoryClip() = runCatching { clipboardManager.primaryClip }.getOrNull()

    private fun privateClipboardContext(): Boolean {
        val editor = currentInputEditorInfo
        // Android can bind a TYPE_NULL placeholder when a non-editor has focus.
        // Keep explicit privacy flags and real sensitive fields protected even when hidden.
        if (!isInputViewShown && (editor == null || editor.inputType == InputType.TYPE_NULL)) {
            return ((editor?.imeOptions ?: 0) and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING) != 0
        }
        return isSensitiveField(editor)
    }

    private fun captureClipboard(catchUp: Boolean = false) {
        // Ordinary Pinyin also uses a live decoder; only the opt-in actor requires manual import.
        // ime_actor_enabled controls transactional/learning features only.  It must
        // not disable the user's explicit clipboard-history capture: doing so made
        // every copy while the actor was enabled disappear from the history.
        if (privateClipboardContext() || liveQuarantined) return
        val epoch = sessionEpoch
        val clip = readHistoryClip()
        if (clip == null) {
            // A transient denial previously discarded this copy until panel open.
            // Retry once, rechecking privacy; a newer notification cancels this read.
            if (!catchUp) handler.postDelayed(retryClipboardRead, 80L)
            return
        }
        historyClipText(clip)?.let { text ->
            val sequence = ++clipboardImportSequence
            OpenLessClipboardHistory.enqueueCopy(this, text, catchUp) {
                handler.post {
                    if (sequence == clipboardImportSequence && clipboardPanel?.isShown == true &&
                        clipboardActionCurrent(epoch)) renderClipboardPanel()
                }
            }
        }
    }

    private var learningMigrationComplete = false
    internal fun personalizedLearningAllowed(): Boolean {
        val editor = currentInputEditorInfo ?: return false
        return learningMigrationComplete && ImeLearningPolicy.allowsLearning(editor.inputType, editor.imeOptions)
    }

    private val codePaste = ImeCodePaste(handler)
    private val codeChanged: () -> Unit = {
        if (isInputViewShown) renderClipboardQuickChip()
        typingPanel?.postOnAnimation { if (isInputViewShown && ImeSystemCode.peek() != null) renderClipboardQuickChip() }
    }

    override fun onCreate() {
        super.onCreate()
        hardwarePrefs.registerOnSharedPreferenceChangeListener(hardwarePreferenceListener)
        ImeSystemCode.changed = codeChanged
        microphoneGranted = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        learningMigrationComplete = ImeLearningPolicy.migrate(this)
        ImeDebugTrace.install(this)
        refreshLanguage()
        restoreInputMode()
        restoreScriptPreference()
        restoreLatinInputMode()
        activeInstance = java.lang.ref.WeakReference(this)
        OpenLessOverlayBridge.imeListener = this
        OpenLessOverlayBridge.imeSessionListener = ::onImeSessionEvent
        startRuntimeService()
        // Legacy pinyin initializes on its worker when first requested.
        strokeController.preloadAsync()
        clipboardManager.addPrimaryClipChangedListener(clipboardHistoryListener)
        backendHeartbeatHandler.post(backendHeartbeatRunnable)
    }

    override fun onDestroy() {
        hardwarePrefs.unregisterOnSharedPreferenceChangeListener(hardwarePreferenceListener)
        resetHardwarePresses()
        handler.removeCallbacks(mathProbe)
        codePaste.cancel()
        if (ImeSystemCode.changed === codeChanged) ImeSystemCode.changed = null
        keyFeedbackWorker.shutdownNow()
        stopFrameMetrics()
        stopLiveIme(); liveImeSerial++
        draftBar?.cancelInteractions()
        cancelImeSession()
        revokeProducerTarget()
        if (activeInstance?.get() === this) {
            activeInstance = null
        }
        if (OpenLessOverlayBridge.imeListener === this) {
            OpenLessOverlayBridge.imeListener = null
            OpenLessOverlayBridge.imeSessionListener = null
        }
        backendHeartbeatHandler.removeCallbacks(backendHeartbeatRunnable)
        keyboardHeader?.cancelInteractions()
        clipboardManager.removePrimaryClipChangedListener(clipboardHistoryListener)
        handler.removeCallbacks(retryClipboardRead)
        clipboardExpiry.clear()
        clipboardPanel?.cancelInteractions()
        clipboardPolish.cancel()
        stopRuntimeService()
        localChinese.close()
        strokeController.shutdown()
        if (englishCandidateProviderLazy.isInitialized()) englishCandidateProviderLazy.value.shutdown()
        rimePinyinController.shutdown()
        // Marks this as a clean end-of-session for
        // OpenLessApplication.recordUncleanShutdownIfAny() — an abrupt
        // process kill (native crash, OOM) never reaches this line, which
        // is exactly the "unclean" case that helper is trying to detect.
        getSharedPreferences("openless_runtime", MODE_PRIVATE).edit().putBoolean("session_alive", false).apply()
        // A held selection is returned to its capture card when the service
        // shuts down. Never export photo text to the clipboard implicitly.
        if (pendingOcrCommit != null) finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.RETRY)
        clearPhotoCaptureState()
        ImeDebugTrace.stop()
        super.onDestroy()
    }

    // Panel content height comes from keyboard settings (stretch); optional
    // raise adds empty space below so the whole keyboard sits higher without
    // stretching keys. Keep Android's fullscreen-extract heuristic off.
    private var physicalInput = false
    private val shiftTap = PhysicalKeyboard.ShiftTap()
    private val hardwarePrefs by lazy { getSharedPreferences("openless_ime_ui", MODE_PRIVATE) }
    private val hardwareEnabled get() = ImeHardwarePreferences.enabled(hardwarePrefs)
    private val hardwarePreferenceListener = android.content.SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        if (key == "ime_english_auto_capitalize" || key == null) updateAutoShift()
        if (key == null || key == ImeHardwarePreferences.SHIFT) shiftTap.reset()
        if (key == null || key == ImeHardwarePreferences.ENABLED) {
            resetHardwarePresses()
            if (!hardwareEnabled) resumeTouchTyping()
        }
    }
    private val physicalKeyboard get() = PhysicalKeyboard.connected(resources.configuration)
    private val hardwareRequested get() = hardwareEnabled && (physicalKeyboard || physicalInput)
    override fun onEvaluateInputViewShown() = hardwareRequested || super.onEvaluateInputViewShown()
    override fun onShowInputRequested(flags: Int, configChange: Boolean) =
        hardwareRequested || super.onShowInputRequested(flags, configChange)

    override fun onViewClicked(focusChanged: Boolean) {
        super.onViewClicked(focusChanged)
        resumeTouchTyping()
    }

    private fun resumeTouchTyping() {
        if (!physicalInput) return
        closeHardwareAccessory()
        physicalInput = false
        hardwareCursor = null
        flexShell?.requestLayout()
    }

    internal fun compactHardwarePanel() = PhysicalKeyboard.compact(physicalInput && hardwareEnabled && !isSensitiveField(currentInputEditorInfo),
        typingPanel?.hardwareBar?.hasAccessory == true ||
            typingPanel?.canCollapseKeys() == true && !recording && !processing && draftEdit == null)

    private fun closeHardwareAccessory() {
        val bar = typingPanel?.hardwareBar ?: return
        val voice = bar.voiceOpen
        bar.dismissAccessory()
        if (voice && (recording || processing) && !hasForeignVoiceActivity() && !cloudNoteSubmitting) cancelDictation()
    }

    private fun toggleHardwareVoice() {
        val bar = typingPanel?.hardwareBar ?: return
        val closing = bar.voiceOpen
        closeHardwareAccessory()
        if (closing || isSensitiveField(currentInputEditorInfo)) return
        startToolbarDictation()
        bar.showVoice(recording || processing, ::startToolbarDictation, ::closeHardwareAccessory)
        renderVoiceUi()
    }

    private fun restoreHardwareTyping() {
        val entering = !physicalInput
        physicalInput = true
        flexShell?.exitFloatingVoice()
        typingPanel?.hardwareBar?.dismissAccessory()
        if ((recording || processing) && !hasForeignVoiceActivity() && !cloudNoteSubmitting) cancelDictation()
        if (!dictationEditingLocked() && draftEdit == null) {
            if (inputMode != InputMode.ENGLISH) selectInputMode(InputMode.ENGLISH)
            if (englishLayer != EnglishLayer.LETTERS) {
                englishLayer = EnglishLayer.LETTERS
                renderTypingKeyboard()
            }
            typingPanel?.restoreHardwareTyping()
        }
        if (entering) monitorHardwareCursor() else flexShell?.requestLayout()
        if (!isInputViewShown && currentInputConnection != null) requestShowSelf(0)
    }

    override fun onEvaluateFullscreenMode(): Boolean = false

    /** Key-panel height in px (prefs `keyboard_height_dp`, default 300). */
    internal fun keyboardPanelHeightPx(): Int = panelHeightPx(this)

    internal fun keyboardPanelHeightDp(): Int = panelHeightDp(this)

    /** Empty space below the key panel that lifts keys (prefs `keyboard_raise_dp`). */
    internal fun keyboardRaiseHeightPx(): Int = raiseHeightPx(this)

    /**
     * Appends a bottom spacer so the key panel sits higher on screen.
     * Always wraps (raise may be 0) so later pref changes can grow the
     * spacer without rebuilding the whole IME view tree.
     */
    internal var hardwareCursor: android.graphics.RectF? = null
        private set

    private fun monitorHardwareCursor() {
        hardwareCursor = null
        flexShell?.requestLayout()
        if (!hardwareRequested || isSensitiveField(currentInputEditorInfo)) return
        runCatching {
            currentInputConnection?.requestCursorUpdates(
                android.view.inputmethod.InputConnection.CURSOR_UPDATE_IMMEDIATE or
                    android.view.inputmethod.InputConnection.CURSOR_UPDATE_MONITOR
            )
        }
    }

    override fun onUpdateCursorAnchorInfo(info: android.view.inputmethod.CursorAnchorInfo?) {
        super.onUpdateCursorAnchorInfo(info)
        if (!hardwareRequested || isSensitiveField(currentInputEditorInfo)) return
        val anchor = info?.let {
            val x = it.insertionMarkerHorizontal
            val top = it.insertionMarkerTop
            val bottom = it.insertionMarkerBottom
            if (!x.isFinite() || !top.isFinite() || !bottom.isFinite() || bottom < top ||
                it.insertionMarkerFlags and android.view.inputmethod.CursorAnchorInfo.FLAG_HAS_INVISIBLE_REGION != 0) return@let null
            android.graphics.RectF(x, top, x, bottom).apply { it.matrix.mapRect(this) }
                .takeIf { rect -> rect.left.isFinite() && rect.top.isFinite() && rect.bottom.isFinite() }
        }
        if (hardwareCursor != anchor) {
            hardwareCursor = anchor
            flexShell?.requestLayout()
        }
    }

    private var flexShell: ImeFlexShell? = null
    private fun applyKeyboardRaise(content: View): View {
        typingPanel?.useFlexShell()
        val panelPx = keyboardPanelHeightPx() + (typingPanel?.preeditHeadroomPx ?: 0)
        val raisePx = keyboardRaiseHeightPx()
        // A mode change swaps only the child. Keep the measured shell, its safe
        // insets and touchBounds alive through the next traversal.
        val current = flexShell?.takeIf { it.parent === surfaceHost && surfaceHost != null }
        val mounted = current?.getChildAt(0) as? RaisedKeyboardHost
        if (current != null && mounted != null) {
            current.dismissStandaloneEditor()
            mounted.addView(content, 0, LinearLayout.LayoutParams(-1, panelPx))
            mounted.removeViewAt(1)
            mounted.bindHardware(typingPanel?.hardwareBar)
            current.attachOverlay(typingPanel?.preeditHeadroom)
            return current
        }
        val raised = RaisedKeyboardHost(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                panelPx + raisePx,
            )
            addView(
                content,
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, panelPx),
            )
            addView(
                View(this@OpenLessImeService).apply {
                    tag = "ime-keyboard-raise-spacer"
                    setBackgroundColor(ImeSurfaceBackground.bottomColor(content, keyboardPalette()))
                    visibility = if (raisePx > 0) View.VISIBLE else View.GONE
                },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, raisePx),
            )
            bindHardware(typingPanel?.hardwareBar)
        }
        return ImeFlexShell(this, raised).also { shell ->
            flexShell = shell
            shell.refreshVoice = { renderVoiceUi() }
            shell.controls.dictate = { choice ->
                if (recording) {
                    floatingRelease = choice
                    releasePanelVoice(choice.target)
                } else startToolbarDictation(holdCapture = true)
            }
            shell.controls.delete = { if (!dictationEditingLocked()) deleteBackward() }
            shell.controls.enter = { if (!dictationEditingLocked()) sendEnterKey() }
            typingPanel?.let { shell.attachOverlay(it.preeditHeadroom) }
            shell.onBoundsChanged = { window?.window?.decorView?.requestApplyInsets() }
        }
    }

    override fun onComputeInsets(outInsets:Insets) {
        super.onComputeInsets(outInsets)
        val shell=flexShell?:return
        // Until the first coherent geometry exists, retain the framework's admission policy.
        if (!shell.isLaidOut || shell.width <= 0 || shell.height <= 0) return
        val location=IntArray(2);shell.getLocationInWindow(location)
        val body = shell.touchBounds().apply { offset(location[0], location[1]) }
        // Docked editor space starts at the body, not at the transparent slot.
        // A floating keyboard does not resize the editor at all.
        // Keep the editor's resize boundary on the keyboard. Raised tools and the
        // spelling bubble are overlays; only the visible controls consume touches.
        val overlay = shell.floating || shell.hardwareOverlay
        outInsets.contentTopInsets = location[1] + if (overlay) shell.height else shell.mainKeyboardTop()
        outInsets.visibleTopInsets = outInsets.contentTopInsets
        outInsets.touchableInsets = Insets.TOUCHABLE_INSETS_REGION
        outInsets.touchableRegion.set(if (overlay) body else android.graphics.Rect(
            location[0], body.top, location[0] + shell.width, location[1] + shell.height,
        ))
        // getGlobalVisibleRect returns ROOT coordinates, not screen coordinates.
        // Translate from the root to this IME window exactly once, preserving clipping.
        fun visibleWindowRect(view: View?) = ImeVisibleGeometry.inWindow(view)
        // Never union status rows or invisible resize grips over the transparent band.
        // Admit only visible controls, not the gap around the preedit pill.
        for (tag in listOf("ime-floating-rail", "ime-preedit-pill", "ime-voice-slide-targets")) {
            visibleWindowRect(surfaceHost?.findViewWithTag<View>(tag))?.let {
                outInsets.touchableRegion.op(it, android.graphics.Region.Op.UNION)
            }
        }
        for(view in listOf(speechWords?.parent as? View,speechConfirm,surfaceHost?.findViewWithTag<View>("ime-draft-scroll"))) {
            visibleWindowRect(view)?.let { outInsets.touchableRegion.op(it, android.graphics.Region.Op.UNION) }
        }
        // All extension unions are clipped once in the same physical safe domain.
        outInsets.touchableRegion.op(shell.safeWindowBounds(),android.graphics.Region.Op.INTERSECT)
        surfaceHost?.let { ImeGestureInsets.clipTouchableRegion(outInsets.touchableRegion,it) }
    }
    private var presentationBeforeConfiguration:ImeTypingPanel.Presentation?=null
    private var changingPresentationConfiguration=false
    override fun onConfigurationChanged(newConfig:android.content.res.Configuration) {
        resetHardwarePresses()
        closeHardwareAccessory()
        physicalInput = false
        shiftTap.reset()
        presentationBeforeConfiguration=typingPanel?.presentation()
        typingPanel?.detachRenderer()
        changingPresentationConfiguration=true
        try {
            super.onConfigurationChanged(newConfig)
            monitorHardwareCursor()
            // Rotation is a reflow, not a rebuild: re-measure the cached view in
            // place so the next traversal uses the new frame. The tree is only
            // rebuilt when the footprint key (height/raise/mode/draft) changed.
            flexShell?.requestLayout()
            typingPanel?.requestLayout()
        } finally { changingPresentationConfiguration=false }
    }

    private var frameMetricsWindow: android.view.Window? = null
    private val imeFrameMetricsListener = android.view.Window.OnFrameMetricsAvailableListener { _, metrics, dropped ->
        typingPanel?.uiTrace?.record(ImeUiTrace.Event.FRAME_TOTAL, metrics.getMetric(android.view.FrameMetrics.TOTAL_DURATION))
        if (dropped > 0) typingPanel?.uiTrace?.record(ImeUiTrace.Event.FRAME_DROPPED, dropped.toLong())
    }
    private fun stopFrameMetrics() {
        frameMetricsWindow?.removeOnFrameMetricsAvailableListener(imeFrameMetricsListener)
        frameMetricsWindow = null
    }

    override fun onWindowShown() {
        super.onWindowShown()
        // showWindow() already routes through onStartInputView() for this show;
        // resetting a second time here could flip a just-opened clipboard panel
        // back to the main keyboard after the user tapped it.
        if (!showResetHandled) resetToMainKeyboardOnShow()
        refreshClipOffer()
        stopFrameMetrics()
        window?.window?.let {
            it.addOnFrameMetricsAvailableListener(imeFrameMetricsListener, android.os.Handler(Looper.getMainLooper()))
            frameMetricsWindow = it
        }
        val content = keyboardSurface ?: return
        window?.window?.let { ImeNavigationBar.sync(it, ImeSurfaceBackground.bottomColor(content, keyboardPalette())) }
    }

    override fun onCreateInputView(): View {
        // The platform input window can paint an opaque band behind the spelling bubble.
        // The keyboard surface paints its own background, not the overhang above it.
        window?.window?.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(android.graphics.Color.TRANSPARENT))
        val host = ImeSurfaceHost(this)
        surfaceHost = host
        rebuildSurfaceContent()
        return host.also { excludeFromSystemGestures(it) }
    }

    private fun rebuildSurfaceContent(): View {
        val presentation=presentationBeforeConfiguration ?: typingPanel?.presentation()
        presentationBeforeConfiguration=null
        val localCard=typingPanel?.onLocalCard
        typingPanel?.detachRenderer()
        draftBar?.cancelInteractions()
        draftBar = null
        clipboardPanel?.cancelInteractions()
        strokeController.cancelInteractions()
        keyboardHeader?.cancelInteractions()
        keyboardHeader = null
        clipboardPanel = null
        typingPanel = null
        voiceButton = null
        status = null
        voiceRawHint = null
        voiceLinkWarning = null
        dictationResultRow = null
        undoRedoButton = null
        editResultButton = null
        refreshLanguage()
        panelVoiceHost = null
        val content = when {
            inputMode == InputMode.ENGLISH -> buildKeyboardView()
            inputMode == InputMode.STROKE -> strokeController.buildStrokeView()
            inputMode == InputMode.CLIPBOARD ->
                buildClipboardView()
            else -> buildKeyboardView()
        }
        panelMotion = ImePanelMotion(content, keyboardHeader)
        panelVoiceHost = if (typingPanel != null) null else ImePanelVoiceHost(content, keyboardPalette(), englishUi) { releasePanelVoice(it, slide = true) }
        val surface = panelVoiceHost ?: content
        val speechPrefs=getSharedPreferences("openless_ime_ui",MODE_PRIVATE)
        val speechUi=nativeProducerBridge!=null && speechPrefs.getBoolean("ime_actor_enabled",false) && speechPrefs.getBoolean("ime_speech_draft",false)
        val keyboard = if(speechUi){
            val speechContainer=LinearLayout(this).apply { orientation=LinearLayout.VERTICAL
                speechPreview=TextView(this@OpenLessImeService).apply { textSize=18f;setPadding(dp(12),dp(4),dp(12),dp(4));maxLines=4;visibility=View.GONE }
                speechConfirm=android.widget.Button(this@OpenLessImeService).apply { visibility=View.GONE;setOnClickListener {confirmSpeechDraft()} }
                speechWords=android.widget.LinearLayout(this@OpenLessImeService).apply{orientation=android.widget.LinearLayout.HORIZONTAL}
                addView(speechPreview);addView(android.widget.HorizontalScrollView(this@OpenLessImeService).apply{addView(speechWords)});addView(speechConfirm);addView(surface)
            }
            paintSpeechPreview();applyKeyboardRaise(speechContainer)
        }else{speechPreview=null;speechConfirm=null;speechWords=null;applyKeyboardRaise(surface)}
        keyboardSurface = keyboard
        window?.window?.let { ImeNavigationBar.sync(it, ImeSurfaceBackground.bottomColor(content, keyboardPalette())) }
        val draft = buildDraftBar()
        surfaceHost?.render(keyboard, draft, draftEdit)
        cameraOcrOverlayView?.bringToFront()
        if (panelVoiceHost != null) renderVoiceUi()
        typingPanel?.onLocalCard=localCard
        presentation?.let { typingPanel?.restorePresentation(it) }
        liveIme?.repaint()
        appliedKeyboardFootprintKey = keyboardFootprintKey()
        return keyboard
    }

    private fun replaceSurfaceContent(): View {
        if (surfaceHost == null) {
            setInputView(onCreateInputView())
            return requireNotNull(keyboardSurface)
        }
        return rebuildSurfaceContent()
    }

    private fun dictationEditingLocked(): Boolean = voiceUiState().editorLocked || liveQuarantined
    private fun canQueueTyping(actor: ImeLiveSession): Boolean = liveIme === actor && !actor.blocked &&
        liveWriterOwner.canQueueTyping() && !voiceUiState().editorLocked && pendingKeyboardChoice == null

    private fun ownsImeRequest(): Boolean = activeImeOwner?.matches(sessionEpoch, imeRequestId) == true
    private fun hasForeignVoiceActivity(): Boolean = (externalRecording || externalProcessing) && !ownsImeRequest()

    private fun voiceUiState(): ImeVoiceUiSnapshot {
        val foreign = hasForeignVoiceActivity()
        return ImeVoiceUiProjection.fromLegacy(
            state, recording || externalRecording, processing || externalProcessing, cloudNoteSubmitting,
            rawModeArmed && !foreign, quickNoteArmed && !foreign, (cloudNoteArmed || pendingCloudArm) && !foreign,
            displayStatus(currentMessage), if (foreign) 0f else latestVoiceLevel,
            awaitingStart = ownsImeRequest() && recording && imeSessionId == null,
        ).withEligibility(ownsImeRequest(), microphoneGranted, isSensitiveField(currentInputEditorInfo), foreign)
    }

    private fun buildVoiceHeader(): ImeKeyboardHeader = ImeKeyboardHeader(
        this, keyboardPalette(), buildModeToggle(), brandLogoBitmap,
        onSettings = ::openSettings,
        onKeyboardSettings = ::openKeyboardSettings,
        onModeStep = ::swipeInputMode,
        onHide = ::hideKeyboardPanel,
    ).also {
        keyboardHeader = it
        it.onToolbarAction=::routeToolbarAction
        if(inputMode != InputMode.ENGLISH) {
            // Every non-main panel (including clipboard) shows the left back
            // control and tapping it returns straight to the main keyboard.
            it.setPanelExpanded(true)
            it.onTools={selectInputMode(InputMode.ENGLISH)}
        }
        backendLinkIndicator = it.indicator
        updateBackendLinkIndicator()
    }

    private var panelVoiceHost: ImePanelVoiceHost? = null
    private val panelVoiceErrors by lazy { ImeVoiceErrors(this) }
    internal fun startPanelVoice(hold: Boolean) {
        if (!hold) { startToolbarDictation(); return }
        val host = panelVoiceHost ?: return
        if (dictationEditingLocked() || recording || processing) return
        toggleDictation(holdCapture = true)
        if (recording) {
            typingVoiceOwner = ImeRequestOwner(sessionEpoch, imeRequestId)
            host.beginHold()
        }
    }
    private fun releasePanelVoice(target: ImeVoiceSlide.Target, slide: Boolean = false) {
        if (typingVoiceOwner?.matches(sessionEpoch, imeRequestId) != true || !recording) return
        if (target == ImeVoiceSlide.Target.CANCEL) {
            typingVoiceOwner = null
            cancelDictation()
        } else if (target == ImeVoiceSlide.Target.HOLD) {
            // 保持: lock the recording. Releasing the finger keeps it running;
            // the next tap ends it exactly like a normal release.
            typingVoiceRelease = ImeVoiceSlide.Target.NORMAL
            rawModeArmed = true
            // Recording continues after the finger lifts; clear the held prompt.
            renderVoiceUi()
        } else if (target == ImeVoiceSlide.Target.POLISH && slide) {
            // 润色: keep recording while the user expands a polish-pack choice.
            typingVoiceRelease = target
            rawModeArmed = false
            openPolishPackPicker()
            renderVoiceUi()
        } else {
            typingVoiceRelease = target
            rawModeArmed = target == ImeVoiceSlide.Target.NORMAL
            toggleDictation()
        }
    }

    /** Slide-up 润色 expands the style-pack chooser; recording stays locked until a pack is picked or a later tap ends it. */
    private fun openPolishPackPicker() {
        val anchor = keyboardSurface?.findViewWithTag<android.view.View>("ime-voice-sheet") ?: keyboardSurface
        if (anchor == null) { toggleDictation(); return }
        val valid = { recording && !processing && typingVoiceOwner?.matches(sessionEpoch, imeRequestId) == true }
        ImeStylePicker.choose(anchor, valid) { id ->
            if (!valid()) return@choose
            polishStyleId = id
            typingVoiceRelease = ImeVoiceSlide.Target.POLISH
            rawModeArmed = false
            toggleDictation()
        }
    }

    private fun startToolbarDictation() = startToolbarDictation(false)
    private fun startToolbarDictation(holdCapture: Boolean) {
        if (recording && typingVoiceOwner?.matches(sessionEpoch, imeRequestId) == true) {
            toggleDictation()
            return
        }
        if (dictationEditingLocked() || recording || processing) return
        toggleDictation(holdCapture = holdCapture)
        if (recording) {
            typingVoiceOwner = ImeRequestOwner(sessionEpoch, imeRequestId)
            renderVoiceUi()
        }
    }

    /** Every shared header uses the same typing tool dispatcher, regardless of its source page. */
    internal fun routeToolbarAction(id:String) {
        if (id == "voice") { startToolbarDictation(); return }
        if(dictationEditingLocked() || recording || processing)return
        when(id) {
            "phrases" -> return // Retired tool; ignore stale persisted shortcuts.
            "resize" -> {
                val panel = typingPanel
                if (panel != null) panel.openTool(id) else flexShell?.showStandaloneEditor()
            }
            "symbols" -> {
                if(inputMode!=InputMode.ENGLISH) selectInputMode(InputMode.ENGLISH)
                typingPanel?.openTool("symbols")
            }
            "clipboard" -> selectInputMode(InputMode.CLIPBOARD)
            "camera" -> { showCameraOcrOverlay(); return }
            "settings" -> openKeyboardSettings()
            "system" -> (getSystemService(Context.INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager).showInputMethodPicker()
            "modes" -> {
                pickerSelection = selectedKeyboardChoice()
                if (inputMode != InputMode.ENGLISH) selectInputMode(InputMode.ENGLISH)
                typingPanel?.openTool("modes")
            }
            "floating", "onehand" -> {
                val prefs=getSharedPreferences("openless_ime_ui",MODE_PRIVATE)
                val form=if(id=="onehand") "Right" else if(prefs.getString("ime_keyboard_form","Normal")=="Floating") "Normal" else "Floating"
                prefs.edit().putString("ime_keyboard_form",form).apply()
            }
            else -> {
                if(inputMode!=InputMode.ENGLISH)selectInputMode(InputMode.ENGLISH)
                if(inputMode==InputMode.ENGLISH)typingPanel?.openTool(id)
            }
        }
    }

    internal fun refreshInputView() {
        if (inputMode == InputMode.STROKE && appliedKeyboardFootprintKey == keyboardFootprintKey() &&
            strokeController.refreshPanel()) return
        if (inputMode == InputMode.CLIPBOARD && clipboardPanel != null &&
            appliedKeyboardFootprintKey == keyboardFootprintKey()) {
            renderClipboardPanel()
            return
        }
        if (inputMode == InputMode.ENGLISH && typingPanel != null &&
            appliedKeyboardFootprintKey == keyboardFootprintKey()) {
            renderTypingKeyboard()
            refreshLatinCandidateBar()
            liveIme?.repaint()
            return
        }
        replaceSurfaceContent()
    }

    /**
     * Same as refreshInputView(), but slides the freshly built panel's
     * content in from the side matching [slideDirection] (+1 = from the
     * right, -1 = from the left) — used for swipe-triggered mode switches
     * and toggle-segment taps so the transition reads as a continuation of
     * the gesture, not an instant swap. Only the content BELOW the header
     * slides; the explicitly bound header (Logo, mode toggle, backend-link
     * indicator) stays anchored in place across the transition instead of
     * sliding off and back with the rest, which previously read as the
     * Logo "jumping" on every switch. The starting offset uses the screen
     * width rather than each child's own (not yet measured at this point)
     * width.
     */
    private fun refreshInputView(slideDirection: Int) {
        replaceSurfaceContent()
        panelMotion?.slide(resources.displayMetrics.widthPixels.toFloat() * slideDirection)
    }

    // Tapping a toggle segment now slides the panel the same way a
    // left/right swipe does (same refreshInputView(slideDirection)
    // mechanics) — direction follows the segments' own left-to-right
    // InputMode.entries order (see ModeToggle.onDraw()), so tapping a
    // segment to the right slides in from the right, matching what a
    // swipe in that direction would already do. Tapping the
    // already-selected segment has no direction to slide from.
    internal fun buildModeToggle(): View = ImeModeBar(
        this, ImePalette.resolve(isDarkTheme),
        listOf(ui("笔画", "Stroke"), ui("剪贴板", "Clipboard"), ui("键盘", "Keys")),
        listOf(InputMode.STROKE, InputMode.CLIPBOARD, InputMode.ENGLISH).indexOf(inputMode).coerceAtLeast(0),
    ) { index ->
        val selected = listOf(InputMode.STROKE, InputMode.CLIPBOARD, InputMode.ENGLISH)[index]
        val direction = when {
            selected.ordinal > inputMode.ordinal -> 1
            selected.ordinal < inputMode.ordinal -> -1
            else -> null
        }
        selectInputMode(selected, slideDirection = direction)
    }

    private fun selectInputMode(selected: InputMode, slideDirection: Int? = null) {
        keyboardHeader?.cancelInteractions();typingPanel?.cancelInteractions()
        if (inputMode == InputMode.ENGLISH && latinInputMode == LatinInputMode.PINYIN &&
            selected != inputMode && !dictationEditingLocked() && liveIme?.editingToolDraft != true) {
            afterPinyinCommit(
                replacePanel = selected == InputMode.CLIPBOARD || selected == InputMode.STROKE,
                switch = { applyInputMode(selected, slideDirection) },
            )
        } else applyInputMode(selected, slideDirection)
    }

    private fun applyInputMode(selected: InputMode, slideDirection: Int?) {
        if (!liveHandoff(preservePresentation = selected == InputMode.CLIPBOARD || selected == InputMode.STROKE)) return
        if (recording || processing) cancelDictation()
        inputMode = if (selected == InputMode.VOICE) InputMode.ENGLISH else selected
        saveInputMode(inputMode)
        englishLayer = EnglishLayer.LETTERS
        englishComposingWord.clear()
        invalidateEnglishCandidates()
        discardPinyinDraft()
        rimePinyinController.resetAssociationContext()
        strokeController.resetForModeSwitch()
        clipboardSelectionMode = false
        clipboardSelectionAnchor = -1
        clipboardSelectionActive = -1
        if (selected == InputMode.CLIPBOARD && clipboardActionCurrent(sessionEpoch)) {
            importPanelClip()
        }
        shiftState = ShiftState.OFF
        autoShift = false
        clearEnglishAutoText()
        updateAutoShift(refresh = false)
        if (slideDirection != null) refreshInputView(slideDirection) else refreshInputView()
        startLiveImeIfAllowed()
    }

    /**
     * A deliberate header swipe steps through the same mode order
     * order as the toggle switch, clamped at both ends (no wraparound) —
     * swiping left keeps landing on Voice, right keeps landing on English.
     * The new panel slides in from the side matching the ordinal direction
     * (not necessarily the raw finger direction — see SwipeModeContainer).
     */
    internal fun swipeInputMode(direction: Int) {
        val modes = listOf(InputMode.STROKE, InputMode.CLIPBOARD, InputMode.ENGLISH)
        val next = modes[(modes.indexOf(inputMode).coerceAtLeast(0) + direction).coerceIn(0, modes.lastIndex)]
        if (next != inputMode) selectInputMode(next, slideDirection = direction)
    }

    private var typingPanel: ImeTypingPanel? = null

    /** Native presentation is independent of the IME's input/learning backends. */
    private fun buildKeyboardView(): View {
        // Survives a presentation-only rebuild while processing, but this view
        // still cannot cancel a different request started by a newer view.
        var viewVoiceOwner = typingVoiceOwner
        return ImeTypingPanel(
            this,
            ImePalette.resolve(isDarkTheme),
            buildVoiceHeader(),
            onAction = ::handleTypingAction,
            onFeedback = ::performKeyHaptic,
            onSemanticFeedback = ::performSemanticHaptic,
            onVoiceStart = {
                if (computerOpen() || !liveHandoff(true)) false
                else if (recording || processing) {
                    false
                } else if (!rimePinyinController.isEmpty()) {
                    Toast.makeText(this, ui("请先确认拼音候选，再开始说话", "Confirm the Pinyin candidate before speaking"), Toast.LENGTH_SHORT).show()
                    false
                } else {
                    finalizeEnglishComposingWord()
                    if (!recording && !processing) toggleDictation(holdCapture = true)
                    if (recording) {
                        viewVoiceOwner = ImeRequestOwner(sessionEpoch, imeRequestId)
                        typingVoiceOwner = viewVoiceOwner
                        // toggleDictation rendered STARTING before this panel owned the request.
                        // Recompute Cancel now; the first session frame may be delayed.
                        renderVoiceUi()
                    }
                    recording
                }
            },
            onVoiceEnd = { cancelled ->
                val owner = viewVoiceOwner ?: typingVoiceOwner
                if (owner != null && owner == typingVoiceOwner && owner.matches(sessionEpoch, imeRequestId)) {
                    if (cancelled) {
                        viewVoiceOwner = null
                        typingVoiceOwner = null
                        if (recording || processing) cancelDictation()
                    } else if (recording) {
                        // Release stops capture; keep ownership until the result arrives.
                        toggleDictation()
                    }
                }
            },
            onVoiceRelease = { target ->
                val owner = viewVoiceOwner ?: typingVoiceOwner
                if (owner != null && owner == typingVoiceOwner && owner.matches(sessionEpoch, imeRequestId)) {
                    if (target == ImeVoiceSlide.Target.CANCEL) {
                        viewVoiceOwner = null; typingVoiceOwner = null
                        cancelDictation()
                    } else if (target == ImeVoiceSlide.Target.HOLD && recording) {
                        // 保持: lock the recording; a later tap ends it like a normal release.
                        typingVoiceRelease = ImeVoiceSlide.Target.NORMAL
                        rawModeArmed = true
                        renderVoiceUi()
                    } else if (target == ImeVoiceSlide.Target.POLISH && recording) {
                        // 润色: expand the polish-pack chooser before stopping.
                        typingVoiceRelease = target
                        rawModeArmed = false
                        openPolishPackPicker()
                        renderVoiceUi()
                    } else if (recording) {
                        typingVoiceRelease = target
                        rawModeArmed = target == ImeVoiceSlide.Target.NORMAL
                        toggleDictation()
                    }
                }
            },
            interfaceEnglish = englishUi,
            interactionPolicy = interactionPolicy(),
            onClearPreedit = ::clearPinyinEncoding,
            acquireClearField = ::acquireTypingClear,
            onCommitRawPreedit = { if (localChineseMode() != null) handleTypingAction(ImeKeyAction.Enter) else commitRawPinyinInput() },
            onCursorMove = ::handleTypingCursorMove,
            onDeleteWord = ::handleTypingDeleteWord,
            onRepeatDelete = { valid, done ->
                val actor=liveIme
                if(computerOpen() && (actor == null || actor.imageInsertionReady(""))) {
                    try {
                        if (valid()) {
                            val strip = typingPanel?.computerStrip
                            when (ImeComputerConnection.backspaceRoute(
                                hasPinyin = actor?.toolDraftText?.isNotEmpty() == true,
                                hasDraft = strip?.session?.draft?.isNotEmpty() == true,
                            )) {
                                ImeComputerConnection.SpecialKeyRoute.CONSUME_PINYIN -> actor?.backspace(valid, {})
                                ImeComputerConnection.SpecialKeyRoute.CONSUME_DRAFT -> strip?.deleteDraft()
                                ImeComputerConnection.SpecialKeyRoute.REMOTE_BACKSPACE -> strip?.commitBackspace()
                                ImeComputerConnection.SpecialKeyRoute.REMOTE_ENTER -> Unit
                            }
                        }
                    } finally { done() }
                } else if(actor != null && canQueueTyping(actor)) actor.backspace(valid,done)
                else if(valid() && !dictationEditingLocked() && !liveQuarantined && latinInputMode == LatinInputMode.PINYIN && !rimePinyinController.isEmpty()) {
                    rimePinyinController.backspace(::renderPinyinCandidates,
                        { if(valid()) handleTypingAction(ImeKeyAction.Backspace) }, valid, done)
                } else try { if(valid()) handleTypingAction(ImeKeyAction.Backspace) } finally { done() }
            },
            onDeleteGesture = { steps, finished, recall ->
                if(computerOpen() || dictationEditingLocked()) true else {
                    val actor=liveIme
                    if(actor!=null) { actor.previewDeleteGesture(steps,finished,recall);true }
                    else legacyDeleteGesture(steps,finished,recall)
                }
            },
            collectLetterTrace = { liveIme?.let(::canQueueTyping) == true },
            allowPinyinShadow = { localChineseMode() == null && latinInputMode == LatinInputMode.PINYIN && inputMode == InputMode.ENGLISH && personalizedLearningAllowed() && !liveQuarantined && !recording && !processing },
            preferGlide = { liveIme?.let { !it.blocked && it.glideEnabled } == true },
            onToolbarVoice = ::startToolbarDictation,
            onToolbarSettings = ::openKeyboardSettings,
            onHideKeyboard = ::hideKeyboardPanel,
            onSystemInputMethod = ::showSystemInputMethodPicker,
            onLiteral = ::insertTypingLiteral,
            onDirectKey = ::commitDirectKey,
            onLegacyBoundary = { source, prefix ->
                if (liveIme == null && !liveQuarantined && latinInputMode == LatinInputMode.PINYIN && !recording && !processing)
                    rimePinyinController.filterBoundary(source, prefix, ::renderPinyinCandidates)
            },
            onPreeditCursor = { position ->
                val actor=liveIme
                if(actor!=null) actor.setDraftCursor(position)
                else if (localChineseMode() == null) rimePinyinController.setCursor(position) { renderPinyinCandidates(it) }
                true
            },
            onClipboard = { if(!dictationEditingLocked()) selectInputMode(InputMode.CLIPBOARD) },
            onCameraOcr = ::showCameraOcrOverlay,
            onKeyboardChoice = ::selectKeyboardChoice,
            selectedKeyboard = { pickerSelection ?: selectedKeyboardChoice() },
            onRequestFeature = ::requestTypingFeature,
            featureUnavailableReason = ::featureUnavailableReason,
            onExitFeature = ::exitTypingFeature,
            onDimensionsChanged = {
                // Preserve the active drag and its cancel snapshot. Rebuilding
                // the renderer here used to defer previews until finger-up.
                // Invalidate the preference-reading child too: its measure
                // specs can be unchanged, so invalidating only the shell lets
                // View.measure reuse a stale docked height from its cache.
                flexShell?.getChildAt(0)?.requestLayout()
            },
            onToolbarRoute = ::routeToolbarAction,
            onExtensionHeightChanged = {
                // The mounted panel owns strip visibility, including after a rebind.
                flexShell?.getChildAt(0)?.requestLayout()
            },
            onLetterTouch = { key, x, y, trace ->
                val actor = liveIme
                if (computerOpen() && (temporaryFeature != "computer" || toolLease?.invoke() != true)) {
                    true // A disconnected strip never falls through to the phone's editor.
                } else if (computerOpen() && latinInputMode == LatinInputMode.ENGLISH) {
                    handleTypingAction(ImeKeyAction.Text(key)); true
                } else if (actor == null || lockedPinyinLetter(key)) false else if (!canQueueTyping(actor)) true else {
                    if (trace.isNotEmpty()) { actor.glide(trace); consumeShiftOnce() }
                    else { actor.input(key); actor.touch(key.lowercase(), x, y); consumeShiftOnce() }
                    true
                }
            },
        ).also {
            typingPanel = it
            it.onPresentationChanged={window?.window?.decorView?.requestLayout()}
            liveIme?.let(it::setStudioOwner)
            renderTypingKeyboard()
            refreshLatinCandidateBar()
            renderClipboardQuickChip()
            renderVoiceUi()
        }
    }

    private fun renderTypingKeyboard() {
        typingPanel?.renderKeyboard(
            ImeKeyboardLayer.valueOf(englishLayer.name),
            if (latinInputMode == LatinInputMode.PINYIN) ImeTypingLanguage.PINYIN else ImeTypingLanguage.ENGLISH,
            when {
                shiftState == ShiftState.OFF -> ImeLetterCase.LOWER
                shiftState == ShiftState.SHIFT_ONCE -> ImeLetterCase.SHIFT
                else -> ImeLetterCase.CAPS_LOCK
            },
            editorActionLabel(),
            englishUi,
            keyboardChoice = selectedKeyboardChoice(),
        )
    }

    private fun editorActionLabel(): String {
        val options = currentInputEditorInfo?.imeOptions ?: 0
        if (draftEdit != null || options and EditorInfo.IME_FLAG_NO_ENTER_ACTION != 0) return ui("换行", "Return")
        return when (options and EditorInfo.IME_MASK_ACTION) {
            EditorInfo.IME_ACTION_SEARCH -> ui("搜索", "Search")
            EditorInfo.IME_ACTION_SEND -> ui("发送", "Send")
            EditorInfo.IME_ACTION_GO -> ui("前往", "Go")
            EditorInfo.IME_ACTION_NEXT -> ui("下一项", "Next")
            EditorInfo.IME_ACTION_DONE -> ui("完成", "Done")
            else -> ui("换行", "Return")
        }
    }

    private fun lockedPinyinLetter(value: String) = latinInputMode == LatinInputMode.PINYIN &&
        shiftState == ShiftState.CAPS_LOCK && value.singleOrNull()?.lowercaseChar() in 'a'..'z'

    private fun handleTypingAction(action: ImeKeyAction) {
        if (recording || processing || pendingKeyboardChoice != null) return
        // A disconnected strip or a handoff in progress must never fall back to the host.
        if (typingPanel?.computerPanelShowing == true || temporaryFeature == "computer") {
            if (temporaryFeature != "computer" || liveIme == null || toolLease?.invoke() != true) {
                typingPanel?.explainComputerInputUnavailable()
                return
            }
        }
        if (action is ImeKeyAction.Text && lockedPinyinLetter(action.value)) {
            if (dictationEditingLocked()) return
            val letter = action.value.uppercase()
            val actor = liveIme
            if (actor != null) {
                if (canQueueTyping(actor)) actor.insertLiteral(letter, finishWord = true)
            } else if (rimePinyinController.hasCompositionWork()) {
                rimePinyinController.insertLiteral(letter) { renderPinyinCandidates(it) }
            } else currentInputConnection?.commitText(letter, 1)
            return
        }
        if (temporaryFeature != "computer" && !dictationEditingLocked() && localChinese.handle(action)) {
            if (ImeSystemCode.peek() != null || clipOffer != null || calculation != null) renderClipboardQuickChip()
            return
        }
        liveIme?.let { actor ->
            if (!canQueueTyping(actor)) return
            when (action) {
                is ImeKeyAction.Text -> {
                    if (temporaryFeature == "computer" && latinInputMode == LatinInputMode.ENGLISH) actor.insertLiteral(action.value, finishWord = true)
                    else actor.input(action.value, action.literalDecimal)
                    consumeShiftOnce(); return
                }
                ImeKeyAction.Backspace -> {
                    if (temporaryFeature == "computer") {
                        val strip = typingPanel?.computerStrip
                        when (ImeComputerConnection.backspaceRoute(
                            hasPinyin = actor.toolDraftText.isNotEmpty(),
                            hasDraft = strip?.session?.draft?.isNotEmpty() == true,
                        )) {
                            ImeComputerConnection.SpecialKeyRoute.CONSUME_PINYIN -> actor.backspace()
                            ImeComputerConnection.SpecialKeyRoute.CONSUME_DRAFT -> strip?.deleteDraft()
                            ImeComputerConnection.SpecialKeyRoute.REMOTE_BACKSPACE -> strip?.commitBackspace()
                            ImeComputerConnection.SpecialKeyRoute.REMOTE_ENTER -> Unit
                        }
                    } else actor.backspace()
                    return
                }
                ImeKeyAction.Space -> { actor.space(); return }
                ImeKeyAction.Enter -> { if (liveQuarantined) return
                    if (temporaryFeature == "computer") {
                        val strip = typingPanel?.computerStrip
                        when (ImeComputerConnection.enterRoute(
                            hasPinyin = actor.toolDraftText.isNotEmpty(),
                            hasDraft = strip?.session?.draft?.isNotEmpty() == true,
                        )) {
                            ImeComputerConnection.SpecialKeyRoute.CONSUME_PINYIN -> actor.commitRaw()
                            ImeComputerConnection.SpecialKeyRoute.CONSUME_DRAFT -> strip?.sendDraft()
                            ImeComputerConnection.SpecialKeyRoute.REMOTE_ENTER -> strip?.commitEnter()
                            ImeComputerConnection.SpecialKeyRoute.REMOTE_BACKSPACE -> Unit
                        }
                        return
                    }
                    if (actor.editingToolDraft) { actor.input("\n"); return }; if (actor.hasDraft()) {
                    if (latinInputMode == LatinInputMode.PINYIN) actor.commitRaw() else actor.confirm()
                    return
                }; if (!liveHandoff()) return }
                else -> Unit
            }
        }
        if (dictationEditingLocked()) return
        when (action) {
            is ImeKeyAction.Text -> if (action.literalDecimal) commitEnglishChar(action.value, true) else commitEnglishChar(action.value)
            ImeKeyAction.Backspace -> englishDeleteBackward()
            ImeKeyAction.Shift -> cycleEnglishShift()
            ImeKeyAction.Language -> toggleLatinInputMode()
            ImeKeyAction.ToggleNumbers -> handleEnglishBottomModeToggle()
            ImeKeyAction.ToggleSymbols -> handleEnglishRow3ModeToggle()
            // Presentation-only: the panel intercepts this key and shows the
            // keyboard-mode/form popup locally; never reach the service.
            ImeKeyAction.ShowKeyboardModes -> Unit
            ImeKeyAction.Space -> {
                if (latinInputMode == LatinInputMode.PINYIN) {
                    rimePinyinController.space { renderPinyinCandidates(it) }
                } else {
                    finalizeEnglishComposingWord()
                    commitEnglishSpace()
                }
            }
            ImeKeyAction.Enter -> {
                if (latinInputMode != LatinInputMode.PINYIN) finalizeEnglishComposingWord()
                sendEnterKey()
            }
        }
    }

    /** Bottom-row toggle: always jumps straight to/from Letters, regardless of which of Numbers/Symbols was showing (matches iOS's own "ABC" key). */
    private fun finishPinyinBeforeNumbers() {
        if (latinInputMode == LatinInputMode.PINYIN && !liveQuarantined) {
            // Queue behind pending letters, never synthesize Enter in a tool editor.
            val actor = liveIme
            if (actor != null) actor.finishPinyinForSwitch() else commitRawPinyinInput()
        }
    }

    private fun handleEnglishBottomModeToggle() {
        if (englishLayer == EnglishLayer.LETTERS) finishPinyinBeforeNumbers()
        englishLayer = if (englishLayer == EnglishLayer.LETTERS) EnglishLayer.NUMBERS else EnglishLayer.LETTERS
        if (latinInputMode == LatinInputMode.ENGLISH) shiftState = ShiftState.OFF
        autoShift = false
        // Finalizing English publishes an empty candidate row. During pinyin
        // composition that invalidates the live selection handles on a 123 round trip.
        if (latinInputMode != LatinInputMode.PINYIN) finalizeEnglishComposingWord()
        updateAutoShift(refresh = false)
        refreshInputView()
    }

    /** Symbol entry opens Symbols from letters/numbers; its 123 key opens the separate numeric grid. */
    private fun handleEnglishRow3ModeToggle() {
        if (englishLayer == EnglishLayer.SYMBOLS) finishPinyinBeforeNumbers()
        englishLayer = if (englishLayer == EnglishLayer.SYMBOLS) EnglishLayer.NUMBERS else EnglishLayer.SYMBOLS
        refreshInputView()
    }

    private fun cycleEnglishShift() {
        // Cycles lowercase -> capitalize-next -> caps-lock -> lowercase. A
        // capital turned on for a sentence start goes straight back off: the
        // user tapping Shift there wants lowercase, not caps lock.
        shiftState = when {
            latinInputMode == LatinInputMode.PINYIN -> if (shiftState == ShiftState.CAPS_LOCK) ShiftState.OFF else ShiftState.CAPS_LOCK
            autoShift && shiftState == ShiftState.SHIFT_ONCE -> ShiftState.OFF
            shiftState == ShiftState.OFF -> ShiftState.SHIFT_ONCE
            shiftState == ShiftState.SHIFT_ONCE -> ShiftState.CAPS_LOCK
            else -> ShiftState.OFF
        }
        autoShift = false
        applyShiftState()
    }

    /**
     * Turns a one-shot capital on at a sentence start (see
     * EnglishAutoText.isSentenceStart) and back off once the caret leaves
     * it — but only a capital it turned on itself; the user's own Shift or
     * caps lock is never overridden. Pass refresh = false when the caller
     * rebuilds the input view anyway.
     */
    private fun updateAutoShift(refresh: Boolean = true) {
        if (shiftState == ShiftState.CAPS_LOCK || (shiftState == ShiftState.SHIFT_ONCE && !autoShift)) return
        val applies = getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getBoolean("ime_english_auto_capitalize", false) &&
            !isSensitiveField(currentInputEditorInfo) && inputMode == InputMode.ENGLISH &&
            latinInputMode == LatinInputMode.ENGLISH &&
            englishLayer == EnglishLayer.LETTERS &&
            EnglishAutoText.allowsAutoCapitals(currentInputEditorInfo?.inputType ?: 0)
        val wanted = applies && currentInputConnection
            ?.getTextBeforeCursor(EnglishAutoText.SENTENCE_LOOKBEHIND, 0)
            ?.let { EnglishAutoText.isSentenceStart(it) } == true
        val next = when {
            wanted && shiftState == ShiftState.OFF -> ShiftState.SHIFT_ONCE
            !wanted && autoShift -> ShiftState.OFF
            else -> return
        }
        shiftState = next
        autoShift = next == ShiftState.SHIFT_ONCE
        if (refresh) applyShiftState()
    }

    private fun englishEditAnchor(connection: android.view.inputmethod.InputConnection): EnglishEditAnchor? {
        val extracted = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0) ?: return null
        if (extracted.selectionStart < 0 || extracted.selectionStart != extracted.selectionEnd) return null
        return EnglishEditAnchor(connection, extracted.startOffset + extracted.selectionStart)
    }

    private fun clearEnglishAutoText() {
        englishAutoSpace = null
        lastEnglishSpace = null
        lastEnglishSpaceAt = 0L
    }

    private fun invalidateEnglishAutoTextSelection(start: Int, end: Int) {
        if (start != end || start < 0) {
            clearEnglishAutoText()
            return
        }
        if (englishAutoSpace?.offset != start) englishAutoSpace = null
        if (lastEnglishSpace?.offset != start) {
            lastEnglishSpace = null
            lastEnglishSpaceAt = 0L
        }
    }

    /** Space on the English/pinyin keyboard; in English mode a second quick tap after a word turns "word " into "word. ". */
    private fun commitEnglishSpace() {
        val connection = currentInputConnection ?: return
        val now = android.os.SystemClock.uptimeMillis()
        val position = englishEditAnchor(connection)
        val elapsed = now - lastEnglishSpaceAt
        val quickSecondTap = lastEnglishSpace != null && lastEnglishSpace == position &&
            elapsed >= 0L && elapsed < DOUBLE_SPACE_WINDOW_MS
        clearEnglishAutoText()
        if (quickSecondTap &&
            latinInputMode == LatinInputMode.ENGLISH &&
            !ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0) &&
            EnglishAutoText.doubleSpaceMakesFullStop(connection.getTextBeforeCursor(2, 0) ?: "")
        ) {
            if (connection.deleteSurroundingText(1, 0)) connection.commitText(". ", 1)
            return
        }
        if (connection.commitText(" ", 1)) {
            lastEnglishSpace = englishEditAnchor(connection)
            lastEnglishSpaceAt = now
        }
    }

    /** Backspace on the English keyboard: same field edit as everywhere else, plus keeping englishComposingWord (and therefore the candidate bar) in sync. In Pinyin mode, deletes from the (never-committed) encoding instead — falls back to the normal field edit only once the encoding is already empty (plan 3.3: "编码为空时 Backspace 恢复现有普通删除"). */
    private fun englishDeleteBackward() {
        if (latinInputMode == LatinInputMode.PINYIN) {
            rimePinyinController.backspace({ renderPinyinCandidates(it) }, {
                rimePinyinController.resetAssociationContext()
                deleteBackward()
            })
            return
        }
        clearEnglishAutoText()
        deleteBackward()
        if (englishComposingWord.isNotEmpty()) {
            englishComposingWord.deleteCharAt(englishComposingWord.length - 1)
        }
        updateEnglishCandidates()
    }

    private class LatinCandidate(val label: String, val longPress: (() -> Unit)?,
        val identity: ImeCandidateIdentity? = null, val action: () -> Unit)

    /** Provider callbacks become target-bound actions; presentation owns view reuse. */
    private fun populateLatinCandidateRow(
        candidates: List<LatinCandidate>,
        leadingLabel: String? = null,
        statusHint: String? = null,
    ) {
        if (liveIme != null || liveQuarantined) return
        val epoch = sessionEpoch
        val composition = if (latinInputMode == LatinInputMode.PINYIN) rimePinyinController.compositionIdentity() else leadingLabel?.let { epoch to it }
        displayMailbox.offer display@{
        if (epoch != sessionEpoch || liveIme != null || liveQuarantined) return@display
        typingPanel?.setCandidatePagination(null)
        typingPanel?.submitCandidates(candidates.map { candidate ->
            ImeTypingPanel.Candidate(
                candidate.label,
                select = { if (epoch == sessionEpoch && inputMode == InputMode.ENGLISH) candidate.action() },
                forget = candidate.longPress?.let { action ->
                    { if (epoch == sessionEpoch && inputMode == InputMode.ENGLISH) action() }
                },
                identity = candidate.identity ?: ImeCandidateIdentity(candidate.label,"latin","${candidate.label}:${System.identityHashCode(candidate.action)}",candidate.action),
            )
        }, leadingLabel, statusHint, composition, displayFrame = true)
        }
    }

    private fun commitPinyinText(text:String): ImePendingWrite.Outcome {
        if(liveIme!=null || liveQuarantined || ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) return ImePendingWrite.Outcome.NOT_SENT
        val connection = currentInputConnection ?: return ImePendingWrite.Outcome.NOT_SENT
        val output = runCatching { outputScript(text) }.getOrNull() ?: return ImePendingWrite.Outcome.NOT_SENT
        // Binder rejection or an exception after dispatch is not proof of non-delivery.
        val accepted = runCatching { connection.commitText(output,1) }.getOrDefault(false)
        if (!accepted || connection !== currentInputConnection) return ImePendingWrite.Outcome.UNKNOWN
        runCatching { rimePinyinController.recordCommittedText(text); performSemanticHaptic(ImeFeedbackIntent.SELECTION) }
        return ImePendingWrite.Outcome.APPLIED
    }

    /** Digit and popup keys are word boundaries, never letter evidence or candidate input. */
    private fun commitDirectKey(value: String) {
        if (computerOpen()) { handleTypingAction(ImeKeyAction.Text(value, true)); return }
        if (value.isEmpty() || dictationEditingLocked() || pendingKeyboardChoice != null) return
        if (localChineseMode() != null && localChinese.composing) { localChinese.handle(ImeKeyAction.Text(value, true)); return }
        val actor = liveIme
        when {
            actor != null -> {
                if (!canQueueTyping(actor)) return
                actor.insertLiteral(value, finishWord = true)
            }
            latinInputMode == LatinInputMode.PINYIN && rimePinyinController.hasCompositionWork() -> {
                // Includes queued keys whose spelling has not reached the UI yet.
                rimePinyinController.insertDirect(value, ::renderPinyinCandidates)
            }
            else -> {
                if (currentInputConnection?.commitText(value, 1) != true) return
                clearEnglishAutoText()
                if (latinInputMode == LatinInputMode.ENGLISH) finalizeEnglishComposingWord()
            }
        }
        if (actor == null && value.length == 1 && value[0] in ImeCalculation.SYMBOLS) {
            scheduleCalculation(true)
        }
        consumeShiftOnce()
    }

    private fun insertTypingLiteral(value:String):Boolean {
        if (computerOpen() && (temporaryFeature != "computer" || toolLease?.invoke() != true)) return false
        val actor=liveIme
        return if(actor!=null && !actor.blocked && !actor.hasDraft()){actor.insertLiteral(value);true}
        else if(actor!=null || liveQuarantined || dictationEditingLocked()) false
        else if(latinInputMode==LatinInputMode.PINYIN) {
            // Always serialize, including when the UI encoding snapshot is still empty
            // but earlier keystrokes are waiting on the Rime worker.
            rimePinyinController.insertLiteral(value,::renderPinyinCandidates);true
        } else {finalizeEnglishComposingWord();currentInputConnection?.commitText(value,1)==true}
    }

    private fun clearPinyinEncoding() {
        if (localChineseMode() != null) { localChinese.clear(); return }
        liveIme?.let { it.clearDraft(); return }
        if (liveQuarantined) return
        discardPinyinDraft()
    }

    /** Invalidates queued decoder work and removes its UI without touching the editor. */
    private fun discardPinyinDraft() {
        localChinese.reset()
        rimePinyinController.clear()
        displayMailbox.cancel()
        clearLatinCandidatePresentation()
    }

    private fun clearLatinCandidatePresentation() {
        typingPanel?.let { panel ->
            panel.setCandidatePagination(null)
            panel.setDraftCursor(-1, resubmit = false)
            panel.submitCandidates(emptyList(), null, displayFrame = true)
        }
    }

    private fun commitRawPinyinInput() {
        liveIme?.let { it.commitRaw(); return }
        if (liveQuarantined) return
        if (latinInputMode != LatinInputMode.PINYIN || ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) return
        rimePinyinController.commitRawInput({ renderPinyinCandidates(it) }, {})
    }

    private fun handleTypingCursorMove(delta: Int) {
        if (computerOpen()) return
        if (delta == 0 || liveQuarantined) return
        liveIme?.let { it.moveCursor(delta); return }
        if (latinInputMode == LatinInputMode.PINYIN && !rimePinyinController.isEmpty()) return
        finalizeEnglishComposingWord()
        val key = if (delta > 0) android.view.KeyEvent.KEYCODE_DPAD_RIGHT else android.view.KeyEvent.KEYCODE_DPAD_LEFT
        repeat(kotlin.math.abs(delta).coerceAtMost(128)) { sendClipboardCursorKey(key) }
    }

    private var deleteGestureConnection: android.view.inputmethod.InputConnection? = null
    private var deleteGestureText: String? = null
    // Each boundary points into the immutable pre-gesture text, including the removed suffix.
    private val deleteBoundaries = mutableListOf<Int>()
    private var deleteGestureOriginalStart = 0
    private var deleteGestureOriginalEnd = 0
    private var deleteGestureExpectedStart = 0
    private var deleteGestureExpectedEnd = 0
    private var deleteGestureInvalid = false
    private var deleteGestureDraftRevision: Long? = null
    private fun legacyDeleteGesture(steps: Int, finished: Boolean, recall: Boolean): Boolean {
        try {
            if (liveQuarantined) return true
            val connection = currentInputConnection ?: return true
            if(deleteGestureInvalid) return true
            // A held pointer belongs to its original editor. Never reinterpret its
            // release/cancel as a new deletion after focus has moved elsewhere.
            if (deleteGestureConnection != null && deleteGestureConnection !== connection) { deleteGestureInvalid=true; return true }
            val hasDraft = latinInputMode == LatinInputMode.PINYIN && rimePinyinController.hasCompositionWork()
            if (deleteGestureDraftRevision != null || hasDraft) {
                val revision = rimePinyinController.inputRevision()
                if (deleteGestureConnection == null) {
                    deleteGestureDraftRevision = revision
                    deleteGestureConnection = connection
                }
                // A gesture started on spelling never falls through to deleting host text.
                if (!hasDraft || deleteGestureDraftRevision != revision) { deleteGestureInvalid=true; return true }
                if (finished && !recall) repeat(steps.coerceIn(0, 128)) {
                    rimePinyinController.backspace({ renderPinyinCandidates(it) }, {})
                }
                return true
            }
            val extracted = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0) ?: return false
            if (extracted.startOffset != 0 || extracted.partialStartOffset >= 0) return false
            val text = extracted.text?.toString() ?: return false
            if (deleteGestureText == null) {
                deleteGestureConnection = connection
                deleteGestureText = text
                deleteGestureOriginalStart=extracted.selectionStart
                deleteGestureOriginalEnd=extracted.selectionEnd
                deleteGestureExpectedStart=extracted.selectionStart
                deleteGestureExpectedEnd=extracted.selectionEnd
                val end = maxOf(extracted.selectionStart, extracted.selectionEnd)
                if (end !in 0..text.length || !ImeSelectionPolicy.isBoundary(text, end)) {
                    deleteGestureInvalid = true; return true
                }
                deleteBoundaries.add(end)
            }
            val original = checkNotNull(deleteGestureText)
            val end = deleteBoundaries.first()
            val from = deleteBoundaries.last()
            if (original.removeRange(from, end) != text || extracted.selectionStart != deleteGestureExpectedStart || extracted.selectionEnd != deleteGestureExpectedEnd) {
                deleteGestureInvalid = true; return true
            }
            val target = if (recall) 0 else steps.coerceIn(0, 128)
            while (deleteBoundaries.lastIndex > target) deleteBoundaries.removeAt(deleteBoundaries.lastIndex)
            while (deleteBoundaries.lastIndex < target && deleteBoundaries.last() > 0) {
                deleteBoundaries.add(ImeSelectionPolicy.move(original, deleteBoundaries.last(), -1))
            }
            val to = deleteBoundaries.last()
            if (from == to) return true
            deleteGestureInvalid = true
            connection.beginBatchEdit()
            try {
                if (extracted.selectionStart != from || extracted.selectionEnd != from) {
                    if (!connection.setSelection(from, from)) return true
                }
                val applied = if (to < from) connection.deleteSurroundingText(from - to, 0)
                    else connection.commitText(original.substring(from, to), 1)
                if (!applied) return true
                deleteGestureExpectedStart = to
                deleteGestureExpectedEnd = to
                if (to == end && deleteGestureOriginalStart != deleteGestureOriginalEnd) {
                    if (!connection.setSelection(deleteGestureOriginalStart, deleteGestureOriginalEnd)) return true
                    deleteGestureExpectedStart = deleteGestureOriginalStart
                    deleteGestureExpectedEnd = deleteGestureOriginalEnd
                }
                deleteGestureInvalid = false
            } finally { connection.endBatchEdit() }
            return true
        } finally {
            if (finished || recall) { deleteBoundaries.clear(); deleteGestureConnection = null; deleteGestureText = null;deleteGestureDraftRevision=null;deleteGestureInvalid=false }
        }
    }
    /** Acquired at physical DOWN, never renewed at CLEAR/UP. Unverifiable editors fail closed. */
    private fun acquireTypingClear(): () -> Unit {
        if (computerOpen()) return {}
        if(dictationEditingLocked() || liveQuarantined) return {}
        val actor = liveIme
        if (actor != null) {
            val snapshot = runCatching { liveImePort?.readNow() }.getOrNull() ?: return {}
            return actor.acquireClearGesture(snapshot)
        }
        val connection = currentInputConnection ?: return {}
        val epoch = sessionEpoch
        val revision = dangerousEditorRevision
        val draftRevision = rimePinyinController.inputRevision()
        val hadDraft = latinInputMode == LatinInputMode.PINYIN && rimePinyinController.hasCompositionWork()
        fun snapshot(): String? {
            val text = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest().apply {
                flags=android.view.inputmethod.InputConnection.GET_TEXT_WITH_STYLES
            }, 0) ?: return null
            if (text.startOffset != 0 || text.partialStartOffset >= 0 || text.partialEndOffset >= 0) return null
            // Include composing spans as well as the selection and complete text.
            val value = text.text ?: return null
            if (text.selectionStart !in 0..value.length || text.selectionEnd !in 0..value.length) return null
            val spans=if (value is android.text.Spanned) android.text.SpannableString(value) else null
            return org.json.JSONArray().put(value.toString()).put(text.selectionStart).put(text.selectionEnd)
                .put(if (spans != null) android.view.inputmethod.BaseInputConnection.getComposingSpanStart(spans) else -1)
                .put(if (spans != null) android.view.inputmethod.BaseInputConnection.getComposingSpanEnd(spans) else -1).toString()
        }
        // Clearing our local draft needs no host capabilities. Clearing a field does.
        val original = if (hadDraft) null else runCatching { snapshot() }.getOrNull() ?: return {}
        if (original != null && org.json.JSONArray(original).getInt(3) >= 0) return {}
        var consumed = false
        return clear@{
            if (consumed) return@clear
            consumed = true
            if (epoch != sessionEpoch || revision != dangerousEditorRevision || currentInputConnection !== connection ||
                liveIme != null || dictationEditingLocked() || liveQuarantined ||
                rimePinyinController.inputRevision() != draftRevision) return@clear
            if (hadDraft) { clearPinyinEncoding(); return@clear }
            if (original == null || runCatching { snapshot() }.getOrNull() != original) return@clear
            val length = org.json.JSONArray(original).getString(0).length
            if (connection.setSelection(0, length)) connection.commitText("", 1)
        }
    }
    private var dangerousEditorRevision = 0L
    /** Local keyboard the polish/translation tool temporarily replaced, if any. */
    private var keyboardModeBeforeFeature: String? = null
    private fun isLocalKeyboardMode(choice: String?) = choice != null &&
        (choice in ImeChineseCodes.modes || choice == "stroke")
    /**
     * Local keyboard (九键/双拼/五笔/手写/笔画) that a polish/translation actor would
     * temporarily cover. Local sessions stay silent while a live actor exists, so the
     * choice has to be captured *before* the tool starts its own actor.
     */
    internal fun keyboardModeBeforeTool(id: String): String? {
        if (id != "polish" && id != "translation" && id != "computer") return null
        if (inputMode != InputMode.ENGLISH) return null
        return localChineseMode() ?: getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
            .getString("ime_keyboard_choice", null)
            ?.takeIf { isLocalKeyboardMode(it) }
    }
    internal fun featureUnavailableReason(): String {
        val info = currentInputEditorInfo ?: return "请先点选普通文本框"
        if (ImeLearningPolicy.isPassword(info.inputType) || ImeEditorFieldPolicy.prefersNumeric(info.inputType) ||
            (info.inputType and InputType.TYPE_MASK_CLASS) != InputType.TYPE_CLASS_TEXT ||
            !ImeLearningPolicy.allowsLearning(info.inputType, info.imeOptions)) return "当前输入框受限，请切换到普通文本框"
        if (liveQuarantined) return "请核对已写入的内容，再重新进入输入框"
        if (draftPurpose == DraftPurpose.PHRASE) return "请先结束常用语编辑"
        if (liveIme?.hasDraft() == true || localChinese.composing || !rimePinyinController.isEmpty())
            return "请返回键盘，先选字或取消当前拼音"
        return "工具暂不可用，请稍后重试"
    }
    private fun requestTypingFeature(id:String):ImeLiveSession? {
        if(dictationEditingLocked() || liveQuarantined)return null
        val existing=liveIme
        // Capability flags do not identify the private document captured by a port.
        // Never re-label a closed or different tool, even on a same-name reopen.
        if (id == "handwriting" && existing != null && liveImePort != null && existing.handwritingEnabled) {
            temporaryFeature=id
            return existing
        }
        val previousLocalMode = keyboardModeBeforeTool(id)
        if(!liveHandoff(true))return null
        temporaryFeature=id
        keyboardModeBeforeFeature = previousLocalMode
        startLiveImeIfAllowed()
        if (id == "computer" && liveIme != null) beforeComputerLanguage = latinInputMode
        if(liveIme==null){temporaryFeature=null;keyboardModeBeforeFeature=null}
        return liveIme
    }
    /**
     * Closing polish/translation must restore exactly the keyboard that was active
     * before it opened. When that was a local mode, the tool-only actor would keep
     * suppressing it (and leave the 26-key layout), so retire the actor and repaint
     * the local keyboard instead.
     */
    private fun restoreKeyboardAfterFeature(choice: String?) {
        if (!isLocalKeyboardMode(choice)) return
        // The saved preference already names the local mode; only the tool-only
        // actor stands between it and the local session.
        // Preserve the current form/font: the default clear would reset the panel to
        // the Normal 26-key surface and flash before the local repaint below lands.
        stopLiveIme(preservePresentation = true)
        val panel = typingPanel ?: return
        panel.submitCandidates(emptyList(), null, null)
        // Repaint this panel in place: a surface rebuild would discard the
        // pre-feature presentation the user is returning to.
        renderTypingKeyboard()
        refreshLatinCandidateBar()
    }

    private fun handleTypingDeleteWord() {
        if (computerOpen()) { handleTypingAction(ImeKeyAction.Backspace); return }
        liveIme?.let { if (it.editingToolDraft || it.hasDraft()) { it.clearDraft(); return }; if (!liveHandoff()) return }
        if (liveQuarantined) return
        if (latinInputMode == LatinInputMode.PINYIN && rimePinyinController.hasCompositionWork()) {
            clearPinyinEncoding()
            return
        }
        clearEnglishAutoText()
        finalizeEnglishComposingWord()
        val connection = currentInputConnection ?: return
        val selected = connection.getSelectedText(0)?.toString()
        if (!selected.isNullOrEmpty()) {
            if (connection.commitText("", 1)) offerUndoDeleteChip(selected)
            return
        }
        val before = connection.getTextBeforeCursor(24, 0)?.toString().orEmpty()
        if (before.isEmpty()) return
        val deleteLen = computeWordDeleteLength(before)
        if (deleteLen <= 0) return
        val removed = before.takeLast(deleteLen)
        if (connection.deleteSurroundingText(deleteLen, 0)) {
            rimePinyinController.resetAssociationContext()
            offerUndoDeleteChip(removed)
        }
    }

    private fun computeWordDeleteLength(before: String): Int {
        var idx = before.length
        while (idx > 0 && before[idx - 1].isWhitespace()) idx--
        if (idx == 0) return before.length
        val last = before[idx - 1]
        if (last.isLetterOrDigit() && last.code < 128) {
            while (idx > 0 && (before[idx - 1].isLetterOrDigit() && before[idx - 1].code < 128 || before[idx - 1] == '\'')) idx--
        } else if (last in '\u4e00'..'\u9fff') {
            var chars = 0
            while (idx > 0 && chars < 4 && before[idx - 1] in '\u4e00'..'\u9fff') {
                idx--
                chars++
            }
        } else {
            idx -= Character.charCount(before.codePointBefore(idx))
        }
        return (before.length - idx).coerceAtLeast(1)
    }

    private fun offerUndoDeleteChip(deleted: String) {
        if (deleted.isEmpty() || isSensitiveField(currentInputEditorInfo)) return
        quickChipPayload = deleted
        // Grapheme-safe preview: take(10) could split a surrogate/ZWJ emoji in
        // the deleted text into replacement boxes on the undo chip.
        val preview = ImeGraphemeText.preview(deleted, 10)
        quickChipLabel = ui("撤销删除「$preview」", "Undo \"$preview\"")
        val expiresAt = android.os.SystemClock.elapsedRealtime() + ImeUndoExpiry.TTL_MS
        quickChipExpiresAtMs = expiresAt
        quickChipIsUndoDelete = true
        undoOffer = ImeUndoOffer(sessionEpoch, expiresAt, sensitiveAtOffer = false)
        // Actually withdraw the chip at 15s; previously only the deadline was
        // recorded, so the chip stayed visible (rendered) past its expiry.
        undoExpiry.schedule(ImeUndoExpiry.TTL_MS)
        renderClipboardQuickChip()
    }

    /** Revokes only the undo-delete offer, leaving newer suggestions intact. */
    private fun revokeUndoDeleteChip() {
        if (!quickChipIsUndoDelete) return
        undoExpiry.cancel()
        undoOffer = null
        quickChipPayload = null
        quickChipLabel = null
        quickChipExpiresAtMs = 0L
        quickChipIsUndoDelete = false
    }

    /**
     * Identity-guarded removal of the undo chip: expiry and stale dismiss
     * run through here so a callback captured for an older offer instance
     * (value-equal replacement included) can neither withdraw the newer
     * offer nor hide its chip. Returns true when the deadline had already
     * passed (expiry); a plain dismiss of the still-current offer returns
     * false but still withdraws it.
     */
    private fun dismissUndoQuickChip(captured: ImeUndoOffer?): Boolean {
        if (!imeUndoOfferIsCurrent(undoOffer, captured)) return false
        if (!quickChipIsUndoDelete) return false
        val due = imeUndoExpiryDue(undoOffer, quickChipIsUndoDelete,
            android.os.SystemClock.elapsedRealtime())
        revokeUndoDeleteChip()
        typingPanel?.setClipboardSuggestion(null, {}, {})
        return due
    }

    private var structuredClipboard = emptyList<ImeStructuredClipboard.Suggestion>()
    private var structuredClipboardEpoch = -1L
    private fun offerClipboardQuickChip(rawText: String) {
        // A newer clipboard offer supersedes any undo-delete chip (and its timer).
        undoExpiry.cancel()
        undoOffer = null
        quickChipPayload = null
        quickChipLabel = null
        structuredClipboard = ImeStructuredClipboard.parse(rawText)
        structuredClipboardEpoch = sessionEpoch
        quickChipExpiresAtMs = android.os.SystemClock.elapsedRealtime() + 120_000L
        quickChipIsUndoDelete = false
        val epoch = sessionEpoch
        android.os.Handler(Looper.getMainLooper()).postDelayed({
            if (epoch == structuredClipboardEpoch && android.os.SystemClock.elapsedRealtime() >= quickChipExpiresAtMs) dismissQuickChip()
        }, 120_000L)
        renderClipboardQuickChip()
    }

    private fun importStructuredClipboard() {
        if (!isInputViewShown || currentInputConnection == null || isSensitiveField(currentInputEditorInfo) || liveIme != null || liveQuarantined ||
            getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getBoolean("ime_actor_enabled", false) || clipboardSourceSensitive()) return
        val clip = clipboardManager.primaryClip ?: return
        val text = clip.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text ?: return
        clipOffer = null
        offerClipboardQuickChip(text.toString())
    }

    private fun dismissQuickChip() {
        undoExpiry.cancel()
        undoOffer = null
        quickChipPayload = null
        quickChipLabel = null
        structuredClipboard = emptyList()
        if (liveIme == null) typingPanel?.setLiveSuggestionChips(emptyList())
        quickChipExpiresAtMs = 0L
        quickChipIsUndoDelete = false
        typingPanel?.setClipboardSuggestion(null, {}, {})
    }

    private fun showLiveCandidateActions(model:ImeLiveSession,row:ImeLiveRow) {
        if(liveIme!==model||model.blocked)return
        val dialog=android.app.AlertDialog.Builder(this).setTitle(row.text).setItems(arrayOf("屏蔽此候选","临时降权","本会话置顶","取消置顶")){_,which->model.candidateAction(row,listOf("block","lower","pin","unpin")[which])}.create()
        dialog.window?.setType(android.view.WindowManager.LayoutParams.TYPE_APPLICATION_ATTACHED_DIALOG)
        dialog.window?.attributes=dialog.window?.attributes?.apply{token=window?.window?.decorView?.windowToken}
        dialog.show()
    }
    private fun clipboardSourceSensitive(): Boolean =
        android.os.Build.VERSION.SDK_INT >= 24 && clipboardManager.primaryClipDescription?.extras
            ?.getBoolean("android.content.extra.IS_SENSITIVE", false) == true
    private fun requestLiveHistory(model:ImeLiveSession) {
        if(liveIme!==model||model.blocked||liveImePort?.readNow()==null||!model.clipboardEnabled)return
        model.showClipboard()
        if(isSensitiveField(currentInputEditorInfo)||clipboardSourceSensitive())return
        val clip=clipboardManager.primaryClip?:return
        if(android.os.Build.VERSION.SDK_INT>=24&&clip.description.extras?.getBoolean("android.content.extra.IS_SENSITIVE",false)==true)return
        val text=clip.takeIf{it.itemCount>0}?.getItemAt(0)?.text?:return
        if(text.length<=4096)model.showClipboard(text.toString(),false)
    }
    private fun requestSystemCode(model:ImeLiveSession) {
        if(liveIme!==model||model.blocked||isSensitiveField(currentInputEditorInfo)||liveImePort?.readNow()==null)return
        if (ImeSystemCode.peek() != null) renderClipboardQuickChip()
        else runCatching{startActivity(android.content.Intent(this,ImeSmsConsentActivity::class.java).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))}.onFailure{updateStatus("系统短信授权界面不可用，请手动输入验证码")}
    }
    private fun inlineAllowed(allowNumericCode: Boolean = false): Boolean = temporaryFeature == null && isInputViewShown && !liveQuarantined && !dictationEditingLocked() &&
        (!isSensitiveField(currentInputEditorInfo) || (allowNumericCode && currentInputEditorInfo?.let {
            (it.inputType and InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_NUMBER &&
                ImeLearningPolicy.allowsLearning(it.inputType, it.imeOptions)
        } == true)) && draftEdit == null && currentInputConnection != null &&
        (liveIme?.let { !it.blocked && !it.hasDraft() && !it.editingToolDraft }
            ?: (!localChinese.composing && !rimePinyinController.hasCompositionWork() && englishComposingWord.isEmpty()))

    // Selection notifications can arrive for every write. Never query the host
    // inline here; live sessions already publish math from the verified snapshot.
    private var mathEpoch = -1L
    private val mathProbe = Runnable {
        if (mathEpoch == sessionEpoch && liveIme == null && typingPanel != null) {
            val next = currentCalculation()
            if (next != calculation) {
                calculation = next
                renderClipboardQuickChip()
            }
        }
    }
    private fun scheduleCalculation(eligible: Boolean) {
        handler.removeCallbacks(mathProbe)
        if (calculation != null) {
            calculation = null
            renderClipboardQuickChip()
        }
        if (eligible && liveIme == null && typingPanel != null) {
            mathEpoch = sessionEpoch
            handler.postDelayed(mathProbe, 100L)
        }
    }

    private fun currentCalculation(): ImeCalculation? = runCatching {
        if (!inlineAllowed()) return null
        val connection = currentInputConnection ?: return null
        val before = connection.getTextBeforeCursor(ImeCalculation.LIMIT + 1, 0) ?: return null
        ImeCalculation.from(before.toString())?.takeIf { connection.getSelectedText(0).isNullOrEmpty() }
    }.getOrNull()

    private fun renderClipboardQuickChip() {
        val panel = typingPanel ?: return
        val model = liveIme
        val epoch = sessionEpoch
        fun insert(value: String): Boolean {
            if (epoch != sessionEpoch || panel !== typingPanel || liveIme !== model || !inlineAllowed()) return false
            if (model == null) return currentInputConnection?.commitText(value, 1) == true
            model.insertLiteral(value)
            return true
        }
        fun pasteCode(digits: String, offer: ImeSystemCode.Offer? = null): Boolean {
            val connection = currentInputConnection ?: return false
            fun valid() = epoch == sessionEpoch && panel === typingPanel && liveIme === model &&
                connection === currentInputConnection && inlineAllowed(allowNumericCode = true) && (model == null || liveImePort != null)
            if (!valid()) return false
            val commit: (String) -> Boolean = { valid() && connection.commitText(it, 1) }
            return if (offer != null) codePaste.startOffer(offer, commit) else codePaste.start(digits, commit)
        }
        if (inlineAllowed(allowNumericCode = true)) {
            ImeSystemCode.peek()?.takeIf { model == null || liveImePort != null }?.let { offer ->
                panel.setClipboardSuggestion("验证码：${offer.digits}（点击填入）", {
                    if (epoch == sessionEpoch && panel === typingPanel && model === liveIme && inlineAllowed(allowNumericCode = true)) {
                        // Compact headers hide the chip before invoking this callback.
                        if (!pasteCode(offer.digits, offer) && epoch == sessionEpoch && panel === typingPanel && model === liveIme) {
                            renderClipboardQuickChip()
                        }
                    }
                }, { ImeSystemCode.take(offer) }, urgent = true)
                return
            }
        }
        if (inlineAllowed() && !quickChipIsUndoDelete) {
            calculation?.let { math ->
                panel.setClipboardSuggestion(math.suffix, {
                    // Both labels complete the expression already in the editor, never duplicate it.
                    if (calculation == math && currentCalculation() == math && insert(math.suffix)) {
                        calculation = null
                        panel.setClipboardSuggestion(null, {}, {})
                    }
                }, {}, math.equation)
                return
            }
            clipOffer?.takeIf { clipRemaining(it.timestamp) > 0 }?.let { offer ->
                val otp = ImeSystemCode.extract(offer.text) ?: offer.text.takeIf { it.matches(Regex("[0-9]{4,8}")) }
                panel.setClipboardSuggestion(if (otp != null) "验证码：$otp（点击填入）" else offer.preview, {
                    if (clipOffer === offer && readFreshClip() == offer &&
                        (if (otp != null) pasteCode(otp) else insert(offer.text))) {
                        consumedClip = offer.timestamp
                        clipOffer = null
                        clipboardExpiry.clear()
                        dismissQuickChip()
                    }
                }, { clipOffer = null; dismissQuickChip() })
                return
            }
        }
        if (liveQuarantined || model != null) { panel.setClipboardSuggestion(null, {}, {}); return }
        val now = android.os.SystemClock.elapsedRealtime()
        if (isSensitiveField(currentInputEditorInfo) || !isInputViewShown) {
            // A sensitive (or hidden) field must also revoke any undo chip
            // created in the previous field: clear its offer, payload and
            // timer so no stale undo prompt can linger or be tapped here.
            if (quickChipIsUndoDelete) {
                revokeUndoDeleteChip()
                panel.setClipboardSuggestion(null, {}, {})
            } else {
                dismissQuickChip()
            }
            return
        }
        if (rimePinyinController.hasCompositionWork() || englishComposingWord.isNotEmpty()) {
            panel.setLiveSuggestionChips(emptyList())
            panel.setClipboardSuggestion(null, {}, {})
            return
        }
        val suggestions = if (structuredClipboardEpoch == epoch && now < quickChipExpiresAtMs) structuredClipboard else emptyList()
        val chips = suggestions.flatMap { suggestion ->
            fun chip(label: String, value: String) = ImeTypingPanel.Candidate(label, {
                if (sessionEpoch == epoch && isInputViewShown && !isSensitiveField(currentInputEditorInfo) &&
                    !liveQuarantined && liveIme == null && !rimePinyinController.hasCompositionWork() && englishComposingWord.isEmpty() &&
                    android.os.SystemClock.elapsedRealtime() < quickChipExpiresAtMs && suggestion in structuredClipboard) {
                    val accepted = if (suggestion.kind == ImeStructuredClipboard.Kind.OTP) pasteCode(value)
                        else currentInputConnection?.commitText(value, 1) == true
                    if (accepted) { performSemanticHaptic(ImeFeedbackIntent.SELECTION); dismissQuickChip() }
                }
            })
            listOf(chip("填入 ${suggestion.preview}", suggestion.value)) +
                listOfNotNull(suggestion.redacted?.let { chip("脱敏填入", it) })
        }.take(3)
        panel.setLiveSuggestionChips(emptyList())
        if (chips.isNotEmpty()) {
            panel.setClipboardSuggestion(suggestions.first().preview, chips.first().select, ::dismissQuickChip)
            return
        }
        val payload = quickChipPayload
        val label = quickChipLabel
        if (quickChipIsUndoDelete && undoOffer != null && now >= quickChipExpiresAtMs) {
            // 15s deadline reached (timer normally fires first): withdraw and
            // revoke so a late tap cannot restore the deleted text.
            revokeUndoDeleteChip()
            panel.setClipboardSuggestion(null, {}, {})
            return
        }
        if (payload == null || label == null || now >= quickChipExpiresAtMs ||
            isSensitiveField(currentInputEditorInfo)
        ) {
            // Includes the undo chip: entering a sensitive field revokes the
            // offer itself (state cleared above by the sensitive branch),
            // never just hides the label while leaving it tappable.
            if (quickChipIsUndoDelete) revokeUndoDeleteChip()
            panel.setClipboardSuggestion(null, {}, {})
            return
        }
        val undo = undoOffer
        panel.setClipboardSuggestion(
            label,
            onPaste = {
                val connection = currentInputConnection
                // Reference identity first: a value-equal replacement created
                // in the same millisecond is a different offer, so this old
                // callback's text must never be committed (and it must not
                // clear the newer offer either).
                val clickable = quickChipIsUndoDelete && imeUndoOfferIsCurrent(undoOffer, undo) &&
                    imeUndoOfferClickable(
                        undo, sessionEpoch, android.os.SystemClock.elapsedRealtime(),
                        isSensitiveField(currentInputEditorInfo), isInputViewShown,
                        quickChipPayload != null,
                    )
                if (!clickable) {
                    // Expired, field switched (epoch changed) or sensitive field:
                    // never restore. Only withdraw our own chip; a superseded
                    // (incl. value-equal) offer must not clear a newer one.
                    if (imeUndoOfferIsCurrent(undoOffer, undo)) {
                        revokeUndoDeleteChip()
                        typingPanel?.setClipboardSuggestion(null, {}, {})
                    }
                    return@setClipboardSuggestion
                }
                if (connection != null && connection.commitText(payload, 1)) {
                    performKeyHaptic()
                    dismissQuickChip()
                }
            },
            // Identity-guarded dismiss: an old callback must not hide or
            // clear a newer (even value-equal) offer; only the still-current
            // instance withdraws itself.
            onDismiss = { dismissUndoQuickChip(undo) },
        )
    }

    /**
     * Sends a cursor-movement key. Left/right while clipboardSelectionMode
     * is on extend the selection directly via InputConnection.setSelection()
     * instead of a synthetic Shift+Arrow KeyEvent — many host apps (e.g.
     * WeCom) use a custom edit widget that never wires KeyEvent-driven
     * selection extension up to Android's built-in ArrowKeyMovementMethod,
     * so the Shift+Arrow approach silently did nothing there. setSelection()
     * talks to the same InputConnection API the rest of this IME already
     * relies on for text manipulation, so it works regardless of how the
     * host widget itself handles key events.
     */
    private fun sendClipboardCursorKey(code: Int) {
        val connection = currentInputConnection ?: return
        val isLeft = code == android.view.KeyEvent.KEYCODE_DPAD_LEFT
        val isRight = code == android.view.KeyEvent.KEYCODE_DPAD_RIGHT
        if (clipboardSelectionMode && (isLeft || isRight)) {
            val extracted = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0)
            val previous = if (clipboardSelectionAnchor >= 0 && clipboardSelectionActive >= 0) {
                ImeSelectionRange(clipboardSelectionAnchor, clipboardSelectionActive)
            } else null
            val range = ImeSelectionPolicy.extend(
                extracted?.text, extracted?.startOffset ?: -1,
                extracted?.selectionStart ?: -1, extracted?.selectionEnd ?: -1,
                previous, if (isRight) 1 else -1,
            )
            if (range != null && connection.setSelection(minOf(range.anchor, range.active), maxOf(range.anchor, range.active))) {
                clipboardSelectionAnchor = range.anchor
                clipboardSelectionActive = range.active
            } else {
                // Unknown/partial/changed editor data must not select from a guessed zero.
                clipboardSelectionAnchor = -1
                clipboardSelectionActive = -1
            }
            return
        }
        val now = android.os.SystemClock.uptimeMillis()
        connection.sendKeyEvent(android.view.KeyEvent(now, now, android.view.KeyEvent.ACTION_DOWN, code, 0))
        connection.sendKeyEvent(android.view.KeyEvent(now, now, android.view.KeyEvent.ACTION_UP, code, 0))
    }

    private var clipboardPanel: ImeClipboardPanel? = null
    private val clipboardPolish = ImeClipboardPolishGate()

    private fun buildClipboardView(): View = ImeClipboardPanel(
        this, keyboardPalette(), buildVoiceHeader(), englishUi,
        onPaste = ::pasteClipboardHistory,
        pastePhrase = { pastePanelText(it, record = false) },
        editPhrase = ::openPhraseDraft,
        onPolish = ::polishClipboardHistory,
        onFeedback = ::performKeyHaptic,
        polishBusy = { clipboardPolish.busy },
        cancelPolish = { if (clipboardPanel === it) clipboardPolish.cancel() },
    ).also {
        clipboardPanel = it
        renderClipboardPanel()
    }

    private fun clipboardActionCurrent(epoch: Long): Boolean =
        epoch == sessionEpoch && inputMode == InputMode.CLIPBOARD && isInputViewShown && !dictationEditingLocked() &&
            !isSensitiveField(currentInputEditorInfo) && !liveQuarantined

    private fun historyClipText(clip: android.content.ClipData): String? {
        val description = clip.description
        // Check the description on the same snapshot, not a racy second read.
        if (description.extras?.getBoolean("android.content.extra.IS_SENSITIVE", false) == true ||
            !description.hasMimeType("text/*") || clip.itemCount == 0) return null
        if (description.timestamp > 0 && description.timestamp == privateClipTimestamp) return null
        val text = clip.getItemAt(0).text?.toString() ?: return null
        return text.takeUnless { it.isBlank() || ImeStructuredClipboard.ephemeral(it) }
    }

    private fun importPanelClip(): Boolean {
        if (!clipboardActionCurrent(sessionEpoch) || currentInputConnection == null) return false
        val text = historyClipText(readHistoryClip() ?: return false) ?: return false
        if (OpenLessClipboardHistory.load(this).firstOrNull()?.text == text) return false
        OpenLessClipboardHistory.recordCopy(this, text)
        return true
    }

    private fun renderClipboardPanel() {
        val panel = clipboardPanel ?: return
        val epoch = sessionEpoch
        if (isSensitiveField(currentInputEditorInfo) || liveQuarantined) {
            panel.clearPrivateContent(epoch)
            return
        }
        panel.render(epoch, OpenLessClipboardHistory.load(this).map { it.text }.distinct())
        panel.setBlocked(dictationEditingLocked())
    }

    private fun clipboardWriteTarget(panel: ImeClipboardPanel): (() -> Boolean)? {
        val epoch = sessionEpoch
        if (!clipboardActionCurrent(epoch) || !liveHandoff()) return null
        val connection = currentInputConnection ?: return null
        fun snapshot(): ImeClipboardEditorSnapshot? {
            val extracted = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest().apply {
                flags = android.view.inputmethod.InputConnection.GET_TEXT_WITH_STYLES
            }, 0) ?: return null
            val value = extracted.text ?: return null
            if (extracted.startOffset != 0 || extracted.partialStartOffset >= 0 || extracted.partialEndOffset >= 0 ||
                extracted.selectionStart !in 0..value.length || extracted.selectionEnd !in 0..value.length) return null
            val spans = if (value is android.text.Spanned) android.text.SpannableString(value) else null
            return ImeClipboardEditorSnapshot(value.toString(), extracted.selectionStart, extracted.selectionEnd,
                spans?.let { android.view.inputmethod.BaseInputConnection.getComposingSpanStart(it) } ?: -1,
                spans?.let { android.view.inputmethod.BaseInputConnection.getComposingSpanEnd(it) } ?: -1,
                dangerousEditorRevision)
        }
        val original = runCatching { snapshot() }.getOrNull() ?: return null
        return {
            clipboardActionCurrent(epoch) && clipboardPanel === panel && currentInputConnection === connection &&
                runCatching { snapshot() }.getOrNull() == original
        }
    }

    private fun pasteClipboardHistory(text: String) = pastePanelText(text, record = true)

    private fun pastePanelText(text: String, record: Boolean) {
        if (!clipboardActionCurrent(sessionEpoch) || !liveHandoff()) return
        if (currentInputConnection?.commitText(text, 1) == true) {
            if (record && !ImeStructuredClipboard.ephemeral(text)) OpenLessClipboardHistory.recordCopy(this, text)
            renderClipboardPanel()
        } else {
            OpenLessNativeNotice.makeText(this, ui("输入连接已失效，未粘贴", "Editor unavailable; nothing pasted"), Toast.LENGTH_SHORT).show()
        }
    }

    private fun polishClipboardHistory(text: String, chooseStyle: Boolean, interactionCurrent: () -> Boolean) {
        val panel = clipboardPanel ?: return
        if (clipboardPolish.busy || !interactionCurrent() || !clipboardActionCurrent(sessionEpoch)) return
        fun notice(zh: String, en: String) =
            OpenLessNativeNotice.makeText(this, ui(zh, en), Toast.LENGTH_SHORT).show()
        if (text.toByteArray(Charsets.UTF_8).size > 4096) {
            notice("此条记录过长，无法润色", "This entry is too long to polish")
            return
        }
        if (!isBackendReady()) {
            ensureBackendReady()
            notice("润色服务正在准备，请稍后重试", "Polish service is preparing; please retry")
            return
        }
        val writeTarget = clipboardWriteTarget(panel) ?: run {
            notice("无法验证输入位置，未发送润色请求", "Cannot verify insertion point; nothing sent")
            return
        }
        fun valid() = interactionCurrent() && writeTarget()
        fun generate(styleId: String?) {
            if (!valid()) return
            val request = clipboardPolish.begin() ?: return
            val id = java.util.UUID.randomUUID().toString()
            notice("正在润色…", "Polishing…")
            java.util.concurrent.CompletableFuture.supplyAsync {
                fun control(action: String, args: org.json.JSONObject = org.json.JSONObject()): String? {
                    args.put("id", id).put("action", action)
                    val response = org.json.JSONObject(OpenLessNative.nativeInvoke("ime_clipboard_polish_control", args.toString()))
                    check(response.optBoolean("ok")) { "Clipboard polish $action failed" }
                    return if (response.isNull("value")) null else response.getString("value")
                }
                if (request.cancelled) return@supplyAsync null
                try {
                    control("start", org.json.JSONObject().put("text", text).put("styleId", styleId))
                    while (!request.awaitCancellation(100)) {
                        control("poll")?.let { return@supplyAsync it.takeIf(String::isNotBlank) }
                    }
                    null
                } finally {
                    runCatching { control("cancel") }
                }
            }.whenComplete { result, error -> handler.post {
                if (!clipboardPolish.finish(request) || !valid()) return@post
                if (error != null || result == null) {
                    notice("润色失败，原文已保留", "Polish failed; original kept")
                } else panel.showPreview(result) {
                    if (writeTarget()) pasteClipboardHistory(result)
                    else notice("输入位置已变化，未上屏", "Insertion point changed; nothing inserted")
                }
            } }
        }
        if (chooseStyle) ImeStylePicker.choose(panel, ::valid, ::generate) else generate(null)
    }

    /**
     * Toolbar "拍照输入" (task cam295): hosts [ImeCameraOcrOverlayView] as
     * the topmost child of the IME window — no separate Activity, so the
     * window never loses focus, the framework never unbinds the IME
     * session, and the final insert commits through the original ticket
     * while the live InputConnection is still bound (R71: "拍照直接上屏
     * 不行" was the Activity focus steal unbinding the session before the
     * Commit could land). The ticket below still guards cross-field /
     * sensitive / composing cases; it is created before the overlay so a
     * synchronous commit can never race ticket creation. The only
     * Activity ever opened is the translucent CAMERA permission prompt.
     */
    internal fun showCameraOcrOverlay() {
        if (dictationEditingLocked() || liveQuarantined || isSensitiveField(currentInputEditorInfo)) {
            OpenLessNativeNotice.makeText(this, ui("当前输入框不允许拍照输入", "Photo input is unavailable in this field"), Toast.LENGTH_SHORT).show()
            return
        }
        if (cameraOcrOverlayView != null || ImePhotoCapture.isLaunchInFlight()) return
        val host = surfaceHost ?: run {
            photoNotice("相机界面暂不可用，请重试", "Camera unavailable; please retry")
            return
        }
        // Remember which editor photo input was launched from. The ticket
        // carries the full editor identity plus a token of the launch
        // connection: a recycled field id in the same package must never
        // receive text selected for the old field (task 282 cross-field
        // guard). Never let a previous selection retry under the new ticket.
        pendingOcrCommit?.let { finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.RETRY) }
        val sequence = ++photoCaptureEpoch
        pendingOcrDispatchedUnknown = false
        photoCaptureTicket = ImePhotoCommitTicket(
            sequence = sequence,
            editor = ImePhotoEditorIdentity.of(currentInputEditorInfo),
            connectionToken = hostInputConnection(),
            composingAtLaunch = draftEdit != null || liveIme?.hasDraft() == true ||
                rimePinyinController.hasCompositionWork() || englishComposingWord.isNotEmpty(),
        )
        // Camera fix (a278cam): do NOT mark launch-in-flight before the
        // overlay is actually attached. The view constructor can throw
        // (CameraX/OCR warm-up) and previously left launchInFlight=true
        // forever, wedging every later camera tap. Mark after addView.
        val overlay = ImeCameraOcrOverlayView(
            context = this,
            palette = keyboardPalette(),
            englishUi = englishUi,
            onClose = {
                if (sequence == photoCaptureEpoch) tearDownCameraOverlayForEditorSwitch()
            },
            onCommit = { text, completion -> commitFromOverlay(text, sequence, completion) },
        )
        // Topmost child of the IME surface: added last, above the keyboard
        // and draft rows, covering the whole input window. MATCH_PARENT
        // height is its own scrim/card sizing, not layout clipping.
        try {
            host.addView(overlay, android.view.ViewGroup.LayoutParams(-1, -1))
        } catch (error: Throwable) {
            // Roll back sequence/ticket so the guard never wedges.
            photoCaptureTicket = null
            photoCaptureEpoch++
            photoNotice("相机界面暂不可用，请重试", "Camera unavailable; please retry")
            return
        }
        cameraOcrOverlayView = overlay
        ImePhotoCapture.launchInFlightMark()
        overlay.bringToFront()
        host.requestLayout()
    }

    /** The in-IME camera overlay currently hosted, if any (test seam). */
    internal fun cameraOcrOverlayForTest(): ImeCameraOcrOverlayView? = cameraOcrOverlayView

    private var cameraOcrOverlayView: ImeCameraOcrOverlayView? = null

    /**
     * Synchronous overlay commit entry: handles the (non-polished) Commit
     * through the same ticket/pending machinery as the old bus path, but
     * inline while the overlay is still attached and the session is live.
     * Returns false only when the ticket is already stale (sequence moved
     * on) so the overlay keeps its selection with nothing staged; every
     * other refusal completes RETRY/UNCONFIRMED through [completion] and
     * returns true (the attempt was accepted into pending state).
     */
    private fun commitFromOverlay(
        text: String,
        sequence: Long,
        completion: (ImePhotoCaptureBus.CommitResult) -> Unit,
    ): Boolean {
        if (sequence != photoCaptureEpoch || sequence != photoCaptureTicket?.sequence) {
            completion(ImePhotoCaptureBus.CommitResult.RETRY)
            return false
        }
        val trimmed = text.trim()
        if (trimmed.isEmpty()) {
            completion(ImePhotoCaptureBus.CommitResult.RETRY)
            return false
        }
        commitPhotoOcr(trimmed, completion)
        return true
    }

    /** Removes the overlay (if present) and releases its camera/OCR resources. */
    private fun removeCameraOcrOverlay() {
        val overlay = cameraOcrOverlayView ?: return
        cameraOcrOverlayView = null
        overlay.release()
        (overlay.parent as? android.view.ViewGroup)?.removeView(overlay)
        surfaceHost?.requestLayout()
    }

    private fun clearPhotoCaptureState() {
        removeCameraOcrOverlay()
        ImePhotoCapture.onOutcomeConsumed()
        ImePhotoCaptureBus.setListener(null)
        OpenLessPermissionBridge.setCameraPermissionListener(null)
    }

    private fun photoNotice(zh: String, en: String) {
        OpenLessNativeNotice.makeText(this, ui(zh, en), Toast.LENGTH_SHORT).show()
    }

    /** Monotonic launch counter + full ticket for the in-flight capture (282). */
    private var photoCaptureEpoch: Long = 0
    private var photoCaptureTicket: ImePhotoCommitTicket? = null
    /** True once this ticket's text was dispatched with an unknown outcome. */
    private var pendingOcrDispatchedUnknown: Boolean = false

    /** Live composition/draft activity that must not be interleaved with OCR text. */
    private fun photoLiveComposing(): Boolean =
        draftEdit != null || liveIme?.hasDraft() == true ||
            rimePinyinController.hasCompositionWork() || englishComposingWord.isNotEmpty()

    /**
     * OCR text awaiting a verified host editor connection. The capture card
     * stays open while bounded retries run, then receives an explicit result
     * and keeps the selection available when insertion cannot be confirmed.
     */
    private var pendingOcrCommit: String? = null
    private var pendingOcrCompletion: ((ImePhotoCaptureBus.CommitResult) -> Unit)? = null
    private var pendingOcrCommitRetries = 0
    private val pendingOcrCommitRetry = Runnable {
        if (pendingOcrCommit == null) return@Runnable
        if (flushPendingOcrCommit()) return@Runnable
        if (++pendingOcrCommitRetries >= OCR_COMMIT_MAX_RETRIES) {
            finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.RETRY)
            return@Runnable
        }
        schedulePendingOcrCommitRetry()
    }

    private fun commitPhotoOcr(text: String, completion: ((ImePhotoCaptureBus.CommitResult) -> Unit)?) {
        pendingOcrCommit?.let { finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.RETRY) }
        pendingOcrCommit = text
        pendingOcrCompletion = completion
        pendingOcrCommitRetries = 0
        if (tryCommitOcrNow(text)) {
            finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.INSERTED)
        } else if (pendingOcrDispatchedUnknown) {
            finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.UNCONFIRMED)
        } else if (!flushPendingOcrCommit()) {
            schedulePendingOcrCommitRetry()
        }
    }

    /**
     * Attempts a single commit through the original editor ticket. An
     * unconfirmed InputConnection call is never repeated because that could
     * duplicate text.
     */
    private fun tryCommitOcrNow(text: String): Boolean {
        val ticket = photoCaptureTicket ?: return false
        if (pendingOcrDispatchedUnknown) return false
        if (!liveHandoff()) return false
        val liveEditorInfo = currentInputEditorInfo ?: return false
        val connection = hostInputConnection() ?: return false
        val decision = ticket.decide(
            liveEditor = ImePhotoEditorIdentity.of(liveEditorInfo),
            liveConnectionToken = connection,
            liveSequence = photoCaptureEpoch,
            liveSensitive = isSensitiveField(liveEditorInfo),
            liveComposing = photoLiveComposing(),
            alreadyDispatchedUnknown = false,
        )
        if (decision != ImePhotoCommitDecision.COMMIT) return false
        val applied = runCatching { connection.commitText(text, 1) }
        return when {
            applied.getOrDefault(false) -> true
            else -> {
                pendingOcrDispatchedUnknown = true
                false
            }
        }
    }

    private fun schedulePendingOcrCommitRetry() {
        handler.removeCallbacks(pendingOcrCommitRetry)
        handler.postDelayed(pendingOcrCommitRetry, OCR_COMMIT_RETRY_MS)
    }

    private fun rebindPhotoTicketAfterCapture(info: EditorInfo? = currentInputEditorInfo) {
        val ticket = photoCaptureTicket ?: return
        val connection = hostInputConnection() ?: return
        ticket.rebindAfterCapture(info?.let { ImePhotoEditorIdentity.of(it) }, connection)
    }

    /** Returns true when a pending result has been inserted or returned for retry. */
    private fun flushPendingOcrCommit(info: EditorInfo? = null): Boolean {
        val text = pendingOcrCommit ?: return false
        val editor = info ?: currentInputEditorInfo
        val ticket = photoCaptureTicket
        if (ticket == null) {
            finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.RETRY)
            return true
        }
        val decision = ticket.decide(
            liveEditor = editor?.let { ImePhotoEditorIdentity.of(it) },
            liveConnectionToken = hostInputConnection(),
            liveSequence = photoCaptureEpoch,
            liveSensitive = editor != null && isSensitiveField(editor),
            liveComposing = photoLiveComposing(),
            alreadyDispatchedUnknown = pendingOcrDispatchedUnknown,
        )
        return when (decision) {
            ImePhotoCommitDecision.WAIT -> false
            ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD -> {
                finishPendingOcrCommit(
                    if (pendingOcrDispatchedUnknown) ImePhotoCaptureBus.CommitResult.UNCONFIRMED
                    else ImePhotoCaptureBus.CommitResult.RETRY,
                )
                true
            }
            ImePhotoCommitDecision.COMMIT -> {
                if (tryCommitOcrNow(text)) {
                    finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.INSERTED)
                    true
                } else if (pendingOcrDispatchedUnknown) {
                    finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.UNCONFIRMED)
                    true
                } else false
            }
        }
    }

    private fun finishPendingOcrCommit(result: ImePhotoCaptureBus.CommitResult) {
        val completion = pendingOcrCompletion
        clearPendingOcrCommit()
        if (result == ImePhotoCaptureBus.CommitResult.UNCONFIRMED) pendingOcrDispatchedUnknown = true
        if (result == ImePhotoCaptureBus.CommitResult.INSERTED) clearPhotoCaptureState()
        completion?.invoke(result)
    }

    private fun clearPendingOcrCommit() {
        pendingOcrCommit = null
        pendingOcrCompletion = null
        pendingOcrCommitRetries = 0
        handler.removeCallbacks(pendingOcrCommitRetry)
    }

    private fun handlePhotoCaptureOutcome(outcome: ImePhotoCaptureBus.Outcome, sequence: Long) {
        if (sequence == photoCaptureEpoch && outcome !is ImePhotoCaptureBus.Outcome.Commit) {
            clearPhotoCaptureState()
        }
        fun deliver(text: String, completion: ((ImePhotoCaptureBus.CommitResult) -> Unit)? = null) {
            if (sequence == photoCaptureEpoch && sequence == photoCaptureTicket?.sequence) {
                commitPhotoOcr(text, completion)
            } else {
                completion?.invoke(ImePhotoCaptureBus.CommitResult.RETRY)
            }
        }
        when (outcome) {
            is ImePhotoCaptureBus.Outcome.Commit -> {
                val text = outcome.text.trim()
                if (text.isEmpty()) {
                    outcome.completion?.invoke(ImePhotoCaptureBus.CommitResult.RETRY)
                    return
                }
                if (!outcome.polished || sequence != photoCaptureEpoch) {
                    deliver(text, outcome.completion)
                    return
                }
                photoNotice("正在润色…", "Polishing…")
                polishOcrText(text) { outcomeResult ->
                    handler.post {
                        when (outcomeResult) {
                            is ImeOcrPolishOutcome.Success ->
                                deliver(outcomeResult.text.trim().ifEmpty { text }, outcome.completion)
                            is ImeOcrPolishOutcome.Failed -> {
                                if (sequence == photoCaptureEpoch) {
                                    photoNotice(ImeOcrPolish.failureMessage(outcomeResult.reason, englishUi), "Polish failed")
                                }
                                deliver(text, outcome.completion)
                            }
                        }
                    }
                }
            }
            is ImePhotoCaptureBus.Outcome.Recognized -> {
                val text = ImeOcrSelection(outcome.blocks).text()
                if (text.isNotBlank()) deliver(text)
            }
            ImePhotoCaptureBus.Outcome.Cancelled -> {
                if (sequence == photoCaptureEpoch) {
                    if (pendingOcrCommit != null) finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.RETRY)
                    photoCaptureTicket = null
                    photoCaptureEpoch++
                }
            }
            is ImePhotoCaptureBus.Outcome.Failed -> Unit
        }
    }

    /**
     * Camera fix (a278cam): forced teardown for a provably switched
     * editor. Unlike [dismissCameraOcr] (window-hide, keeps overlay for
     * retry), this always releases the overlay/camera and clears the
     * per-field pending commit so preview/OCR for field A can never
     * linger into field B. Callers gate it on a real target change.
     */
    private fun tearDownCameraOverlayForEditorSwitch() {
        pendingOcrCommit?.let { finishPendingOcrCommit(ImePhotoCaptureBus.CommitResult.RETRY) }
        clearPhotoCaptureState()
        photoCaptureTicket = null
        photoCaptureEpoch++
    }

    private fun dismissCameraOcr() {
        // While the in-IME overlay is up, losing the input view must not
        // tear it down under a pending selection (the overlay lives inside
        // this window; the framework keeps the session bound). Only remove
        // it once no capture is in flight.
        if (cameraOcrOverlayView != null || ImePhotoCapture.isLaunchInFlight()) {
            // Cancel path is driven by the overlay itself (close button);
            // a bare window hide keeps the overlay attached for retry.
            return
        }
        clearPhotoCaptureState()
    }

    /** "润色后上屏" reuses the local polish pipeline; no new network surface. */
    private fun polishOcrText(text: String, done: (ImeOcrPolishOutcome) -> Unit) {
        if (text.toByteArray(Charsets.UTF_8).size > 4096) { done(ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.TEXT_TOO_LONG)); return }
        if (!isBackendReady()) {
            ensureBackendReady()
            done(ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.NOT_CONFIGURED))
            return
        }
        if (!ImeOcrPolish.isNetworkAvailable(this)) {
            done(ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.NETWORK_UNAVAILABLE))
            return
        }
        val epoch = sessionEpoch
        val future = java.util.concurrent.CompletableFuture.supplyAsync<ImeOcrPolishOutcome> {
            val id = java.util.UUID.randomUUID().toString()
            fun control(action: String, args: org.json.JSONObject = org.json.JSONObject()): String? {
                args.put("id", id).put("action", action)
                val response = org.json.JSONObject(OpenLessNative.nativeInvoke("ime_clipboard_polish_control", args.toString()))
                if (!response.optBoolean("ok")) {
                    throw IllegalStateException(ImeOcrPolish.classifyNativeError(response.optString("error")).name)
                }
                return if (response.isNull("value")) null else response.getString("value")
            }
            try {
                control("start", org.json.JSONObject().put("text", text))
                var polished: String? = null
                // Timeout + epoch guard (Audit-3 P0): the old loop spun
                // forever when the native poll kept returning blank (model
                // stalled, session replaced, or start() silently no-oped),
                // pinning a common-pool thread and never invoking `done`,
                // so the overlay's polish button stayed "润色中…" forever.
                // The deadline bounds the wait; the epoch check lets a new
                // IME session abandon the stale request.
                val deadline = System.nanoTime() + OCR_POLISH_TIMEOUT_MS * 1_000_000L
                while (polished == null) {
                    if (epoch != sessionEpoch || Thread.currentThread().isInterrupted) break
                    if (System.nanoTime() >= deadline) {
                        android.util.Log.w("OpenLessIme", "OCR polish timed out")
                        break
                    }
                    val polled = control("poll")
                    if (polled.isNullOrBlank()) Thread.sleep(OCR_POLISH_POLL_MS) else polished = polled
                }
                val cleaned = polished?.trim()?.takeIf(String::isNotBlank)
                if (cleaned == null) ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.NO_RESULT)
                else ImeOcrPolishOutcome.Success(cleaned)
            } catch (error: Exception) {
                android.util.Log.w("OpenLessIme", "OCR polish failed: ${ImeOcrPolish.reasonFor(error).name}")
                ImeOcrPolishOutcome.Failed(ImeOcrPolish.reasonFor(error))
            } finally {
                runCatching { control("cancel") }
            }
        }
        // Exactly-once delivery: the watchdog and the normal completion
        // must not both invoke `done` (the overlay would insert twice /
        // toggle busy twice). The first caller wins; the loser is dropped.
        val delivered = java.util.concurrent.atomic.AtomicBoolean(false)
        fun deliverOnce(value: ImeOcrPolishOutcome) {
            // Never swallow the callback on epoch change: the capture-card
            // return restarts input (onStartInput bumps sessionEpoch), which
            // would strand the card in its busy state forever if `done`
            // were dropped. Deliver the (possibly stale/failed) result once;
            // the caller's ticket/sequence check still gates the actual
            // insertion, so focus/session validation is not bypassed.
            if (delivered.compareAndSet(false, true)) done(value)
        }
        // Belt-and-braces: even if the worker wedges inside nativeInvoke,
        // the UI callback fires once (guarded by epoch) instead of never.
        // The watchdog only delivers when the future really has not finished;
        // the normal completion path removes it and wins the atomic race.
        val watchdog = Runnable {
            if (!future.isDone) {
                future.cancel(true)
                deliverOnce(ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.REQUEST_FAILED))
            }
        }
        handler.postDelayed(watchdog, OCR_POLISH_TIMEOUT_MS + 1_000L)
        future.whenComplete { result, error -> handler.post {
            handler.removeCallbacks(watchdog)
            deliverOnce(when {
                error == null && result != null -> result
                error != null -> ImeOcrPolishOutcome.Failed(ImeOcrPolish.reasonFor(error))
                else -> ImeOcrPolishOutcome.Failed(ImeOcrPolishFailure.NO_RESULT)
            })
        } }
    }

    private fun keyRepeatIntervalMs(): Long {
        return getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
            .getLong("key_haptic_repeat_interval_ms", 60L)
            .coerceIn(30L, 200L)
    }

    private fun performKeyHaptic() = performSemanticHaptic(ImeFeedbackIntent.TAP)

    // Sound/vibration services can block on binder. Keep at most one pending
    // pulse; playing a backlog after a slow vendor service feels like ghost taps.
    private val keyFeedbackWorker = java.util.concurrent.ThreadPoolExecutor(
        1, 1, 0L, java.util.concurrent.TimeUnit.MILLISECONDS,
        java.util.concurrent.ArrayBlockingQueue(1),
        { task -> Thread(task, "OpenLessImeFeedback").apply { isDaemon = true } },
        java.util.concurrent.ThreadPoolExecutor.DiscardOldestPolicy(),
    )
    @Volatile private var lastFeedbackAt = -100L
    private fun performSemanticHaptic(intent: ImeFeedbackIntent) {
        if (!isInputViewShown) return
        val now = android.os.SystemClock.uptimeMillis()
        if (now - lastFeedbackAt < 25L) return
        lastFeedbackAt = now
        keyFeedbackWorker.execute {
            if (now != lastFeedbackAt || android.os.SystemClock.uptimeMillis() - now > 65L) return@execute
            playKeyFeedback(intent)
        }
    }

    private fun playKeyFeedback(intent: ImeFeedbackIntent) {
        val preferences = getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
        if(preferences.getBoolean("ime_key_sound",false)) runCatching {
            (getSystemService(Context.AUDIO_SERVICE) as android.media.AudioManager).playSoundEffect(android.media.AudioManager.FX_KEY_CLICK)
        }
        if (!preferences.getBoolean("key_haptic_enabled", true)) return
        val pulse = ImeFeedbackRecipe.pulse(intent, preferences.getLong("key_haptic_duration_ms", 12L), preferences.getInt("key_haptic_amplitude", 55))
        val durationMs = pulse.duration
        val amplitude = pulse.amplitude
        runCatching {
            val vibrator = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                (getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as VibratorManager).defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val effect = if (intent == ImeFeedbackIntent.LOCK || intent == ImeFeedbackIntent.DANGER)
                    VibrationEffect.createWaveform(longArrayOf(0, durationMs, 25, (durationMs / 2).coerceAtLeast(1)), intArrayOf(0, amplitude, 0, amplitude), -1)
                else VibrationEffect.createOneShot(durationMs, amplitude)
                vibrator.vibrate(effect)
            } else {
                @Suppress("DEPRECATION")
                vibrator.vibrate(durationMs)
            }
        }.onFailure { error ->
            android.util.Log.w("OpenLessImeService", "key haptic failed durationMs=$durationMs amplitude=$amplitude", error)
        }
    }

    // A single owned waveform replaces a delayed callback: hiding cannot schedule a second vibration.
    private fun performDoubleKeyHaptic() {
        performSemanticHaptic(ImeFeedbackIntent.LOCK)
    }

    /** Shift updates presentation in place; it never replaces the IME window. */
    private fun applyShiftState() {
        if (inputMode == InputMode.ENGLISH) renderTypingKeyboard()
    }

    private fun commitEnglishChar(char: String) = commitEnglishChar(char, false)

    private fun commitEnglishChar(char: String, literalDecimal: Boolean) {
        if (char.isEmpty() || liveQuarantined) return
        liveIme?.let { it.input(char, literalDecimal); consumeShiftOnce(); return }
        if (latinInputMode == LatinInputMode.PINYIN && !ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) {
            if (char.length == 1 && char[0].isLetter()) {
                // Feed letter to Rime composition; preserve uppercase when Shift/CapsLock is on
                // so mixed English tokens (e.g. AI, DNA) work natively in rime_ice.
                rimePinyinController.appendLetter(char[0]) { renderPinyinCandidates(it) }
                consumeShiftOnce()
                return
            }
            val mapped = if (literalDecimal) char else smartPinyinPunctuation(char)
            rimePinyinController.insertLiteral(mapped) { renderPinyinCandidates(it) }
            return
        }
        val connection = currentInputConnection ?: return
        val replaceAutoSpace = !literalDecimal && englishAutoSpace != null && englishAutoSpace == englishEditAnchor(connection) &&
            EnglishAutoText.swallowsAutoSpace(char) && connection.getTextBeforeCursor(1, 0)?.toString() == " "
        clearEnglishAutoText()
        if (replaceAutoSpace) {
            if (!connection.deleteSurroundingText(1, 0) || !connection.commitText("$char ", 1)) return
            englishAutoSpace = englishEditAnchor(connection)
            finalizeEnglishComposingWord()
            consumeShiftOnce()
            return
        }
        if (!connection.commitText(char, 1)) return
        if (personalizedLearningAllowed() && char.length == 1 && char[0].isLetter()) {
            englishComposingWord.append(char.lowercase())
            updateEnglishCandidates()
        } else {
            // Digits/punctuation end whatever word was being tracked, same
            // as space/return already do — "it's" typed via the symbols
            // page still finalizes cleanly, just with no candidate query
            // benefit for that particular boundary.
            finalizeEnglishComposingWord()
        }
        consumeShiftOnce()
    }

    /** A one-shot capital (the user's or updateAutoShift()'s) is spent by the character just typed. */
    private fun consumeShiftOnce() {
        if (shiftState != ShiftState.SHIFT_ONCE) return
        shiftState = ShiftState.OFF
        autoShift = false
        applyShiftState()
    }

    /** Ends the current word: records it for user-frequency learning (if long enough to be a real word) and clears the tracking buffer. */
    private fun finalizeEnglishComposingWord() {
        if (englishComposingWord.isNotEmpty()) {
            val word = englishComposingWord.toString()
            if (personalizedLearningAllowed() && englishSuggestionsEnabled() && word.length >= 2) {
                englishCandidateProvider.recordCommit(word)
            }
            englishComposingWord.clear()
        }
        updateEnglishCandidates()
    }

    private fun englishSuggestionsEnabled(): Boolean =
        getSharedPreferences("openless_ime_ui", MODE_PRIVATE).getBoolean("english_suggestions_enabled", true)

    private fun invalidateEnglishCandidates() {
        englishWordAnchor=null
        englishCandidateQueryEpoch++
        if (englishCandidateProviderLazy.isInitialized()) englishCandidateProvider.cancelPendingQuery()
    }

    /**
     * Re-queries EnglishCandidateProvider for the current englishComposingWord
     * prefix (or clears the bar if suggestions are off / nothing is being
     * typed) — called after every letter, backspace, and word boundary.
     * englishCandidateQueryEpoch discards a stale async result that comes
     * back after a faster subsequent keystroke already moved the prefix on.
     */
    private data class EnglishWordAnchor(val editor:EnglishEditAnchor,val epoch:Long,val document:String,val typed:String)
    private var englishWordAnchor:EnglishWordAnchor?=null
    private fun currentEnglishWordAnchor(typed:String):EnglishWordAnchor? {
        if(typed.isEmpty())return null
        val connection=currentInputConnection ?: return null
        val extracted=connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest(),0) ?: return null
        if(extracted.partialStartOffset>=0 || extracted.startOffset!=0 || extracted.selectionStart!=extracted.selectionEnd)return null
        val doc=extracted.text?.toString() ?: return null
        val end=extracted.selectionEnd
        if(end !in typed.length..doc.length || !doc.substring(end-typed.length,end).equals(typed,ignoreCase=true))return null
        return EnglishWordAnchor(EnglishEditAnchor(connection,end),sessionEpoch,doc,typed)
    }
    private fun updateEnglishCandidates() {
        val epoch = ++englishCandidateQueryEpoch
        val prefix = englishComposingWord.toString()
        englishWordAnchor=currentEnglishWordAnchor(prefix)
        if (typingPanel == null || englishWordAnchor==null || prefix.isEmpty() || !personalizedLearningAllowed() || !englishSuggestionsEnabled()) {
            if (englishCandidateProviderLazy.isInitialized()) englishCandidateProvider.cancelPendingQuery()
            if (typingPanel != null) renderEnglishCandidates(emptyList())
            return
        }
        englishCandidateProvider.queryTopN(prefix, ENGLISH_CANDIDATE_QUERY_LIMIT) { results ->
            if (epoch == englishCandidateQueryEpoch && englishWordAnchor==currentEnglishWordAnchor(prefix)) renderEnglishCandidates(results)
        }
    }

    private fun renderEnglishCandidates(words: List<String>) {
        val anchor=englishWordAnchor
        populateLatinCandidateRow(
            words.map { word -> LatinCandidate(word, longPress = { forgetEnglishCandidate(word) }) {
                if(anchor!=null && anchor==englishWordAnchor)selectEnglishCandidate(word)
            } },
        )
    }

    /**
     * Tapping a candidate replaces the just-typed prefix with the full word
     * plus a trailing space. The connection, target epoch, exact word range and
     * full extracted document must still match the query's anchor. A stale
     * candidate is invalidated without deleting or appending anything.
     */
    private fun selectEnglishCandidate(word: String) {
        if (liveIme != null || liveQuarantined) return
        if (!personalizedLearningAllowed()) return
        val connection = currentInputConnection ?: return
        val typed = englishComposingWord.toString()
        val anchor=englishWordAnchor
        if(anchor==null || anchor!=currentEnglishWordAnchor(typed)) {
            englishWordAnchor=null;englishComposingWord.clear();invalidateEnglishCandidates();renderEnglishCandidates(emptyList());return
        }
        if(!connection.deleteSurroundingText(typed.length,0))return
        val original=anchor.document.substring(anchor.editor.offset-typed.length,anchor.editor.offset)
        val candidate = EnglishAutoText.candidateText(word, original, shiftState == ShiftState.CAPS_LOCK)
        clearEnglishAutoText()
        if (!connection.commitText("$candidate ", 1)) return
        englishAutoSpace = englishEditAnchor(connection)
        englishCandidateProvider.recordCommit(word)
        englishComposingWord.clear()
        updateEnglishCandidates()
        performKeyHaptic()
    }

    /**
     * Long-press on an English candidate — only does anything for a word
     * the user's own typing taught this keyboard (see
     * EnglishCandidateProvider.isCustomWord()); the bundled base dictionary
     * isn't user-removable, so a long-press on one of those is a no-op
     * (silent, not an error toast — a base-dictionary word appearing in the
     * candidate row is completely ordinary, not something to explain away).
     */
    private fun forgetEnglishCandidate(word: String) {
        if (!englishCandidateProvider.isCustomWord(word)) return
        englishCandidateProvider.forgetCustomWord(word)
        performKeyHaptic()
        OpenLessNativeNotice.makeText(this, ui("已移除“$word”", "Removed \"$word\""), Toast.LENGTH_SHORT).show()
        updateEnglishCandidates()
    }

    /**
     * Renders RimePinyinController's own candidate callback into the same
     * candidateItemView()/englishCandidateRow the English candidates use
     * (plan 5.3's Option B — see docs/pinyin-lite/phase-0-audit.md section
     * 4) — a non-clickable encoding label ("guo") is prepended when there's
     * a non-empty encoding, per phase-0 audit section 5, adding no new row
     * or container so the fixed 300dp panel height is never touched.
     */
    private fun smartPinyinPunctuation(char: String): String {
        if (char.length != 1) return char
        val ch = char[0]
        val afterDigit = rimePinyinController.isEmpty() &&
            currentInputConnection?.getTextBeforeCursor(1, 0)?.lastOrNull()?.isDigit() == true
        return when (ch) {
            ',' -> "，"
            '.' -> if (afterDigit) "." else "。"
            '。' -> if (afterDigit) "." else "。"
            ':' -> if (afterDigit) ":" else "："
            '?' -> "？"
            '!' -> "！"
            ';' -> "；"
            '(' -> "（"
            ')' -> "）"
            else -> char
        }
    }

    private fun renderPinyinCandidates(candidates: List<String>) {
        if (localChineseMode() != null) return
        if (liveIme != null || liveQuarantined) return
        ImeFrameTrace.mark("OL.ime.engine")
        // Raw spelling stays in the keyboard; only confirmed output is committed.
        val preedit = rimePinyinController.currentEncoding().takeIf { it.isNotEmpty() }
        val epoch = sessionEpoch
        val model = rimePinyinController
        val composition = model.compositionIdentity()
        displayMailbox.offer display@{
            if (epoch != sessionEpoch || liveIme != null || liveQuarantined || model.compositionIdentity() != composition) return@display
            val panel = typingPanel ?: return@display
            val hint = model.statusHint()
            val allowForget = personalizedLearningAllowed() && preedit != null
            val occurrences = HashMap<String, Int>()
            // Diagnostics stay off for extension/tool drafts and non-learning fields.
            val traceAllowed = temporaryFeature == null
            fun active() = epoch == sessionEpoch && inputMode == InputMode.ENGLISH && latinInputMode == LatinInputMode.PINYIN && liveIme == null && !liveQuarantined
            val items = if (model.outcomeUnknown()) {
                val discard = model.discardAction(::renderPinyinCandidates)
                listOf(ImeTypingPanel.Candidate("已核对正文，放弃待确认输入", select = { if (active()) discard() }))
            } else candidates.mapIndexed { index, char ->
                val occurrence = occurrences[char] ?: 0
                occurrences[char] = occurrence + 1
                val identity = model.candidateIdentity(char, occurrence)
                val select = model.candidateSelection(char, ::renderPinyinCandidates, identity)
                val forget = if (allowForget && identity.source == "rime-local") pinyinCandidateDeletion(char, identity) else null
                ImeTypingPanel.Candidate(outputScript(char),
                    select = {
                        if (active() && !ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) {
                            if (traceAllowed) ImeDebugTrace.candidatePick(index, identity.source, candidates.size)
                            select()
                        }
                    },
                    forget = forget?.let { { if (active()) it() } }, identity = identity)
            }
            val nextPage = model.nextPageLoader(::renderPinyinCandidates)
            panel.setCandidatePagination(nextPage, composition)
            panel.setDraftCursor(model.currentCursor(), resubmit = false)
            panel.submitCandidates(items, preedit, hint, if (hint == null) composition else null,
                displayFrame = true, formatted = model.currentPreedit())
            if (traceAllowed && preedit != null && !model.outcomeUnknown()) {
                ImeDebugTrace.pinyinSegment(preedit, model.currentPreedit())
                ImeDebugTrace.pinyinMenu(preedit, items.map { it.label }, hasNext = nextPage != null,
                    sources = items.map { it.identity.source })
            }
            if (ImeSystemCode.peek() != null || clipOffer != null || calculation != null) renderClipboardQuickChip()
        }
    }

    private fun pinyinCandidateDeletion(word: String, identity: ImeCandidateIdentity): () -> Unit {
        val forget = rimePinyinController.candidateDeletion(identity, ::renderPinyinCandidates) { deleted ->
            if (deleted) {
                performKeyHaptic()
                OpenLessNativeNotice.makeText(this, ui("已删除「$word」", "Removed \"$word\""), Toast.LENGTH_SHORT).show()
            }
        }
        return { if (personalizedLearningAllowed()) forget() }
    }

    /**
     * Backspace, everywhere it's wired up in this service. deleteSurroundingText()
     * alone only ever removes characters relative to the cursor position — it does
     * not reliably consume an active selection (behavior varies by target app), so
     * when there's a real OS-level selection this commits an empty string instead,
     * which every InputConnection implementation replaces the selection with.
     */
    internal fun deleteBackward() {
        if (liveQuarantined) return
        liveIme?.let { it.backspace(); return }
        val connection = currentInputConnection ?: return
        if (draftEdit != null) {
            // Our local transaction/dictation editor has no app-owned spans.
            if (!connection.getSelectedText(0).isNullOrEmpty()) connection.commitText("", 1)
            else if (!connection.deleteSurroundingTextInCodePoints(1, 0)) ImeOrdinaryBackspace.send(connection)
        } else ImeOrdinaryBackspace.send(connection)
    }

    internal fun sendEnterKey() {
        if (!liveHandoff()) return
        clearEnglishAutoText()
        if (inputMode == InputMode.ENGLISH && latinInputMode == LatinInputMode.PINYIN &&
            !ImeLearningPolicy.isPassword(currentInputEditorInfo?.inputType ?: 0)) {
            rimePinyinController.commitRawInput({ renderPinyinCandidates(it) }, { sendEditorEnterKey() })
            return
        }
        sendEditorEnterKey()
    }

    private fun sendEditorEnterKey() {
        val connection = currentInputConnection ?: return
        val options = currentInputEditorInfo?.imeOptions ?: 0
        val action = options and EditorInfo.IME_MASK_ACTION
        if (draftEdit == null && options and EditorInfo.IME_FLAG_NO_ENTER_ACTION == 0 &&
            action != EditorInfo.IME_ACTION_NONE && action != EditorInfo.IME_ACTION_UNSPECIFIED &&
            connection.performEditorAction(action)) return
        connection.sendKeyEvent(android.view.KeyEvent(
            android.view.KeyEvent.ACTION_DOWN,
            android.view.KeyEvent.KEYCODE_ENTER,
        ))
        connection.sendKeyEvent(android.view.KeyEvent(
            android.view.KeyEvent.ACTION_UP,
            android.view.KeyEvent.KEYCODE_ENTER,
        ))
    }

    override fun onStartInput(attribute: EditorInfo?, restarting: Boolean) {
        resetHardwarePresses()
        if (!restarting || !hardwareEnabled || isSensitiveField(attribute)) physicalInput = false
        clipOffer = null
        calculation = null
        dismissQuickChip()
        closeHardwareAccessory()
        val previous=currentInputEditorInfo
        val sameTarget=restarting && attribute!=null && previous!=null &&
            attribute.packageName==previous.packageName && attribute.fieldId==previous.fieldId &&
            attribute.inputType==previous.inputType && !isSensitiveField(attribute)
        // A renderer/configuration restart is not a new writer target. Preserve only
        // with the original port's exact connection lease AND unchanged verified state.
        val actor=liveIme
        val port=liveImePort
        val oldState=port?.last?.state?.toString()
        // The private tool document deliberately has no host snapshot. Reuse it
        // only on the same editor and the exact connection checked by Send.
        if (sameTarget && actor != null && !actor.blocked && (
            ((actor.editingToolDraft || temporaryFeature == "computer") && !liveQuarantined && toolLease?.invoke() == true &&
                attribute != null && ImeLearningPolicy.allowsLearning(attribute.inputType, attribute.imeOptions)) ||
            (port != null && !port.writing && oldState != null && oldState == port.readNow()?.state?.toString()))) {
            keyboardHeader?.cancelInteractions();typingPanel?.cancelInteractions()
            super.onStartInput(attribute,restarting)
            monitorHardwareCursor()
            // Rebind the framework-created connection after the capture card
            // returns, but only for the exact original editor identity.
            rebindPhotoTicketAfterCapture(attribute)
            flushPendingOcrCommit(attribute)
            refreshLanguage();actor.repaint();return
        }
        temporaryFeature=null
        // Camera fix (a278cam): a different editor (or no editor) is a
        // real target change. The previous fall-through kept the camera
        // overlay + launchInFlight guard alive across fields, so the
        // new field inherited field A's preview and the camera button
        // was wedged ("already in flight"). Tear down; the ticket gate
        // in flushPendingOcrCommit would have refused the insert
        // anyway, so no text is lost beyond the held selection, which
        // is completed as RETRY above.
        if (!changingPresentationConfiguration) tearDownCameraOverlayForEditorSwitch()
        stopLiveIme(); liveImeSerial++; liveQuarantined = false
        cancelImeSession()
        revokeProducerTarget()
        closeDraft()
        super.onStartInput(attribute, restarting)
        monitorHardwareCursor()
        keyboardHeader?.cancelInteractions()
        typingPanel?.closeTransientUi()
        clipboardPanel?.cancelInteractions()
        refreshLanguage()
        restoreInputMode()
        restoreScriptPreference()
        restoreLatinInputMode()
        strokeController.resetForNewInputSession()
        englishLayer = EnglishLayer.LETTERS
        // An automatic capital belonged to the old field's sentence start;
        // onStartInputView() works out the new field's.
        if (autoShift) shiftState = ShiftState.OFF
        autoShift = false
        clearEnglishAutoText()
        englishComposingWord.clear()
        invalidateEnglishCandidates()
        // A legacy pinyin draft cannot cross an editor restart or target change.
        rimePinyinController.setLearningAllowed(personalizedLearningAllowed())
        // Explicit field-type signal (inputType/imeOptions only, never text
        // or package): setHostScene clears prediction context on change.
        attribute?.let { rimePinyinController.setHostScene(RimeHostSceneClassifier.hostSceneFor(it.inputType, it.imeOptions)) }
        // Field restart with no attribute: drop any stale explicit scene.
        if (attribute == null) rimePinyinController.setHostScene(null)
        rimePinyinController.bindDelivery(::commitPinyinText)
        displayMailbox.cancel()
        clearLatinCandidatePresentation()
        if (ImeLearningPolicy.isPassword(attribute?.inputType ?: 0) ||
            ImeEditorFieldPolicy.prefersNumeric(attribute?.inputType ?: 0)) {
            // Field adaptation is temporary; do not overwrite the user's last page.
            inputMode = InputMode.ENGLISH
            latinInputMode = LatinInputMode.ENGLISH
            if (ImeEditorFieldPolicy.prefersNumeric(attribute?.inputType ?: 0)) englishLayer = EnglishLayer.NUMBERS
        }
        startRuntimeService()
        sessionEpoch++
        // The capture card can return focus to the host editor and the
        // framework may restart input here. A held photo selection retries
        // only against its original ticket and never requests a keyboard.
        rebindPhotoTicketAfterCapture(attribute)
        flushPendingOcrCommit(attribute)
        updateProducerTarget(attribute, newTarget = true)
        recording = false
        processing = false
        // A dictation result belongs to the editor it was typed into; carrying
        // it over to whatever field the user taps next risks an undo/edit
        // silently mangling unrelated text.
        lastDictationText = null
        dictationTextUndone = false
        if (isSensitiveField(attribute)) {
            updateStatus("敏感字段，已禁用听写")
        } else {
            setState("idle", "点击开始说话")
        }
    }

    /**
     * Each time the IME is pulled up again, close temporary panels and put the
     * main keyboard back, even if the previous session ended in clipboard or
     * stroke mode.
     */
    private var showResetHandled = false

    private fun resetToMainKeyboardOnShow() {
        showResetHandled = true
        typingPanel?.closeTransientUi()
        clipboardPanel?.cancelInteractions()
        if (inputMode == InputMode.ENGLISH) return
        inputMode = InputMode.ENGLISH
        englishLayer = EnglishLayer.LETTERS
        englishComposingWord.clear()
        invalidateEnglishCandidates()
        discardPinyinDraft()
        rimePinyinController.resetAssociationContext()
        strokeController.resetForModeSwitch()
        clipboardSelectionMode = false
        clipboardSelectionAnchor = -1
        clipboardSelectionActive = -1
        shiftState = ShiftState.OFF
        autoShift = false
        clearEnglishAutoText()
        updateAutoShift(refresh = false)
        if (keyboardSurface != null) refreshInputView()
    }

    override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
        super.onStartInputView(info, restarting)
        val traceEditor = info ?: currentInputEditorInfo
        ImeDebugTrace.hostField(traceEditor?.inputType ?: 0, traceEditor?.imeOptions ?: 0,
            traceEditor?.packageName,
            traceEditor?.let { ImeHostScene.classify(it.packageName, it.inputType, it.imeOptions) })
        // Rebind only after the original editor is restored. This preserves
        // the ticket across the Activity handoff without accepting a new field.
        rebindPhotoTicketAfterCapture(info)
        flushPendingOcrCommit(info)
        // A restart may follow the extension changing IME insets. A real hide or
        // target change has already revoked the lease and closed transient UI.
        val computerPanelVisible = typingPanel?.computerPanelShowing == true
        val sameVisibleTool = showResetHandled && !computerPanelVisible && typingPanel?.toolExtensionHeightPx?.let { it > 0 } == true &&
            liveIme?.blocked == false && !liveQuarantined && toolLease?.invoke() == true
        if (computerPanelVisible || sameVisibleTool || (restarting && (toolLease?.invoke() == true || typingPanel?.computerExtensionHeightPx?.let { it > 0 } == true))) {
            showResetHandled = true
        } else resetToMainKeyboardOnShow()
        handler.post { if (isInputViewShown) {
            if (ImeSystemCode.peek() != null) renderClipboardQuickChip() else refreshClipOffer()
        } }
        startLiveImeIfAllowed()
        if (!isSensitiveField(info)) captureClipboard(catchUp = true)
        producerViewActive = true
        updateProducerTarget(info)
        refreshInteractionPolicy()
        microphoneGranted = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        renderVoiceUi()
        // InputMethodService caches onCreateInputView()'s result across hide/
        // show. Keyboard settings write height/raise prefs while that cached
        // view is still the old footprint — rebuild when they diverge so the
        // next focus actually shows what the settings preview promised.
        // A channel may have been turned off in settings since the last show.
        if (isBackendReady()) refreshAsrRoute()
        val key = keyboardFootprintKey()
        val rebuild = appliedKeyboardFootprintKey != key
        updateAutoShift(refresh = false)
        if (rebuild) {
            // Only onCreateInputView may acknowledge a newly built footprint.
            // Updating this before refresh would incorrectly select the fast path.
            refreshInputView()
        } else if (inputMode == InputMode.ENGLISH && englishLayer == EnglishLayer.LETTERS) {
            applyShiftState()
            refreshLatinCandidateBar()
            renderClipboardQuickChip()
        } else if (inputMode == InputMode.ENGLISH) {
            // A cached alphabet page may now serve a numeric field with the
            // same privacy footprint (for example password -> phone number).
            renderTypingKeyboard()
            refreshLatinCandidateBar()
            renderClipboardQuickChip()
        } else if (inputMode == InputMode.CLIPBOARD) {
            renderClipboardPanel()
        } else if (inputMode == InputMode.STROKE) {
            strokeController.refreshPanel()
        }
    }

    private fun keyboardFootprintKey(): String =
        "${keyboardPanelHeightDp()}:${raiseHeightDp(this)}:$inputMode:$latinInputMode:${localChineseMode()}:${personalizedLearningAllowed()}:$isDarkTheme:$englishUi:draft=$draftToken:${draftEdit != null}:controls=${ImeSurfaceHost.candidate != null}"

    override fun onWindowHidden() {
        resetHardwarePresses()
        showResetHandled = false
        codePaste.cancel()
        clipOffer = null
        calculation = null
        dismissQuickChip()
        dangerousEditorRevision++
        displayMailbox.cancel()
        stopFrameMetrics()
        typingPanel?.closeTransientUi()
        typingPanel?.trimRenderCaches(severe = false)
        clipboardPanel?.cancelInteractions()
        super.onWindowHidden()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (level >= android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW) {
            typingPanel?.trimRenderCaches(severe = level >= android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL)
        }
    }

    override fun onFinishInputView(finishingInput: Boolean) {
        resetHardwarePresses()
        ImeDebugTrace.hostField(0, 0, null)
        showResetHandled = false
        if (!changingPresentationConfiguration) dismissCameraOcr()
        handler.removeCallbacks(mathProbe)
        codePaste.cancel()
        closeHardwareAccessory()
        lastFeedbackAt = -100L
        keyFeedbackWorker.queue.clear()
        dangerousEditorRevision++
        displayMailbox.cancel()
        if(changingPresentationConfiguration && !finishingInput) {
            keyboardHeader?.cancelInteractions();typingPanel?.cancelInteractions()
            super.onFinishInputView(finishingInput);return
        }
        stopLiveIme(); liveImeSerial++
        draftBar?.cancelInteractions()
        keyboardHeader?.cancelInteractions()
        typingPanel?.closeTransientUi()
        if (latinInputMode == LatinInputMode.PINYIN) discardPinyinDraft()
        clearEnglishAutoText()
        if (draftEdit != null && (recording || processing)) cancelDictation()
        closeDraft()
        clipboardPanel?.cancelInteractions()
        strokeController.cancelInteractions()
        if (nativeProducerBridge != null) {
            // A hidden native producer cannot retain a microphone owner.
            cancelImeSession()
            revokeProducerTarget()
        } else {
            // No native producer: still drop any unconfirmed composing preview so
            // hiding the keyboard never leaves partial voice text in the editor.
            discardStreamingPreview()
            closeSpeechDraft()
        }
        super.onFinishInputView(finishingInput)
    }

    private val hardwarePresses = PhysicalKeyboard.Presses()
    private fun resetHardwarePresses() {
        shiftTap.reset()
        hardwarePresses.cancel()
    }

    private fun handleHardwareTyping(keyCode: Int, event: android.view.KeyEvent): Boolean {
        // Never intercept host shortcuts, including modified Esc/arrow/number keys.
        if (!hardwareEnabled || event.isCtrlPressed || PhysicalKeyboard.otherModifier(event) || event.isCanceled ||
            isSensitiveField(currentInputEditorInfo) ||
            !isInputViewShown || currentInputConnection == null || recording || processing ||
            dictationEditingLocked() || liveQuarantined || pendingKeyboardChoice != null) return false
        if (keyCode == android.view.KeyEvent.KEYCODE_ESCAPE) {
            if (event.isShiftPressed) return false
            if (clipboardPanel?.dismissPreview() == true || typingPanel?.dismissHardwareLayer() == true) return true
            if (localChinese.composing || liveIme?.hasDraft() == true || rimePinyinController.hasCompositionWork()) {
                clearPinyinEncoding() // Composition only: never delete committed host text.
                return true
            }
            if (draftEdit != null) { discardDraft(); return true }
            requestHideSelf(0)
            return true
        }
        if (draftEdit != null) return currentInputConnection?.sendKeyEvent(event) == true
        if (inputMode != InputMode.ENGLISH) return false
        val composing = liveIme?.hasDraft() ?: (localChinese.composing || rimePinyinController.hasCompositionWork())
        if (composing && liveIme == null && rimePinyinController.outcomeUnknown()) return true
        if (composing && !event.isShiftPressed) {
            if (keyCode == android.view.KeyEvent.KEYCODE_ENTER || keyCode == android.view.KeyEvent.KEYCODE_NUMPAD_ENTER) {
                if (localChineseMode() != null) handleTypingAction(ImeKeyAction.Enter) else commitRawPinyinInput()
                return true
            }
            if (localChineseMode() != "pinyin9" && typingPanel?.handleHardwareCandidateKey(PhysicalKeyboard.candidateKey(keyCode)) == true) return true
        }
        // The keypad option is selection only, not a second numeric input layer.
        if (PhysicalKeyboard.numpadDigit(keyCode)) return false
        if (composing && keyCode in listOf(android.view.KeyEvent.KEYCODE_DPAD_LEFT, android.view.KeyEvent.KEYCODE_DPAD_RIGHT)) {
            val delta = if (keyCode == android.view.KeyEvent.KEYCODE_DPAD_LEFT) -1 else 1
            if (liveIme != null) typingPanel?.moveHardwarePreedit(delta)
            else rimePinyinController.moveCursor(delta, ::renderPinyinCandidates)
            return true
        }
        val action = when (keyCode) {
            android.view.KeyEvent.KEYCODE_DEL -> ImeKeyAction.Backspace
            android.view.KeyEvent.KEYCODE_SPACE -> ImeKeyAction.Space
            android.view.KeyEvent.KEYCODE_ENTER, android.view.KeyEvent.KEYCODE_NUMPAD_ENTER -> ImeKeyAction.Enter
            else -> event.unicodeChar.takeIf { it > 0 && !Character.isISOControl(it) && it and android.view.KeyCharacterMap.COMBINING_ACCENT == 0 }
                ?.let { ImeKeyAction.Text(String(Character.toChars(it))) }
        } ?: return false
        handleTypingAction(action)
        return true
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        // Android Back is also dispatched by the soft navigation bar. Keep that
        // existing contract separate from optional external keyboard routing.
        val other = PhysicalKeyboard.otherModifier(event) || event.isCanceled
        if (keyCode == KeyEvent.KEYCODE_BACK && !other && !event.isCtrlPressed) {
            when {
                typingPanel?.keyboardModePopupShowing == true -> typingPanel?.dismissKeyboardModePopup()
                typingPanel?.hardwareBar?.hasAccessory == true -> closeHardwareAccessory()
                draftEdit != null && isInputViewShown -> { event.startTracking(); return true }
                else -> return super.onKeyDown(keyCode, event)
            }
            return hardwarePresses.consume(event)
        }
        if (!PhysicalKeyboard.physical(event)) return super.onKeyDown(keyCode, event)
        val repeat = event.repeatCount > 0
        val owned = repeat && hardwarePresses.owns(event)
        if (!hardwareEnabled || other || currentInputConnection == null || isSensitiveField(currentInputEditorInfo)) {
            shiftTap.reset()
            return owned || super.onKeyDown(keyCode, event)
        }
        shiftTap.down(keyCode, !repeat && !event.isCtrlPressed &&
            ImeHardwarePreferences.active(hardwarePrefs, ImeHardwarePreferences.SHIFT) && canSwitchHardwareLanguage(), event.deviceId)
        if (KeyEvent.isModifierKey(keyCode)) return super.onKeyDown(keyCode, event)
        val draft = if (draftEdit != null && keyCode != KeyEvent.KEYCODE_ESCAPE) currentInputConnection else null
        if (repeat && !hardwarePresses.canRepeat(event, draft)) return owned || super.onKeyDown(keyCode, event)
        val shortcut = PhysicalKeyboard.shortcut(keyCode, event.isCtrlPressed, event.isShiftPressed, other,
            ImeHardwarePreferences.active(hardwarePrefs, ImeHardwarePreferences.VOICE))
        if (!repeat && shortcut != null) {
            when (shortcut) {
                PhysicalKeyboard.Shortcut.LANGUAGE -> {
                    if (!ImeHardwarePreferences.active(hardwarePrefs, ImeHardwarePreferences.CTRL_SPACE) || !canSwitchHardwareLanguage())
                        return super.onKeyDown(keyCode, event)
                    toggleLatinInputMode()
                }
                PhysicalKeyboard.Shortcut.VOICE -> {
                    if (!isInputViewShown) return super.onKeyDown(keyCode, event)
                    if (physicalInput) toggleHardwareVoice() else startToolbarDictation()
                }
            }
            return hardwarePresses.consume(event)
        }
        if (event.isCtrlPressed || keyCode == KeyEvent.KEYCODE_F4 || keyCode == KeyEvent.KEYCODE_VOICE_ASSIST ||
            (event.isShiftPressed && !event.isPrintingKey && draft == null) ||
            (PhysicalKeyboard.numpadDigit(keyCode) && (draft != null || !ImeHardwarePreferences.active(hardwarePrefs, ImeHardwarePreferences.NUMPAD))))
            return owned || super.onKeyDown(keyCode, event)
        if (keyCode == KeyEvent.KEYCODE_ESCAPE) {
            if (typingPanel?.keyboardModePopupShowing == true) {
                typingPanel?.dismissKeyboardModePopup()
                return hardwarePresses.consume(event)
            }
            if (typingPanel?.hardwareBar?.hasAccessory == true) {
                closeHardwareAccessory()
                return hardwarePresses.consume(event)
            }
        }
        if (draft == null && !PhysicalKeyboard.numpadDigit(keyCode) && (event.isPrintingKey ||
            keyCode == KeyEvent.KEYCODE_SPACE || keyCode == KeyEvent.KEYCODE_DEL ||
            keyCode == KeyEvent.KEYCODE_ENTER || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER)) restoreHardwareTyping()
        if (handleHardwareTyping(keyCode, event)) {
            val repeatable = draft != null || keyCode == KeyEvent.KEYCODE_DEL ||
                keyCode in KeyEvent.KEYCODE_DPAD_UP..KeyEvent.KEYCODE_DPAD_RIGHT ||
                keyCode in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z
            return hardwarePresses.consume(event, draft, repeatable)
        }
        return owned || super.onKeyDown(keyCode, event)
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        if (shiftTap.up(keyCode, event.isCanceled || event.isCtrlPressed || PhysicalKeyboard.otherModifier(event), event.deviceId) &&
            PhysicalKeyboard.physical(event) && ImeHardwarePreferences.active(hardwarePrefs, ImeHardwarePreferences.SHIFT) &&
            canSwitchHardwareLanguage()) toggleLatinInputMode()
        if (hardwarePresses.release(event)) return true
        if (keyCode == android.view.KeyEvent.KEYCODE_BACK && draftEdit != null && event.isTracking && !event.isCanceled) {
            discardDraft()
            return true
        }
        return super.onKeyUp(keyCode, event)
    }

    private fun canSwitchHardwareLanguage() = isInputViewShown && currentInputConnection != null &&
        inputMode == InputMode.ENGLISH && !recording && !processing && !dictationEditingLocked() &&
        !liveQuarantined && pendingKeyboardChoice == null && draftEdit == null && !isSensitiveField(currentInputEditorInfo)

    override fun onFinishInput() {
        handler.removeCallbacks(mathProbe)
        closeHardwareAccessory()
        hardwareCursor = null
        physicalInput = false
        resetHardwarePresses()
        clipOffer = null
        calculation = null
        dismissQuickChip()
        // Camera fix (a278cam): onFinishInput (not just onFinishInputView)
        // previously never touched camera state, so a finished session
        // could leave preview/OCR state for the next field. Tear down
        // unless this is only a presentation configuration change.
        if (!changingPresentationConfiguration) tearDownCameraOverlayForEditorSwitch()
        stopLiveIme(); liveImeSerial++
        keyboardHeader?.cancelInteractions()
        typingPanel?.closeTransientUi()
        clipboardPanel?.cancelInteractions()
        clearEnglishAutoText()
        if (draftEdit != null && (recording || processing)) cancelDictation()
        closeDraft()
        cancelImeSession()
        revokeProducerTarget()
        invalidateEnglishCandidates()
        englishComposingWord.clear()
        discardPinyinDraft()
        rimePinyinController.resetAssociationContext()
        strokeController.resetForNewInputSession()
        if (recording) {
            cancelImeSession()
        }
        recording = false
        processing = false
        lastDictationText = null
        dictationTextUndone = false
        invalidateSession("输入目标已失效")
        super.onFinishInput()
    }

    /**
     * Hides undo/redo/edit once none of the dictated span is still immediately
     * before the cursor — the host cleared the field, or backspace removed the
     * utterance. A shorter matching prefix keeps the controls (one backspace
     * must not hide them). The undo action itself still refuses to delete
     * unless the full utterance is exactly before the cursor.
     */
    private fun invalidateDictationResultIfTextChanged() {
        val text = lastDictationText ?: return
        if (dictationTextUndone) return
        val connection = currentInputConnection ?: return
        val beforeCursor = connection.getTextBeforeCursor(text.length, 0) ?: return
        if (DictationSpan.hasRemainingPrefix(beforeCursor, text)) return
        lastDictationText = null
        updateDictationResultControls()
    }

    override fun onUpdateExtractedText(token: Int, text: android.view.inputmethod.ExtractedText?) {
        super.onUpdateExtractedText(token,text)
        dangerousEditorRevision++
        speechPreedit?.let { p->if(!speechFinished){p.observeExtracted(token,text);if(!p.valid){speechNativeAllowed=false;speechDraft?.revoke()}} }
        if (liveImePort?.observeExtracted(token,text) == true) liveIme?.observeExternalChange()
    }

    override fun onUpdateSelection(
        oldSelStart: Int,
        oldSelEnd: Int,
        newSelStart: Int,
        newSelEnd: Int,
        candidatesStart: Int,
        candidatesEnd: Int,
    ) {
        super.onUpdateSelection(oldSelStart, oldSelEnd, newSelStart, newSelEnd, candidatesStart, candidatesEnd)
        // Host cursor notifications do not describe the extension's independent draft.
        if (liveIme?.editingToolDraft == true || temporaryFeature == "computer") { dangerousEditorRevision++; return }
        if (liveIme == null) scheduleCalculation(newSelStart > 0 && newSelStart == newSelEnd && candidatesStart < 0)
        dangerousEditorRevision++
        speechPreedit?.let { p->
            if(!speechFinished){p.observeSelection(newSelStart,newSelEnd,candidatesStart,candidatesEnd);if(!p.valid){speechNativeAllowed=false;speechDraft?.revoke()}}
        }
        liveImePort?.let { port ->
            if (port.observeSelection(newSelStart, newSelEnd, candidatesStart, candidatesEnd)) liveIme?.observeExternalChange()
            return
        }
        if (draftEdit == null) invalidateEnglishAutoTextSelection(newSelStart, newSelEnd)
        englishWordAnchor?.let { anchor ->
            if(newSelStart!=newSelEnd || newSelEnd!=anchor.editor.offset || anchor!=currentEnglishWordAnchor(anchor.typed)) {
                englishWordAnchor=null;englishComposingWord.clear();invalidateEnglishCandidates();renderEnglishCandidates(emptyList())
            }
        }
        // Selecting another span must not discard the user's pending undo/redo.
        if (newSelStart < 0 || newSelStart != newSelEnd) return
        invalidateDictationResultIfTextChanged()
        // A repeated (0,0) selection notification is not a host clear. The
        // stroke buffer lives in the keyboard and may be the only text yet.
        if (newSelStart == 0 && (oldSelStart > 0 || oldSelEnd > 0 || inputMode != InputMode.STROKE)) clearCandidatesIfFieldEmptied()
        updateAutoShift()
    }

    /**
     * The host cleared the whole field without restarting input — a chat
     * app's send button does exactly this. Associations (and an English word
     * being typed) refer to text that is gone, so they must not linger in the
     * candidate row; the stroke panel also drops a half-typed code and its
     * code row. A pinyin encoding still being composed is left alone.
     */
    private fun clearCandidatesIfFieldEmptied() {
        // Typing goes to the draft box while it is open; the host field being
        // empty says nothing about what the candidate row refers to.
        if (draftEdit != null) return
        val connection = currentInputConnection ?: return
        val before = connection.getTextBeforeCursor(1, 0) ?: return
        val after = connection.getTextAfterCursor(1, 0) ?: return
        if (before.isNotEmpty() || after.isNotEmpty()) return
        strokeController.clearAfterFieldEmptied()
        rimePinyinController.resetAssociationContext()
        if (inputMode != InputMode.ENGLISH) return
        if (latinInputMode == LatinInputMode.PINYIN) {
            if (rimePinyinController.isEmpty()) renderPinyinCandidates(emptyList())
        } else if (englishComposingWord.isNotEmpty()) {
            englishComposingWord.clear()
            updateEnglishCandidates()
        }
    }

    internal fun toggleDictation(initialCloud: Boolean = false, holdCapture: Boolean = false) {
        if (!recording && !liveHandoff(true)) return
        if (processing) return
        if (!recording && !processing) { discardStreamingPreview(); transcript.clear(); closeSpeechDraft() }
        if (recording && quickNoteArmed) {
            quickNoteDictation()
            return
        }
        if (recording) {
            recording = false
            processing = true
            setState("thinking", "正在思考")
            stopImeSession()
        } else {
            if (hasForeignVoiceActivity()) { renderVoiceUi(); return }
            if (nativeProducerBridge != null) {
                updateProducerTarget(currentInputEditorInfo)
                if (!producerBinding.canCapture()) {
                    Toast.makeText(this, ui("输入目标未就绪或受保护，禁止听写", "Input target unavailable or protected; dictation disabled"), Toast.LENGTH_SHORT).show()
                    return
                }
            }
        if (isSensitiveField(currentInputEditorInfo)) {
            Toast.makeText(this, ui("敏感字段，禁止听写", "Dictation disabled in this field"), Toast.LENGTH_SHORT).show()
            return
        }
        microphoneGranted = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        if (!microphoneGranted) {
            Toast.makeText(this, ui("请先授予麦克风权限", "Microphone permission required"), Toast.LENGTH_SHORT).show()
            return
        }
            if (!isBackendReady()) {
                if (!awaitingBackendReadyRecheck) {
                    backendRecheckStartedAtMs = android.os.SystemClock.elapsedRealtime()
                    android.util.Log.w("OpenLessImeService", "backend not ready at mic tap; starting recovery watch")
                    OpenLessProcessRestartStats(this, "mictap").recordStart()
                }
                setState("error", ui("服务尚未就绪", "Service not ready yet"))
                voiceLinkWarning?.text = ui("服务尚未就绪，点击重启应用", "Service not ready — tap to restart the app")
                voiceLinkWarning?.visibility = View.VISIBLE
                ensureBackendReady()
                scheduleBackendReadyRecheck()
                return
            }
            if (draftSubmitting) {
                // A new recording can write into the open draft while the
                // previous Cloud Notes request is still in flight. Its
                // completion must not disable or close this newer draft.
                draftSubmitting = false
                showDraftMessage(ui("新的听写已开始", "New dictation started"), isError = false)
            }
            recording = true
            processing = false
            typingVoiceRelease = ImeVoiceSlide.Target.NORMAL
            polishStyleId = null
            floatingRelease = null
            rawModeArmed = false
            quickNoteArmed = false
            cloudNoteArmed = false
            // The actual start of a new recording attempt — reset the
            // silence watch and fire the start haptic here, not in
            // onCapsuleStateChanged's "recording" branch: that branch only
            // acted when `recording` was still false at the time, but this
            // line already flips it true before the native "recording"
            // callback ever arrives, so both were structurally unreachable
            // on every normal tap-to-start (silently never firing).
            recordingStartedAtMs = android.os.SystemClock.elapsedRealtime()
            latestVoiceLevel = 0f
            maxObservedLevelThisSession = 0f
            voiceLinkWarning?.visibility = View.GONE
            performKeyHaptic()
            // A new utterance makes the previous result's undo/redo/edit
            // controls stale the moment recording starts, not just once the
            // new result replaces them — leaving them up mid-recording risked
            // an undo tap acting on the wrong utterance.
            lastDictationText = null
            setState("speaking", "录音中")
            imeRequestId = 0L
            imeSessionId = null
            cloudNoteArmed = initialCloud
            imeRequestId = nextImeRequest.incrementAndGet()
            activeImeOwner = ImeRequestOwner(sessionEpoch, imeRequestId)
            activeImeOwner?.let(imeFrameGate::begin)
            typingVoiceOwner = null
            imeStopRequested = false
            imeCaptureEnded = false
            externalRecording = false
            externalProcessing = false
            externalVoiceSessionId = null
            pendingImeStop = false
            val start:()->Unit = {
                if (!sendImeCommand("start", if(speechDraft==null)captureCursorContext() else null)) {
                    recording = false;processing = false
                    imeFrameGate.finish(activeImeOwner);activeImeOwner = null
                    closeSpeechDraft()
                }
                updateStatus(currentMessage)
            }
            if(holdCapture || !beginSpeechDraft(start))start()
        }
    }

    private fun cancelDictation() {
        typingVoiceRelease = ImeVoiceSlide.Target.NORMAL
        polishStyleId = null
        recording = false
        processing = false
        rawModeArmed = false
        quickNoteArmed = false
        cloudNoteArmed = false
        cloudNoteSubmitting = false
        invalidateSession("已取消")
        setState("cancelled", ui("已取消", "Cancelled"))
        cancelImeSession()
    }

    private fun quickNoteDictation() {
        recording = false
        processing = true
        setState("thinking", ui("正在保存笔记", "Saving note"))
        stopImeSession()
    }

    // Also requires a registered Activity Context (see
    // OpenLessNative.nativeHasRegisteredActivityContext()'s doc comment),
    // not just a running backend: the Rust backend can stay healthy long
    // after its last Activity is destroyed, but every dictation/waveform
    // status notification silently fails without one — recording would
    // otherwise start with zero visible feedback (no waveform, no red
    // warning, nothing), looking exactly like the mic tap did nothing.
    private fun isBackendReady(): Boolean = try {
        OpenLessNative.requireBackendContract()
        OpenLessNative.nativeHasRegisteredActivityContext()
    } catch (error: Throwable) {
        false
    }

    /**
     * Runs every BACKEND_HEARTBEAT_INTERVAL_MS for the service's whole
     * lifetime (started in onCreate(), stopped in onDestroy()) — not just
     * while actively recording — so backendLinkIndicator can catch the link
     * having quietly dropped *before* the user taps the mic and gets no
     * waveform, instead of only reacting after a failed tap (see "mictap").
     * On a bad reading it also proactively calls ensureBackendReady() the
     * same way a failed mic tap already does, so the self-recovery this
     * symptom relies on gets a head start instead of waiting for the next
     * tap.
     */
    private fun runBackendHeartbeatCheck() {
        val ready = isBackendReady()
        backendLinkHealthy = ready
        lastHeartbeatElapsedRealtime = android.os.SystemClock.elapsedRealtime()
        lastHeartbeatReady = ready
        // Always repaint the currently mounted indicator. Previously this was
        // skipped while recording/processing, and a recovery could remain
        // visually stale until the user switched panels and rebuilt the View.
        updateBackendLinkIndicator()
        if (!ready) {
            OpenLessProcessRestartStats(this, "heartbeat").recordStart()
            ensureBackendReady()
        } else {
            refreshAsrRoute()
        }
    }

    /**
     * Ready/recording/processing take priority (mirrors the overlay's own
     * state machine) — the heartbeat's own reading (backendLinkHealthy)
     * only shows through while otherwise idle, as a distinct color rather
     * than silently agreeing with "ready". Not gated on an actual
     * connectivity check (that would need a new ACCESS_NETWORK_STATE
     * permission the manifest doesn't declare yet): isBackendReady()
     * false is already the same signal "mictap" reacts to, and is directly
     * what the user described as the link being "disconnected".
     */
    private fun updateBackendLinkIndicator() {
        val uiState = voiceUiState()
        val displayCapture = uiState.phase == ImeVoicePhase.RECORDING || uiState.phase == ImeVoicePhase.STARTING
        val displayProcessing = uiState.phase == ImeVoicePhase.PROCESSING || uiState.phase == ImeVoicePhase.SUBMITTING
        val armedAccent = if (hasForeignVoiceActivity()) null else armedAccentColor()
        val color = when {
            // Matches VoiceButton's own waveform/dots color for each armed
            // gesture exactly (armedModeColor()) — the breathing dot and
            // the mic animation should never disagree about which mode a
            // dictation is currently armed for, recording or thinking.
            (displayCapture || displayProcessing) && armedAccent != null -> armedAccent
            displayCapture -> LINK_COLOR_RECORDING
            displayProcessing -> LINK_COLOR_PROCESSING
            !backendLinkHealthy -> LINK_COLOR_ISSUE
            asrRoute == "localRaw" || (asrRoute == "local" && !networkAvailable) -> LINK_COLOR_READY_LOCAL_RAW
            asrRoute == "local" -> LINK_COLOR_READY_LOCAL
            asrRoute == "unavailable" -> LINK_COLOR_ISSUE
            else -> LINK_COLOR_READY
        }
        val ready = color == LINK_COLOR_READY || color == LINK_COLOR_READY_LOCAL || color == LINK_COLOR_READY_LOCAL_RAW
        keyboardHeader?.renderLink(color, ready)
    }

    /**
     * Asks the backend whether the next dictation runs locally and repaints
     * the dot. The call reads the credential store, so it runs on its own
     * thread; overlapping requests (heartbeat plus a keyboard show) collapse
     * into one.
     */
    private fun refreshAsrRoute() {
        if (!asrRouteRefreshing.compareAndSet(false, true)) return
        Thread {
            val route = runCatching { OpenLessNative.nativeAsrRoute() }.getOrNull() ?: "unavailable"
            val online = hasValidatedNetwork()
            backendHeartbeatHandler.post {
                asrRouteRefreshing.set(false)
                if (route != asrRoute || online != networkAvailable) {
                    asrRoute = route
                    networkAvailable = online
                    updateBackendLinkIndicator()
                }
            }
        }.apply { name = "openless-asr-route" }.start()
    }

    /** Whether the active network reaches the internet — polish needs it; local recognition doesn't. */
    private fun hasValidatedNetwork(): Boolean = runCatching {
        val connectivity = getSystemService(android.net.ConnectivityManager::class.java) ?: return@runCatching true
        val capabilities = connectivity.getNetworkCapabilities(connectivity.activeNetwork) ?: return@runCatching false
        capabilities.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
            capabilities.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED)
    }.getOrDefault(true)

    // Guards scheduleBackendReadyRecheck() so a second mic tap while a
    // recheck loop is already running doesn't stack a duplicate one.
    private var awaitingBackendReadyRecheck = false

    // elapsedRealtime() at the moment "not ready" was first detected, so the
    // eventual recovery (or timeout) log can report how long it actually took.
    private var backendRecheckStartedAtMs = 0L

    /**
     * Polls isBackendReady() roughly once a second after showing the
     * "service not ready" warning, since nothing else pushes a "the
     * backend just finished warming up" event into this service — without
     * this, the warning stayed stuck until some unrelated action (another
     * mic tap, switching panels) happened to rebuild/reset it, even though
     * the backend may have become ready seconds earlier in the background.
     * Capped at ~60s of retries rather than polling forever if the backend
     * genuinely never recovers. Raised from an earlier 20s cap after a real
     * device recovery was observed taking ~31s (a double cold-start: the
     * warmup Activity got destroyed once mid-warmup, then succeeded on a
     * second attempt), which exceeded that cap and left the warning stuck.
     */
    private fun scheduleBackendReadyRecheck(attempt: Int = 0) {
        if (attempt == 0) {
            if (awaitingBackendReadyRecheck) return
            awaitingBackendReadyRecheck = true
        }
        if (isBackendReady()) {
            awaitingBackendReadyRecheck = false
            val elapsedMs = android.os.SystemClock.elapsedRealtime() - backendRecheckStartedAtMs
            android.util.Log.i("OpenLessImeService", "backend recovered after ${elapsedMs}ms (attempt=$attempt)")
            voiceLinkWarning?.visibility = View.GONE
            setState("idle", ui("点击开始说话", "Tap to speak"))
            return
        }
        if (attempt >= 60) {
            awaitingBackendReadyRecheck = false
            val elapsedMs = android.os.SystemClock.elapsedRealtime() - backendRecheckStartedAtMs
            android.util.Log.w("OpenLessImeService", "backend still not ready after ${elapsedMs}ms; giving up recheck loop")
            return
        }
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
            scheduleBackendReadyRecheck(attempt + 1)
        }, 1000L)
    }

    /**
     * `message ?: fallback` only substitutes for a literal null — a native
     * capsule-state event carrying a blank-but-non-null message (empty
     * string, or whitespace) would slip through that check unchanged and
     * land the status line on invisible/blank text, with nothing left to
     * ever correct it (see onCapsuleStateChanged()'s "idle" case, which
     * this guards against overwriting setState()'s own delayed "done" ->
     * "idle" revert with a blank message that then never gets fixed, since
     * state has already moved off "done" by the time that revert's own
     * guard checks it).
     */
    private fun String?.orDefault(fallback: String): String = this?.takeIf { it.isNotBlank() } ?: fallback

    override fun onCapsuleStateChanged(state: String, message: String?, level: Float) {
        onCapsuleStateChangedWithSession(state, message, level, null)
    }

    override fun onCapsuleStateChangedWithSession(state: String, message: String?, level: Float, sessionId: String?) {
        val frame = ImeCapsuleFrame(sessionId?.takeUnless { it.isBlank() }, state, message, level)
        when (imeFrameGate.accept(frame)) {
            ImeFrameDisposition.OWNED -> {
                if (!ownsImeRequest()) return
                externalRecording = false
                externalProcessing = false
                externalVoiceSessionId = null
                applyOwnedCapsuleFrame(frame)
            }
            ImeFrameDisposition.EXTERNAL -> {
                when (state) {
                    "recording" -> { externalRecording = true; externalProcessing = false; externalVoiceSessionId = frame.sessionId }
                    "transcribing", "polishing" -> { externalRecording = false; externalProcessing = true; externalVoiceSessionId = frame.sessionId }
                    "idle", "done", "cancelled", "error" -> {
                        if (frame.sessionId == null || externalVoiceSessionId == null || frame.sessionId == externalVoiceSessionId) {
                            externalRecording = false
                            externalProcessing = false
                            externalVoiceSessionId = null
                        }
                        // Only real terminal frames retire a known foreign id.
                        // Idle is a presentation cue and may be temporary.
                        if (state != "idle") frame.sessionId?.let(imeFrameGate::retire)
                    }
                }
                renderVoiceUi()
            }
            ImeFrameDisposition.BUFFERED, ImeFrameDisposition.FOREIGN,
            ImeFrameDisposition.UNIDENTIFIED, ImeFrameDisposition.STALE -> Unit
        }
    }

    private fun applyOwnedCapsuleFrame(frame: ImeCapsuleFrame) {
        val state = frame.state
        val message = frame.message
        val level = frame.level
        when (ImeVoiceFramePolicy.resolve(true, imeCaptureEnded, state, imeStopRequested)) {
            ImeVoiceFrameAction.EXTERNAL -> return
            ImeVoiceFrameAction.IGNORE -> return
            ImeVoiceFrameAction.RECORDING -> {
                latestVoiceLevel = level
                recording = true
                processing = false
                maxObservedLevelThisSession = maxOf(maxObservedLevelThisSession, if (level.isFinite()) level else 0f)
                val elapsedMs = android.os.SystemClock.elapsedRealtime() - recordingStartedAtMs
                if (maxObservedLevelThisSession >= SILENCE_LEVEL_THRESHOLD) voiceLinkWarning?.visibility = View.GONE
                else if (elapsedMs > SILENCE_CHECK_DELAY_MS) {
                    voiceLinkWarning?.text = ui("检测到麦克风无声音，点击重启应用", "No mic audio detected — tap to restart the app")
                    voiceLinkWarning?.visibility = View.VISIBLE
                }
                setState("speaking", "录音中")
            }
            ImeVoiceFrameAction.PROCESSING -> {
                if (recording) performKeyHaptic()
                imeCaptureEnded = true
                recording = false
                processing = true
                setState("thinking", "正在思考")
            }
            ImeVoiceFrameAction.WAIT_RESULT -> {
                imeCaptureEnded = true
                recording = false
                processing = true
                setState("thinking", ui("正在完成听写", "Finishing dictation"))
            }
            ImeVoiceFrameAction.EXTERNALLY_COMPLETED -> {
                discardStreamingPreview()
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                typingVoiceOwner = null
                recording = false
                processing = false
                imeCaptureEnded = true
                // A global stop does not emit this client's completed/text
                // callback. Never fabricate receipt or write an unknown result.
                setState("error", ui("听写已由其他入口结束，本输入法未收到文字；请检查历史或重试", "Dictation ended elsewhere; this keyboard received no text. Check history or retry"))
            }
            ImeVoiceFrameAction.CANCELLED -> {
                discardStreamingPreview()
                imeFrameGate.finish(activeImeOwner)
                activeImeOwner = null
                typingVoiceOwner = null
                recording = false
                processing = false
                setState("cancelled", message.orDefault("已取消"))
            }
            ImeVoiceFrameAction.ERROR -> {
                recording = false
                imeCaptureEnded = true
                if (imeStopRequested) {
                    // A terminal cue is not the scoped result. Keep the owner
                    // until its completed/error callback prevents early restart.
                    processing = true
                    setState("thinking", message.orDefault("正在确认听写结果"))
                } else {
                    discardStreamingPreview()
                    imeFrameGate.finish(activeImeOwner)
                    activeImeOwner = null
                    typingVoiceOwner = null
                    processing = false
                    setState("error", message.orDefault("识别失败"))
                }
            }
        }
        renderVoiceUi(pushAudio = true)
    }

    private fun invalidateSession(message: String) {
        discardStreamingPreview()
        transcript.clear()
        closeSpeechDraft()
        sessionEpoch++
        updateStatus(message)
    }

    internal fun isSensitiveField(attribute: EditorInfo?): Boolean {
        val editor = attribute ?: return true
        return (editor.inputType and InputType.TYPE_MASK_CLASS) != InputType.TYPE_CLASS_TEXT ||
            !ImeLearningPolicy.allowsLearning(editor.inputType, editor.imeOptions)
    }

    private fun updateStatus(message: String) {
        currentMessage = message
        renderVoiceUi()
    }

    private fun renderVoiceUi(pushAudio: Boolean = false) {
        val snapshot = voiceUiState()
        val foreign = hasForeignVoiceActivity()
        val capture = !foreign && snapshot.phase == ImeVoicePhase.RECORDING
        val busy = foreign || snapshot.phase in listOf(ImeVoicePhase.STARTING, ImeVoicePhase.PROCESSING, ImeVoicePhase.SUBMITTING)
        val caption = when {
            foreign -> ui("听写服务正忙，请在发起听写的入口结束", "Dictation is busy; finish it in the entry that started it")
            snapshot.phase == ImeVoicePhase.STARTING -> ui("正在准备录音", "Preparing recording")
            !snapshot.canStart && !snapshot.editorLocked && isSensitiveField(currentInputEditorInfo) -> ui("敏感字段，已禁用听写", "Dictation disabled in this field")
            !snapshot.canStart && !snapshot.editorLocked && !microphoneGranted -> ui("需要麦克风权限，请打开设置", "Microphone permission required; open settings")
            capture && !isSensitiveField(currentInputEditorInfo) -> transcript.caption.ifBlank { snapshot.message }
            else -> snapshot.message
        }
        typingPanel?.hardwareBar?.takeIf { it.voiceOpen }?.let { bar ->
            bar.updateVoice(caption, capture, recording || processing)
        }
        flexShell?.controls?.render(caption, capture, busy, snapshot.canStart,
            typingVoiceOwner?.matches(sessionEpoch, imeRequestId) == true, if (pushAudio) snapshot.audioLevel else null)
        status?.text = caption
        status?.visibility = if (busy || capture) View.VISIBLE else View.GONE
        status?.setTextColor(recordingAccentColor())
        voiceRawHint?.text = rawModeHintText()
        voiceRawHint?.setTextColor(rawModeHintColor())
        voiceRawHint?.visibility = if (!foreign && rawModeHintVisible()) View.VISIBLE else View.GONE
        voiceButton?.isEnabled = snapshot.canStart || (ownsImeRequest() && recording)
        voiceButton?.isRecording = capture
        voiceButton?.isProcessing = busy
        voiceButton?.rawModeActive = snapshot.mode == ImeVoiceMode.RAW
        voiceButton?.quickNoteActive = snapshot.mode == ImeVoiceMode.QUICK_NOTE
        voiceButton?.cloudNoteActive = snapshot.mode == ImeVoiceMode.CLOUD_NOTE
        if (pushAudio) voiceButton?.audioLevel = snapshot.audioLevel
        clipboardPanel?.setBlocked(snapshot.editorLocked)
        strokeController.setInteractionBlocked(snapshot.editorLocked)
        voiceButton?.contentDescription = when {
            foreign -> ui("其他入口正在听写", "Another entry is dictating")
            snapshot.phase == ImeVoicePhase.STARTING -> ui("正在准备录音，点击结束", "Preparing recording; tap to finish")
            ownsImeRequest() && recording -> ui("结束听写", "Finish dictation")
            snapshot.canStart -> ui("开始听写", "Start dictation")
            else -> caption
        }
        panelVoiceHost?.let { host ->
            val error = snapshot.phase == ImeVoicePhase.ERROR
            panelVoiceErrors.update(caption.takeIf { error && !capture && !busy })
            host.render(if (error) "" else caption, capture, busy, if (pushAudio) snapshot.audioLevel else null)
        }
        typingPanel?.renderVoice(
            caption, capture, busy, if (pushAudio) snapshot.audioLevel else null,
            snapshot.canCancel && typingVoiceOwner?.matches(sessionEpoch, imeRequestId) == true,
            error = snapshot.phase == ImeVoicePhase.ERROR,
        )
        updateDictationResultControls()
        updateBackendLinkIndicator()
    }

    /**
     * Swipe-up-for-Raw / swipe-left-for-Quick-notes / swipe-right-for-
     * Cloud-notes discoverability hint while idle; once a recording is
     * actually armed into one of those three modes (live through both
     * recording and the following "thinking" step — 整理 for Raw and Cloud
     * notes, plus Cloud notes' own submit; saving for Quick notes), the
     * row repurposes itself to confirm whichever one is armed instead.
     * Recording-or-thinking with none armed (an ordinary dictation) never
     * reaches this text at all — see rawModeHintVisible(), which hides the
     * row entirely for that case.
     */
    private fun rawModeHintText(): String {
        return when {
            dictationInProgress() && rawModeArmed -> ui("原样转写", "Raw Mode")
            dictationInProgress() && quickNoteArmed -> ui("速记模式", "Quick notes")
            dictationInProgress() && cloudNoteArmed && cloudNoteReviewArmed -> ui("云笔记 · 发送前编辑", "Cloud notes · edit before sending")
            state == "speaking" && cloudNoteArmed -> ui("云笔记 · 上划编辑后发送", "Cloud notes · swipe up to edit first")
            dictationInProgress() && (cloudNoteArmed || cloudNoteSubmitting) -> ui("云笔记", "Cloud notes")
            else -> ui("上划RAW · 左划速记 · 右划云笔记", "Up: Raw · Left: Quick notes · Right: Cloud notes")
        }
    }

    /** Same orange/green/red as the status line's own Raw/Quick-notes/Cloud-notes coloring and every other indicator for each mode (VoiceButton's armed pill/waveform/dots) — muted gray otherwise. */
    private fun rawModeHintColor(): Int {
        val armedAccent = if (dictationInProgress()) armedAccentColor() else null
        return armedAccent ?: Color.argb((0.8f * 255).toInt(), 0xB0, 0xB0, 0xB0)
    }

    /**
     * Hidden while actively recording or thinking in an ordinary dictation
     * (none of Raw/Quick-notes/Cloud-notes armed) — at that point it's neither teaching
     * a still-relevant gesture (idle) nor confirming an active one, just a
     * stray label under the mic. Visible the rest of the time: idle
     * (teaches all three gestures) and recording/thinking once one of them
     * is actually armed (confirms it).
     */
    private fun rawModeHintVisible(): Boolean {
        return dictationInProgress() && armedAccentColor() != null
    }

    /** The request owns its destination; delayed network callbacks cannot affect a later recording. */
    private fun submitCloudNoteText(
        text: String,
        destination: Pair<String, String>?,
        requestId: Long,
        onFinished: ((success: Boolean, message: String) -> Unit)? = null,
    ) {
        if (text.isBlank()) {
            recording = false
            processing = false
            setState("error", "没有识别到文字")
            onFinished?.invoke(false, "没有识别到文字")
            return
        }
        val (url, token) = destination ?: ("" to "")
        recording = false
        processing = false
        if (url.isEmpty() || token.isEmpty()) {
            val message = reportCloudNoteFailure(requestId, text, CloudNoteFailure.MissingDestination)
            onFinished?.invoke(false, message)
            return
        }
        cloudNoteSubmitting = true
        setState("thinking", "正在提交云笔记")
        Thread {
            val mainHandler = android.os.Handler(Looper.getMainLooper())
            var connection: java.net.HttpURLConnection? = null
            try {
                val body = org.json.JSONObject().apply {
                    put("token", token)
                    put("content", text)
                    put("client", "input_method")
                }.toString()
                connection = (java.net.URL(url).openConnection() as java.net.HttpURLConnection).apply {
                    requestMethod = "POST"
                    setRequestProperty("Content-Type", "application/json; charset=utf-8")
                    doOutput = true
                    connectTimeout = 8000
                    readTimeout = 8000
                }
                connection.outputStream.use { it.write(body.toByteArray(Charsets.UTF_8)) }
                val code = connection.responseCode
                mainHandler.post {
                    val success = code in 200..299
                    val message = if (success) {
                        if (requestId == imeRequestId) {
                            setState("done", "已提交云笔记", QUICK_NOTE_CONFIRMATION_DELAY_MS)
                        }
                        "已提交云笔记"
                    } else {
                        reportCloudNoteFailure(requestId, text, CloudNoteFailure.Http, code)
                    }
                    onFinished?.invoke(success, message)
                }
            } catch (error: Throwable) {
                android.util.Log.w("OpenLessImeService", "cloud note webhook submit failed: ${error.javaClass.simpleName}")
                mainHandler.post {
                    val message = reportCloudNoteFailure(requestId, text, CloudNoteFailure.Network)
                    onFinished?.invoke(false, message)
                }
            } finally { connection?.disconnect() }
        }.start()
    }

    /**
     * Keeps a transcript the webhook did not accept. Core already removed the
     * recording and history, so the completion text is the only remaining copy.
     * A newer recording may own the status line; the clipboard entry still has
     * to be written, and a toast reports it without touching that session.
     */
    private fun reportCloudNoteFailure(
        requestId: Long,
        text: String,
        failure: CloudNoteFailure,
        httpCode: Int = 0,
    ): String {
        val retained = cloudNoteShouldRetain(text)
        val persisted = retained && OpenLessClipboardHistory.recordCopy(this, text)
        val (messageZh, messageEn) = cloudNoteFailureMessage(
            cloudNoteFailureDetail(failure, httpCode),
            retained,
            persisted,
        )
        val message = ui(messageZh, messageEn)
        if (requestId == imeRequestId) {
            setState("error", message)
        } else {
            Toast.makeText(this, message, Toast.LENGTH_SHORT).show()
        }
        return message
    }

    /** What Confirm does with the text in the draft bar. */
    private enum class DraftPurpose {
        /** Post it to the Cloud notes webhook. */
        CLOUD_NOTE,
        /** Write it back into the host field, over the text it was opened with. */
        DICTATION_EDIT,
        PHRASE,
    }

    /**
     * Draft box of the draft bar; non-null exactly while the bar is up. The
     * same instance is re-parented into every rebuilt input view (a mode
     * switch rebuilds the whole panel), so the text, caret, selection and
     * scroll position survive without being copied around.
     */
    private var draftEdit: android.widget.EditText? = null
    private var draftConnection: android.view.inputmethod.InputConnection? = null
    private var draftPurpose = DraftPurpose.CLOUD_NOTE
    private var draftCloudDestination: Pair<String, String>? = null
    // DICTATION_EDIT: the host-field text being replaced, whether it is the
    // whole last dictation result or the host field's selection, and where it
    // started in the host field when the draft opened (null if the host
    // doesn't report absolute offsets).
    private var draftOriginalText: String? = null
    private var draftReplacesWholeResult = false
    private var draftOriginalHostStart: Int? = null
    private var draftRestoreDictationText: String? = null
    private var draftRestoreDictationUndone = false
    private var draftSubmitting = false
    private var draftMessage: String? = null
    private var draftMessageIsError = false
    // Bumped whenever a draft opens or closes; a submit result only applies to the draft that sent it.
    private var draftToken = 0L

    /**
     * Every key, candidate, backspace and dictation commit in this service
     * writes through currentInputConnection. While a draft is up that is the
     * draft box, never the host app's field — and never a fallback to the
     * host connection, even if the draft's own one is unavailable.
     */
    override fun getCurrentInputConnection(): android.view.inputmethod.InputConnection? {
        val edit = draftEdit ?: return super.getCurrentInputConnection()
        draftConnection?.let { return it }
        val base = edit.onCreateInputConnection(EditorInfo()) ?: return null
        return DraftConnection(base, edit).also { draftConnection = it }
    }

    /** The host app's field, also while a draft has taken over currentInputConnection. */
    private fun hostInputConnection(): android.view.inputmethod.InputConnection? = super.getCurrentInputConnection()

    /** Composition and dictation-result state belongs to one text target; drop it when the target flips between the host field and the draft. */
    private fun resetEditingStateForTargetChange() {
        clearEnglishAutoText()
        englishComposingWord.clear()
        invalidateEnglishCandidates()
        discardPinyinDraft()
        rimePinyinController.resetAssociationContext()
        strokeController.resetForModeSwitch()
        clipboardSelectionMode = false
        clipboardSelectionAnchor = -1
        clipboardSelectionActive = -1
        lastDictationText = null
        dictationTextUndone = false
    }

    private fun openPhraseDraft(original: String?) {
        if (!clipboardActionCurrent(sessionEpoch)) return
        if (draftEdit != null) {
            OpenLessNativeNotice.makeText(this, ui("请先完成当前草稿", "Finish the current draft first"), Toast.LENGTH_SHORT).show()
            return
        }
        if (!liveHandoff()) return
        openDraft(DraftPurpose.PHRASE, original.orEmpty())
        draftOriginalText = original
        selectInputMode(InputMode.ENGLISH)
    }

    private fun finishPhraseDraft() {
        closeDraft()
        selectInputMode(InputMode.CLIPBOARD)
        clipboardPanel?.showPhrases()
    }

    /** Puts the draft bar up with [text] in the box, caret at the end. */
    private fun openDraft(purpose: DraftPurpose, text: String) {
        resetEditingStateForTargetChange()
        draftToken++
        draftPurpose = purpose
        draftSubmitting = false
        draftMessage = null
        draftMessageIsError = false
        draftConnection = null
        draftEdit = object : android.widget.EditText(this) {
            override fun onSelectionChanged(selStart: Int, selEnd: Int) {
                super.onSelectionChanged(selStart, selEnd)
                invalidateEnglishAutoTextSelection(selStart, selEnd)
            }
        }.apply {
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI
            setSingleLine(false)
            minLines = 2
            maxLines = 4
            gravity = android.view.Gravity.TOP or android.view.Gravity.START
            textSize = 16f
            isVerticalScrollBarEnabled = true
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            // This window never takes input focus; the keys below are the only keyboard.
            showSoftInputOnFocus = false
            // No floating selection/insertion toolbar from the IME window.
            // A tap still places the caret, and the clipboard panel still
            // selects, copies and pastes through the draft connection.
            isLongClickable = false
            setOnLongClickListener { true }
            val noActionMode = object : android.view.ActionMode.Callback {
                override fun onCreateActionMode(mode: android.view.ActionMode?, menu: android.view.Menu?) = false
                override fun onPrepareActionMode(mode: android.view.ActionMode?, menu: android.view.Menu?) = false
                override fun onActionItemClicked(mode: android.view.ActionMode?, item: android.view.MenuItem?) = false
                override fun onDestroyActionMode(mode: android.view.ActionMode?) = Unit
            }
            customSelectionActionModeCallback = noActionMode
            customInsertionActionModeCallback = noActionMode
            setText(text)
            setSelection(this.text.length)
        }
        refreshInputView()
    }

    /** A Cloud notes dictation ended by a swipe up lands here instead of being sent: the text goes into the draft box and waits for Confirm. */
    private fun openCloudNoteDraft(text: String, destination: Pair<String, String>?) {
        recording = false
        processing = false
        if (text.isBlank()) {
            setState("error", "没有识别到文字")
            return
        }
        val existing = draftEdit
        if (existing != null) {
            // Dictated while a draft is still open: the text joins that draft at the caret.
            val editable = existing.text
            val start = existing.selectionStart.coerceAtLeast(0)
            val end = existing.selectionEnd.coerceAtLeast(0)
            editable.replace(minOf(start, end), maxOf(start, end), text)
            if (draftPurpose == DraftPurpose.CLOUD_NOTE) draftCloudDestination = destination
            showDraftMessage(null, isError = false)
        } else {
            openDraft(DraftPurpose.CLOUD_NOTE, text)
            draftCloudDestination = destination
        }
        if (draftPurpose == DraftPurpose.CLOUD_NOTE) {
            setState("done", ui("请确认云笔记草稿", "Review the cloud note draft"))
        } else {
            setState("done", "已上屏")
        }
    }

    /** Confirm button: hands the edited draft to whatever it was opened for, once. */
    private fun confirmDraft() {
        val edit = draftEdit ?: return
        if (draftSubmitting) return
        if (recording || processing) {
            showDraftMessage(ui("请先结束当前听写", "Finish the current dictation first"), isError = true)
            return
        }
        currentInputConnection?.finishComposingText()
        val text = edit.text.toString()
        if (text.isBlank()) {
            showDraftMessage(ui("内容为空，无法确认", "Nothing to confirm"), isError = true)
            return
        }
        when (draftPurpose) {
            DraftPurpose.CLOUD_NOTE -> submitCloudNoteDraft(text)
            DraftPurpose.DICTATION_EDIT -> applyDictationEditDraft(text)
            DraftPurpose.PHRASE -> {
                if (ImeQuickPhrases(this).save(text, draftOriginalText)) finishPhraseDraft()
                else showDraftMessage(ui("原常用语已删除", "Original phrase was removed"), true)
            }
        }
    }

    /** The bar stays up until the request finishes, so a failed submit keeps the text. */
    private fun submitCloudNoteDraft(text: String) {
        draftSubmitting = true
        showDraftMessage(displayStatus("正在提交云笔记"), isError = false)
        val token = draftToken
        val submissionRequestId = imeRequestId
        submitCloudNoteText(text, draftCloudDestination, submissionRequestId) { success, message ->
            if (token != draftToken || submissionRequestId != imeRequestId) return@submitCloudNoteText
            draftSubmitting = false
            if (success) {
                val unchanged = draftEdit?.text?.toString() == text
                if (recording || processing || !unchanged) {
                    showDraftMessage(displayStatus(message), isError = false)
                } else {
                    closeDraft()
                    // The status line only exists on the voice panel.
                    if (inputMode != InputMode.VOICE) OpenLessNativeNotice.makeText(this, displayStatus(message), Toast.LENGTH_SHORT).show()
                }
            } else {
                showDraftMessage(
                    if (englishUi && message.startsWith("云笔记提交失败")) "Cloud notes submit failed" else displayStatus(message),
                    isError = true,
                )
            }
        }
    }

    /** Absolute offset of the host field's caret (selection start), or null if the host doesn't report one. */
    private fun hostCaretOffset(host: android.view.inputmethod.InputConnection): Int? {
        val extracted = host.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0) ?: return null
        if (extracted.selectionStart < 0 || extracted.selectionEnd < 0) return null
        return extracted.startOffset + minOf(extracted.selectionStart, extracted.selectionEnd)
    }

    /**
     * Swaps [original] for [text] in the host field, wherever the host's
     * caret is by now; see [ImeDraftReplacement] for how the original is
     * found. False — with the host field untouched — if it is no longer there.
     */
    private fun replaceInHost(
        host: android.view.inputmethod.InputConnection,
        original: String,
        text: String,
        hintStart: Int?,
    ): Boolean {
        val selected = host.getSelectedText(0)?.toString().orEmpty()
        val reach = HOST_SEARCH_REACH + original.length
        val before = host.getTextBeforeCursor(reach, 0)?.toString() ?: return false
        val after = host.getTextAfterCursor(reach, 0)?.toString().orEmpty()
        val plan = ImeDraftReplacement.plan(original, before, selected, after, hostCaretOffset(host), hintStart)
            ?: return false
        host.beginBatchEdit()
        // commitText() replaces the selection it is given.
        val replaced = when (plan) {
            ImeDraftReplacement.ReplaceSelection -> host.commitText(text, 1)
            is ImeDraftReplacement.SelectRange -> host.setSelection(plan.start, plan.end) && host.commitText(text, 1)
            is ImeDraftReplacement.DeleteAroundCaret ->
                host.deleteSurroundingText(plan.before, plan.after) && host.commitText(text, 1)
        }
        host.endBatchEdit()
        return replaced
    }

    /** Replaces the original text in the host field with the edited draft; if the original is gone from the host field, nothing is touched. */
    private fun applyDictationEditDraft(text: String) {
        val original = draftOriginalText
        val host = hostInputConnection()
        if (original == null || host == null) {
            showDraftMessage(displayStatus("输入连接已失效"), isError = true)
            return
        }
        val replacesWhole = draftReplacesWholeResult
        if (!replaceInHost(host, original, text, draftOriginalHostStart)) {
            showDraftMessage(ui("找不到原文，无法替换", "The original text is gone"), isError = true)
            return
        }
        closeDraft()
        // A sub-span correction leaves the surrounding text's exact new
        // length untracked, so the coarse "undo the whole utterance" no
        // longer has a clean span to act on; a whole-result replacement is
        // still one contiguous span, so undo/redo keeps working against it.
        lastDictationText = if (replacesWhole) text else null
        lastDictationEpoch = sessionEpoch
        dictationTextUndone = false
        setState("done", "已上屏")
        updateDictationResultControls()
    }

    /** Cancel button / Back: drops the draft; nothing is sent and the host field stays as it was. */
    private fun discardDraft() {
        if (draftEdit == null || draftSubmitting) return
        val purpose = draftPurpose
        val restoreText = draftRestoreDictationText
        val restoreUndone = draftRestoreDictationUndone
        if (recording || processing) cancelDictation()
        if (purpose == DraftPurpose.PHRASE) return finishPhraseDraft()
        closeDraft()
        if (purpose == DraftPurpose.CLOUD_NOTE) {
            setState("done", ui("已丢弃云笔记草稿", "Cloud note draft discarded"))
            return
        }
        lastDictationText = restoreText
        // Cancelling draft dictation advances the epoch, not the host text target.
        lastDictationEpoch = sessionEpoch
        dictationTextUndone = restoreUndone
        setState("idle", "点击开始说话")
        updateDictationResultControls()
    }

    /** Takes the bar down and hands the keys back to the host field. Never submits or writes anything. */
    private fun closeDraft() {
        if (draftEdit == null) return
        draftToken++
        draftEdit = null
        draftConnection = null
        draftPurpose = DraftPurpose.CLOUD_NOTE
        draftCloudDestination = null
        draftOriginalText = null
        draftReplacesWholeResult = false
        draftOriginalHostStart = null
        draftRestoreDictationText = null
        draftRestoreDictationUndone = false
        draftSubmitting = false
        draftMessage = null
        draftMessageIsError = false
        draftBar?.cancelInteractions()
        draftBar = null
        resetEditingStateForTargetChange()
        refreshInputView()
    }

    private fun showDraftMessage(message: String?, isError: Boolean) {
        draftMessage = message
        draftMessageIsError = isError
        updateDraftControls()
    }

    private fun updateDraftControls() {
        val message = draftMessage ?: when (draftPurpose) {
            DraftPurpose.CLOUD_NOTE -> ui("云笔记草稿", "Cloud note draft")
            DraftPurpose.DICTATION_EDIT -> ui("编辑后替换原文", "Edit, then replace")
            DraftPurpose.PHRASE -> ui("确认保存常用语", "Confirm to save phrase")
        }
        draftBar?.render(
            message, draftMessage != null && draftMessageIsError, draftSubmitting,
            if (draftPurpose == DraftPurpose.CLOUD_NOTE) keyboardPalette().error else keyboardPalette().accent,
        )
    }

    private fun buildDraftBar(): ImeDraftBar? {
        val edit = draftEdit ?: return null
        return ImeDraftBar(
            this, keyboardPalette(), edit,
            onCancel = ::discardDraft,
            onConfirm = ::confirmDraft,
            onFeedback = ::performKeyHaptic,
        ).also { bar ->
            draftBar = bar
            bar.cancel.text = ui("取消", "Cancel")
            bar.cancel.contentDescription = ui("取消草稿", "Cancel draft")
            bar.confirm.text = ui("确认", "Confirm")
            bar.confirm.contentDescription = ui("确认草稿", "Confirm draft")
            updateDraftControls()
        }
    }

    private fun commitImeText(text: String) {
        if (liveQuarantined || liveIme != null || text.isBlank()) discardStreamingPreview()
        if(liveQuarantined || liveIme!=null){
            recording=false;processing=false
            setState("error","事务输入尚未移交或结果未知，请检查文本并重新聚焦")
            return
        }
        if (text.isBlank()) {
            recording = false
            processing = false
            setState("error", "没有识别到文字")
            return
        }
        val connection = currentInputConnection
        val preview = streamingPreview
        streamingPreview = null
        val committed = preview?.finish(connection, text) ?: (connection?.commitText(text, 1) == true)
        if (!committed || connection == null) {
            recording = false
            processing = false
            setState("error", "输入连接已失效")
            return
        }
        recording = false
        processing = false
        lastDictationText = text
        lastDictationEpoch = sessionEpoch
        dictationTextUndone = false
        setState("done", "已上屏")
    }

    /** Shows/hides and relabels the undo↔redo toggle and edit button for the last dictation result. */
    private fun updateDictationResultControls() {
        // No longer gated on state == "done": that flips to "recording"/
        // "thinking" for the *next* utterance almost immediately, which made
        // these controls disappear right after appearing. They should stay
        // up as long as there's a previous result sitting in the buffer to
        // undo/redo/edit, regardless of what the mic is doing right now.
        val visible = inputMode == InputMode.VOICE && lastDictationText != null
        // This row is a FrameLayout overlay above the footer (see
        // buildDictationResultOverlay()), not part of the panel's own
        // LinearLayout flow, so GONE here never shifts the mic or footer.
        dictationResultRow?.visibility = if (visible) View.VISIBLE else View.GONE
        // A dictation made into an open draft can still be undone there, but
        // not edited in a second draft on top of the first.
        editResultButton?.visibility = if (draftEdit == null) View.VISIBLE else View.INVISIBLE
        undoRedoButton?.text = if (dictationTextUndone) "↻" else "✕"
        undoRedoButton?.contentDescription = if (dictationTextUndone) {
            ui("重做本次听写结果", "Redo this dictation")
        } else {
            ui("撤销本次听写结果", "Undo this dictation")
        }
    }

    private fun requireCollapsedDictationCursor(
        connection: android.view.inputmethod.InputConnection,
        selectionMessage: String,
    ): Boolean {
        val extracted = connection.getExtractedText(android.view.inputmethod.ExtractedTextRequest(), 0)
        val length = extracted?.text?.length ?: -1
        if (extracted == null || extracted.selectionStart !in 0..length || extracted.selectionEnd !in 0..length) {
            setState("error", ui("无法确认光标位置，未修改文字", "Cannot verify cursor position; text unchanged"))
            return false
        }
        if (extracted.selectionStart != extracted.selectionEnd) {
            setState("error", selectionMessage)
            return false
        }
        return true
    }

    /** Toggles between removing this dictation's committed text and restoring it. */
    private fun toggleUndoRedoDictation() {
        val text = lastDictationText ?: return
        if (sessionEpoch != lastDictationEpoch) return
        val connection = currentInputConnection ?: return
        if (!requireCollapsedDictationCursor(connection, ui("请先取消选区，再撤销/重做", "Clear the selection before undo/redo"))) return
        if (!dictationTextUndone) {
            // deleteSurroundingText is length-based. If the utterance is no
            // longer exactly before the cursor (backspaced away, or the caret
            // sits inside it), deleting would erase neighboring text.
            val beforeCursor = connection.getTextBeforeCursor(text.length, 0)
            if (beforeCursor == null) {
                setState("error", ui("无法读取原文，未撤销", "Cannot read original text; undo cancelled"))
                return
            }
            if (!DictationSpan.matchesBeforeCursor(beforeCursor, text)) {
                lastDictationText = null
                updateDictationResultControls()
                return
            }
            // Flip the flag before deleting: onUpdateSelection() may run
            // synchronously inside deleteSurroundingText() and would
            // otherwise see dictationTextUndone still false, mistake this
            // for the user manually erasing the text some other way, and
            // wipe lastDictationText — breaking redo.
            dictationTextUndone = true
            if (!connection.deleteSurroundingText(text.length, 0)) {
                dictationTextUndone = false
                return
            }
            updateStatus("已撤销")
            scheduleRevertToIdle()
        } else {
            if (!connection.commitText(text, 1)) return
            dictationTextUndone = false
            updateStatus("已上屏")
            scheduleRevertToIdle()
        }
    }

    /**
     * ✎ on the voice panel, and the long-press on the clipboard panel's
     * History key: puts the text to fix into the draft bar, where every
     * input mode can edit it; Confirm writes it back over the original.
     * The text is whatever is selected in the host field, or — unless
     * [requireSelection] — the whole last dictation result.
     */
    private fun openDictationEditDraft(requireSelection: Boolean) {
        if (!liveHandoff()) return
        if (draftEdit != null || recording || processing) return
        val connection = currentInputConnection ?: return
        val selected = connection.getSelectedText(0)?.toString()?.takeIf { it.isNotEmpty() }
        val resultIntact = sessionEpoch == lastDictationEpoch && !dictationTextUndone
        val original = when {
            selected != null -> selected
            requireSelection -> {
                OpenLessNativeNotice.makeText(this, ui("请先选中字词", "Please select word"), Toast.LENGTH_SHORT).show()
                return
            }
            else -> lastDictationText?.takeIf { resultIntact } ?: return
        }
        // Cancel puts the undo/redo/edit controls back exactly as they were.
        val restoreText = lastDictationText?.takeIf { sessionEpoch == lastDictationEpoch }
        val restoreUndone = restoreText != null && dictationTextUndone
        val caret = hostCaretOffset(connection)
        val originalStart = when {
            caret == null -> null
            selected != null -> caret
            connection.getTextBeforeCursor(original.length, 0)?.toString() == original -> caret - original.length
            else -> null
        }
        openDraft(DraftPurpose.DICTATION_EDIT, original)
        draftOriginalText = original
        draftReplacesWholeResult = selected == null
        draftOriginalHostStart = originalStart
        draftRestoreDictationText = restoreText
        draftRestoreDictationUndone = restoreUndone
    }

    private fun setState(nextState: String, message: String, revertDelayMs: Long = DONE_TO_IDLE_DELAY_MS) {
        state = nextState
        if (nextState != "done") ++statusRevertToken
        // The submit only ever shows as "thinking"; any other state means
        // it finished, failed, or a new dictation took over.
        if (nextState != "thinking") cloudNoteSubmitting = false
        updateStatus(message)
        // A completed commit/edit (see the various setState("done", "已
        // 上屏") call sites) used to just sit there until the next recording
        // started; the status line and the Raw hint below it should instead
        // settle back to the same ready state as a fresh session shortly
        // after, so it's visibly clear another dictation can start right
        // away — see scheduleRevertToIdle(). revertDelayMs only ever
        // differs from the default for quickNoteDictation()'s own shorter
        // "笔记已记录" confirmation (QUICK_NOTE_CONFIRMATION_DELAY_MS).
        if (nextState == "done" || nextState == "cancelled") scheduleRevertToIdle(revertDelayMs)
    }

    /**
     * Shows "点击开始说话"/"Tap to speak" again DONE_TO_IDLE_DELAY_MS after
     * whatever transient confirmation is currently up (已上屏/已完成 via
     * setState()'s "done" branch, or 已撤销/已上屏 from
     * toggleUndoRedoDictation()'s direct updateStatus() calls, which don't
     * go through setState() at all since undo/redo doesn't change `state`).
     * A monotonic token, not a state-string comparison, guards the delayed
     * callback: every call here bumps it, so only the most recently
     * scheduled revert actually fires — tapping undo right after a commit
     * (before the commit's own revert would have fired) correctly restarts
     * the 2-second countdown from the undo instead of the two racing and
     * the earlier one winning. sessionEpoch is still checked too, for a
     * genuinely new input session in the meantime.
     */
    private fun scheduleRevertToIdle(delayMs: Long = DONE_TO_IDLE_DELAY_MS) {
        val epoch = sessionEpoch
        val token = ++statusRevertToken
        android.os.Handler(Looper.getMainLooper()).postDelayed({
            if (sessionEpoch == epoch && statusRevertToken == token && !dictationEditingLocked()) {
                setState("idle", ui("点击开始说话", "Tap to speak"))
            }
        }, delayMs)
    }

    private fun displayStatus(message: String): String {
        if (!englishUi) return message
        return when (message) {
            "点击开始说话" -> "Tap to speak"
            "录音中" -> "Recording"
            "正在思考" -> "Thinking"
            "已完成", "已上屏" -> "Done"
            "笔记已记录" -> "Note saved"
            "正在提交云笔记" -> "Submitting"
            "已提交云笔记" -> "Cloud notes submitted"
            "请先在设置中填写云笔记的地址/Token" -> "Fill in the Cloud notes URL/token in settings first"
            "已取消" -> "Cancelled"
            "敏感字段，已禁用听写", "敏感字段，禁止听写", "敏感字段，禁止上屏" -> "Dictation disabled in this field"
            "请先授予麦克风权限" -> "Microphone permission required"
            "输入目标已失效", "输入连接已失效", "没有有效输入连接" -> "Tap a text field to continue"
            "没有识别到文字" -> "No speech recognized"
            "识别失败" -> "Recognition failed. Please try again."
            else -> if (message.any { it in '\u4e00'..'\u9fff' }) {
                // Provider details remain in logs; the IME always uses its UI language.
                when {
                    message.contains("失败") || state == "error" -> "Dictation failed. Please try again."
                    state == "thinking" -> "Thinking"
                    state == "speaking" -> "Tap again to finish"
                    state == "done" -> "Done"
                    else -> "Tap to speak"
                }
            } else message
        }
    }

    internal fun dp(value: Int): Int = (value * resources.displayMetrics.density).toInt()

    private fun startRuntimeService() {
        try {
            OpenLessRuntimeService.setImeRequested(this, true)
            ensureBackendReady()
        } catch (error: Throwable) {
            android.util.Log.w("OpenLessImeService", "failed to start IME runtime service", error)
        }
    }

    /**
     * Exposed so the nested SwipeModeContainer can dismiss the keyboard on a
     * downward swipe — requestHideSelf() itself is protected (inherited from
     * InputMethodService), which a same-file nested class that isn't a
     * subclass can't call directly through an instance reference.
     */
    private fun hideKeyboardPanel() {
        dismissCameraOcr()
        keyboardHeader?.cancelInteractions();typingPanel?.cancelInteractions()
        if(recording || processing)cancelDictation()
        requestHideSelf(0)
    }

    /**
     * Relaunches the whole app and kills this process, for the voice panel's
     * "mic isn't producing audio" warning — a wedged capture/backend session
     * is more reliably cleared by a real process restart than by retrying
     * in place.
     */
    private fun restartApp() {
        runCatching {
            packageManager.getLaunchIntentForPackage(packageName)?.let { launchIntent ->
                launchIntent.addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK or android.content.Intent.FLAG_ACTIVITY_CLEAR_TASK)
                startActivity(launchIntent)
            }
        }
        android.os.Process.killProcess(android.os.Process.myPid())
    }

    private fun openKeyboardSettings() {
        requestHideSelf(0)
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
            startActivity(
                android.content.Intent(this, OpenLessKeyboardSettingsActivity::class.java)
                    .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        }, 180L)
    }

    private fun openSettings() {
        requestHideSelf(0)
        android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
            // The plain native routing Activity opens the existing settings task;
            // backend ownership stays with NativeRuntime and its service demand.
            OpenLessBackendWarmupActivity.openSettings(this)
        }, 180L)
    }

    private fun ensureBackendReady() = OpenLessBackendWarmupActivity.ensureBackendReady(this)

    private fun stopRuntimeService() {
        OpenLessRuntimeService.setImeRequested(this, false)
    }

    /**
     * Outer IME host for stretch+raise: key panel on top + empty lift strip
     * below. Owns exact total height because setInputView replaces LayoutParams.
     * Re-reads prefs on every measure so a settings change applies on the
     * next layout even before a full view rebuild.
     */
    private class RaisedKeyboardHost(
        context: android.content.Context,
    ) : LinearLayout(context) {
        private var hardware: HardwareCandidateBar? = null
        override fun dispatchTouchEvent(event: android.view.MotionEvent): Boolean {
            if (event.actionMasked == android.view.MotionEvent.ACTION_DOWN && hardware?.visibility != View.VISIBLE) {
                (context as OpenLessImeService).resumeTouchTyping()
            }
            return super.dispatchTouchEvent(event)
        }

        fun bindHardware(bar: HardwareCandidateBar?) {
            if (hardware === bar) return
            hardware?.let { removeView(it) }
            hardware = bar
            if (bar != null) {
                (bar.parent as? ViewGroup)?.removeView(bar)
                val ime = context as OpenLessImeService
                bar.onShowSoftKeyboard = ime::resumeTouchTyping
                bar.onLanguage = { if (ime.canSwitchHardwareLanguage()) ime.toggleLatinInputMode() }
                bar.onVoice = ime::toggleHardwareVoice
                bar.onEmoji = {
                    val closing = bar.hasAccessory && !bar.voiceOpen
                    ime.closeHardwareAccessory()
                    if (!closing) ime.typingPanel?.showHardwareEmoji()
                }
                bar.onDrag = { dx, dy -> ime.flexShell?.dragHardwareTools(dx, dy) }
                addView(bar, LayoutParams(-1, -1))
            }
        }
        private var navigationColor: Int? = null
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val ime = context as? OpenLessImeService
            val compact = hardware != null && ime?.compactHardwarePanel() == true
            hardware?.show(compact)
            if (childCount > 0) getChildAt(0).visibility = if (compact) View.GONE else View.VISIBLE
            if (compact) {
                getChildAt(1).visibility = View.GONE
                val height = resolveSize(ime!!.dp(hardware!!.heightDp), heightMeasureSpec)
                super.onMeasure(widthMeasureSpec, MeasureSpec.makeMeasureSpec(height, MeasureSpec.EXACTLY))
                return
            }
            val shell = parent as? ImeFlexShell
            val draft = shell?.positionEditor
            val density = resources.displayMetrics.density
            val basePanel = draft?.let { (it.panelDp * density).toInt() } ?: panelHeightPx(context)
            val typing = shell?.mountedTypingPanel ?: (getChildAt(0) as? ImeTypingPanel)
            val rawPanel = basePanel + (typing?.toolExtensionHeightPx ?: 0) + (typing?.preeditHeadroomPx ?: 0) +
                (shell?.numberRowExtraPx(basePanel) ?: typing?.numberRowExtraPx(basePanel) ?: 0)
            val floating = context.getSharedPreferences("openless_ime_ui", MODE_PRIVATE)
                .getString("ime_keyboard_form", "Normal") == "Floating"
            val screenW = resources.displayMetrics.widthPixels
            val screenH = resources.displayMetrics.heightPixels
            val preferredPanel = if (shell != null && !floating) {
                ImeSurfaceLayout.dockedKeyboardHeight(rawPanel, screenH, screenW > screenH,
                    (220 * density).toInt(), (48 * density).toInt())
            } else rawPanel
            val preferredRaise = if (floating) 0 else draft?.let { (it.raiseDp * density).toInt() } ?: raiseHeightPx(context)
            val bound = if (View.MeasureSpec.getMode(heightMeasureSpec) == View.MeasureSpec.UNSPECIFIED) {
                preferredPanel + preferredRaise
            } else View.MeasureSpec.getSize(heightMeasureSpec).coerceAtLeast(0)
            // Floating resize supplies an exact content height; docked measurement
            // remains preference-sized in portrait. Docked raise never pads floating keys.
            val exact = View.MeasureSpec.getMode(heightMeasureSpec) == View.MeasureSpec.EXACTLY
            val raise = minOf(preferredRaise, bound)
            val panel = if (exact) (bound - raise).coerceAtLeast(0) else minOf(preferredPanel, (bound - raise).coerceAtLeast(0))
            if (childCount >= 1) {
                val keys = getChildAt(0)
                (keys as? ImeStrokePanel)?.applyKeyInset(draft?.insetDp)
                if (keys.layoutParams.height != panel) keys.layoutParams = LayoutParams(LayoutParams.MATCH_PARENT, panel)
            }
            if (childCount >= 2) {
                val service = context as? OpenLessImeService
                val bottomColor = ImeSurfaceBackground.bottomColor(getChildAt(0), service?.keyboardPalette() ?: ImePalette.resolve(false))
                if (navigationColor != bottomColor) {
                    service?.window?.window?.let { ImeNavigationBar.sync(it, bottomColor) }
                    navigationColor = bottomColor
                }
                val spacer = getChildAt(1)
                spacer.setBackgroundColor(bottomColor)
                if (spacer.layoutParams.height != raise) spacer.layoutParams = LayoutParams(LayoutParams.MATCH_PARENT, raise)
                spacer.visibility = if (raise > 0) View.VISIBLE else View.GONE
            }
            val exactHeightSpec = android.view.View.MeasureSpec.makeMeasureSpec(
                panel + raise,
                android.view.View.MeasureSpec.EXACTLY,
            )
            super.onMeasure(widthMeasureSpec, exactHeightSpec)
        }
    }

    /**
     * The draft box's own InputConnection, with key events turned into text
     * edits. The IME window never has window focus, and the framework drops
     * key events dispatched to an unfocused window — so Return, Backspace and
     * the cursor keys sent through sendKeyEvent() would silently do nothing.
     */
    private class DraftConnection(
        target: android.view.inputmethod.InputConnection,
        private val edit: android.widget.EditText,
    ) : android.view.inputmethod.InputConnectionWrapper(target, true) {
        private fun deleteGraphemes(before: Int, after: Int): Boolean {
            val text = edit.text
            var start = ImeSelectionPolicy.floor(text, minOf(edit.selectionStart, edit.selectionEnd))
            var end = ImeSelectionPolicy.ceil(text, maxOf(edit.selectionStart, edit.selectionEnd))
            if (start == end) {
                repeat(before.coerceIn(0, text.length)) { start = ImeSelectionPolicy.move(text, start, -1) }
                repeat(after.coerceIn(0, text.length)) { end = ImeSelectionPolicy.move(text, end, 1) }
            }
            edit.setSelection(start, end)
            return super.commitText("", 1)
        }

        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
            if (edit.selectionStart != edit.selectionEnd) {
                val value = edit.text
                edit.setSelection(ImeSelectionPolicy.floor(value, minOf(edit.selectionStart, edit.selectionEnd)),
                    ImeSelectionPolicy.ceil(value, maxOf(edit.selectionStart, edit.selectionEnd)))
            }
            return super.commitText(text, newCursorPosition)
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            val text = edit.text
            val start = minOf(edit.selectionStart, edit.selectionEnd).coerceAtLeast(0)
            val end = maxOf(edit.selectionStart, edit.selectionEnd).coerceAtLeast(0)
            edit.setSelection(ImeSelectionPolicy.floor(text, (start - beforeLength.coerceAtLeast(0)).coerceAtLeast(0)),
                ImeSelectionPolicy.ceil(text, (end.toLong() + afterLength.coerceAtLeast(0)).coerceAtMost(text.length.toLong()).toInt()))
            return super.commitText("", 1)
        }
        override fun deleteSurroundingTextInCodePoints(beforeLength: Int, afterLength: Int): Boolean =
            deleteGraphemes(beforeLength, afterLength)

        override fun sendKeyEvent(event: android.view.KeyEvent): Boolean {
            if (event.action != android.view.KeyEvent.ACTION_DOWN) return true
            val text = edit.text
            val start = minOf(edit.selectionStart, edit.selectionEnd).coerceAtLeast(0)
            val end = maxOf(edit.selectionStart, edit.selectionEnd).coerceAtLeast(0)
            val layout = edit.layout
            when (event.keyCode) {
                android.view.KeyEvent.KEYCODE_ENTER, android.view.KeyEvent.KEYCODE_NUMPAD_ENTER -> commitText("\n", 1)
                android.view.KeyEvent.KEYCODE_DEL -> deleteGraphemes(1, 0)
                android.view.KeyEvent.KEYCODE_FORWARD_DEL -> deleteGraphemes(0, 1)
                android.view.KeyEvent.KEYCODE_DPAD_LEFT, android.view.KeyEvent.KEYCODE_DPAD_RIGHT -> {
                    val direction = if (event.keyCode == android.view.KeyEvent.KEYCODE_DPAD_LEFT) -1 else 1
                    if (event.isShiftPressed) {
                        val anchor = edit.selectionStart.coerceAtLeast(0)
                        edit.setSelection(ImeSelectionPolicy.floor(text, anchor), ImeSelectionPolicy.move(text, edit.selectionEnd, direction))
                    } else edit.setSelection(if (start != end) {
                        if (direction < 0) ImeSelectionPolicy.floor(text, start) else ImeSelectionPolicy.ceil(text, end)
                    } else ImeSelectionPolicy.move(text, start, direction))
                }
                android.view.KeyEvent.KEYCODE_DPAD_UP -> if (layout != null) android.text.Selection.moveUp(text, layout)
                android.view.KeyEvent.KEYCODE_DPAD_DOWN -> if (layout != null) android.text.Selection.moveDown(text, layout)
                android.view.KeyEvent.KEYCODE_MOVE_HOME -> if (layout != null) android.text.Selection.moveToLeftEdge(text, layout)
                android.view.KeyEvent.KEYCODE_MOVE_END -> if (layout != null) android.text.Selection.moveToRightEdge(text, layout)
                else -> {
                    val codePoint = event.unicodeChar
                    if (codePoint != 0 && !Character.isISOControl(codePoint)) commitText(String(Character.toChars(codePoint)), 1)
                }
            }
            // Vertical/home/end movement may land inside a cluster on older OEM layouts.
            if (edit.selectionStart >= 0 && edit.selectionEnd >= 0) {
                edit.setSelection(ImeSelectionPolicy.floor(text, edit.selectionStart), ImeSelectionPolicy.ceil(text, edit.selectionEnd))
            }
            return true
        }

        // A multi-line draft has no editor action; the action key is a line break.
        override fun performEditorAction(actionCode: Int): Boolean = commitText("\n", 1)
    }

    companion object {
        private val nextImeRequest = java.util.concurrent.atomic.AtomicLong()
        const val PREF_KEYBOARD_HEIGHT_DP = "keyboard_height_dp"
        const val DEFAULT_KEYBOARD_HEIGHT_DP = 300
        const val MIN_KEYBOARD_HEIGHT_DP = 220
        const val MAX_KEYBOARD_HEIGHT_DP = 420
        const val PREF_KEYBOARD_RAISE_DP = "keyboard_raise_dp"
        const val DEFAULT_KEYBOARD_RAISE_DP = 0
        const val MIN_KEYBOARD_RAISE_DP = 0
        const val MAX_KEYBOARD_RAISE_DP = 120

        fun panelHeightDp(context: android.content.Context): Int {
            return context.getSharedPreferences("openless_ime_ui", android.content.Context.MODE_PRIVATE)
                .getInt(PREF_KEYBOARD_HEIGHT_DP, DEFAULT_KEYBOARD_HEIGHT_DP)
                .coerceIn(MIN_KEYBOARD_HEIGHT_DP, MAX_KEYBOARD_HEIGHT_DP)
        }

        fun panelHeightPx(context: android.content.Context): Int {
            return (panelHeightDp(context) * context.resources.displayMetrics.density).toInt()
        }

        fun raiseHeightDp(context: android.content.Context): Int {
            return context.getSharedPreferences("openless_ime_ui", android.content.Context.MODE_PRIVATE)
                .getInt(PREF_KEYBOARD_RAISE_DP, DEFAULT_KEYBOARD_RAISE_DP)
                .coerceIn(MIN_KEYBOARD_RAISE_DP, MAX_KEYBOARD_RAISE_DP)
        }

        fun raiseHeightPx(context: android.content.Context): Int {
            return (raiseHeightDp(context) * context.resources.displayMetrics.density).toInt()
        }

        // OCR "润色后上屏" poll bounds: replaces the unbounded Audit-3 loop.
        const val OCR_POLISH_TIMEOUT_MS = 30_000L
        const val OCR_POLISH_POLL_MS = 100L
        // Photo-input commit deferral. Retry only while the original
        // editor ticket is still valid, then return control to the capture
        // card with the recognized selection intact.
        const val OCR_COMMIT_RETRY_MS = 200L
        const val OCR_COMMIT_MAX_RETRIES = 150
        private const val SILENCE_LEVEL_THRESHOLD = 0.02f
        private const val SILENCE_CHECK_DELAY_MS = 3000L
        private const val BACKEND_HEARTBEAT_INTERVAL_MS = 6000L
        // How long a transient confirmation (已上屏/已完成/已撤销) stays up
        // before settling back to "点击开始说话" — see scheduleRevertToIdle().
        private const val DONE_TO_IDLE_DELAY_MS = 2000L
        // quickNoteDictation()'s own "笔记已记录" confirmation — shorter
        // than DONE_TO_IDLE_DELAY_MS per product request, since there's no
        // undo/redo/edit row to give the user time to read (quick note
        // never inserts anything).
        private const val QUICK_NOTE_CONFIRMATION_DELAY_MS = 1000L
        // Not a hard "show exactly N" cap — the candidate bar is a
        // HorizontalScrollView (see buildEnglishCandidateBar()), so this
        // just bounds how many the provider bothers ranking/returning per
        // keystroke; comfortably more than can fit on screen at once so
        // scrolling actually reveals more real options.
        private const val ENGLISH_CANDIDATE_QUERY_LIMIT = 10
        private const val DOUBLE_SPACE_WINDOW_MS = 500L
        // Same hue family as OpenLessOverlayService's OverlayVisualState
        // (recording/processing), plus a light-green "ready" and an amber
        // "link issue" that overlay doesn't have.
        private val LINK_COLOR_READY = Color.rgb(134, 239, 172)
        // Ready, and the next dictation runs on the local model (asrRoute).
        private val LINK_COLOR_READY_LOCAL = Color.rgb(21, 128, 61)
        // Ready, local model and raw output: no usable polish channel or no network.
        private val LINK_COLOR_READY_LOCAL_RAW = Color.rgb(241, 245, 249)
        private val LINK_COLOR_RECORDING = Color.rgb(244, 63, 94)
        // Recording with rawModeArmed set (mic swipe-up: skip LLM polish on
        // stop) — distinct orange so glancing at the dot tells the two
        // recording states apart without reading any text.
        private val LINK_COLOR_RECORDING_RAW = Color.rgb(249, 115, 22)
        // Recording with quickNoteArmed set (mic swipe-left: end the
        // dictation and archive it as a standalone note instead of
        // inserting) — green, the same treatment LINK_COLOR_RECORDING_RAW
        // gets for its own swipe-up gesture.
        private val LINK_COLOR_QUICK_NOTE = Color.rgb(34, 197, 94)
        // Recording with cloudNoteArmed set (mic swipe-right: end the dictation
        // and POST the verbatim transcript to the configured webhook
        // instead of inserting anything) — red, the third accent alongside
        // LINK_COLOR_RECORDING_RAW's orange and LINK_COLOR_QUICK_NOTE's
        // green.
        private val LINK_COLOR_CLOUD_NOTE = Color.rgb(239, 68, 68)
        // How far on either side of the host caret an edited text's original is looked for.
        private const val HOST_SEARCH_REACH = 4000
        private val LINK_COLOR_PROCESSING = Color.rgb(56, 189, 248)
        private val LINK_COLOR_ISSUE = Color.rgb(250, 204, 21)
        // Ready is the state the indicator sits in almost all the time, so
        // its pulse is slower/gentler ("breathing") than the other, more
        // urgent states — which keep the original brisker cadence.
        private const val BACKEND_LINK_PULSE_DURATION_MS = 900L
        private const val BACKEND_LINK_READY_PULSE_DURATION_MS = 1800L

        @Volatile
        private var lastHeartbeatElapsedRealtime = 0L
        @Volatile
        private var lastHeartbeatReady: Boolean? = null

        /** Runtime/heartbeat state shown in native keyboard settings for diagnosis. */
        fun backendDebugSnapshot(): String {
            val service = activeInstance?.get()
                ?: return "ime=none heartbeat=none"
            val heartbeat = lastHeartbeatReady?.let { if (it) "ready" else "not-ready" } ?: "none"
            val ageMs = if (lastHeartbeatElapsedRealtime == 0L) {
                -1L
            } else {
                (android.os.SystemClock.elapsedRealtime() - lastHeartbeatElapsedRealtime).coerceAtLeast(0L)
            }
            return "ime=present recording=${service.recording} processing=${service.processing} " +
                "backend=${heartbeat} ageMs=$ageMs indicator=${service.backendLinkIndicator != null}"
        }

        /** IME gestures must never exclude the system navigation gestures. */
        fun excludeFromSystemGestures(view: View) {
            if (android.os.Build.VERSION.SDK_INT < android.os.Build.VERSION_CODES.Q) return
            view.systemGestureExclusionRects = emptyList()
        }

        @Volatile
        private var activeInstance: java.lang.ref.WeakReference<OpenLessImeService>? = null

        /**
         * Whether the input panel is actually on screen right now — checked by
         * OpenLessBackendWarmupActivity.launchWarmup() right before it steals
         * the foreground, so it knows afterward whether restoring the panel is
         * even meaningful (see requestInputPanelAfterWarmup()'s doc comment).
         */
        fun isInputPanelCurrentlyShown(): Boolean {
            val service = activeInstance?.get() ?: return false
            return service.isInputViewShown
        }

        /**
         * Re-open the IME after the one-time backend Activity gives focus
         * back — but only when there is still a real, keyboard-wanting field
         * focused at fire time. Without this check, a warmup silently
         * triggered by an unrelated onStartInput() (e.g. Camera/Dialer
         * momentarily focusing their own non-text-entry views) or by the
         * periodic backend heartbeat could force the panel open over
         * whatever app the user has since switched to — up to ~500ms after
         * the original trigger (120ms launch delay + 180ms self-background +
         * this call's own delay), plenty of time to have left the field, the
         * app, or even backgrounded to the home screen entirely. Callers are
         * additionally expected to only invoke this at all when the panel
         * was visible right before the warmup Activity took focus (see
         * isInputPanelCurrentlyShown()) — this is the second, independent
         * check against the state at the moment of firing.
         */
        fun requestInputPanelAfterWarmup(delayMs: Long = 260L) {
            val service = activeInstance?.get() ?: return
            android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
                if (activeInstance?.get() === service) {
                    val attribute = service.currentInputEditorInfo
                    if (attribute != null && attribute.inputType != InputType.TYPE_NULL) {
                        service.requestShowSelf(InputMethodManager.SHOW_IMPLICIT)
                    }
                }
            }, delayMs)
        }
    }
}
