package com.openless.app

import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.inputmethodservice.InputMethodService
import android.text.InputType
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImeD4SurfaceTest {
    private val service by lazy { Robolectric.buildService(OpenLessImeService::class.java).get() }
    private val palette = ImePalette.resolve(false)
    private val header by lazy { ImeKeyboardHeader(service,palette,View(service),null,{},{},{},{}) }
    private val panel by lazy { ImeTypingPanel(service,palette,header,{},{},{false},{}) }
    private var mathReads = 0
    private var styledPreview = false
    private var snapshotStart = -1
    private var snapshotEnd = -1
    private var finalWrites = 0
    private val connection by lazy { object : BaseInputConnection(View(service),true) {
        override fun getExtractedText(request: android.view.inputmethod.ExtractedTextRequest?, flags: Int): android.view.inputmethod.ExtractedText? {
            if (!styledPreview) return super.getExtractedText(request, flags)
            val body = checkNotNull(editable)
            return android.view.inputmethod.ExtractedText().apply {
                text = android.text.SpannedString(body)
                partialStartOffset = snapshotStart; partialEndOffset = snapshotEnd
                selectionStart = android.text.Selection.getSelectionStart(body)
                selectionEnd = android.text.Selection.getSelectionEnd(body)
            }
        }
        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
            finalWrites++
            return super.commitText(text, newCursorPosition)
        }
        override fun getTextBeforeCursor(length: Int, flags: Int): CharSequence? {
            if (length == ImeCalculation.LIMIT + 1) mathReads++
            return super.getTextBeforeCursor(length, flags)
        }
    } }
    private fun settleSelection() = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
        .idleFor(100, java.util.concurrent.TimeUnit.MILLISECONDS)
    private val clipboard by lazy { service.getSystemService(ClipboardManager::class.java)!! }
    private fun field(name:String) = OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible=true }
    private fun attach() {
        fun set(name:String, value:Any) = InputMethodService::class.java.getDeclaredField(name).apply { isAccessible=true }.set(service,value)
        set("mInputEditorInfo", EditorInfo().apply { inputType=InputType.TYPE_CLASS_TEXT })
        set("mIsInputViewShown",true); set("mDecorViewVisible",true)
        set("mStartedInputConnection",connection)
        field("typingPanel").set(service,panel)
    }
    private fun copy(value:String) {
        clipboard.setPrimaryClip(ClipData.newPlainText("copy",value))
        (field("clipboardHistoryListener").get(service) as ClipboardManager.OnPrimaryClipChangedListener).onPrimaryClipChanged()
    }
    private fun chip() = header.findViewWithTag<TextView>("ime-toolbar-clipboard-capsule")
    private fun refresh() = OpenLessImeService::class.java.getDeclaredMethod("refreshClipOffer").apply { isAccessible=true }.invoke(service)

    @Test fun hiddenCopySurvivesFocusAndPredictionButSuccessfulPasteConsumesIt() {
        attach()
        val shown = InputMethodService::class.java.getDeclaredField("mIsInputViewShown").apply { isAccessible=true }
        shown.setBoolean(service,false); copy("真实内容\n第二行"); assertNull(chip())
        shown.setBoolean(service,true); refresh()
        panel.submitCandidates(listOf(ImeTypingPanel.Candidate("联想",{})),null,displayFrame=true)
        panel.renderVoice("",false,false)
        val capsule = checkNotNull(chip())
        assertEquals("真实内容 第二行",capsule.text.toString())
        for (width in listOf(320,720,1080)) {
            header.measure(View.MeasureSpec.makeMeasureSpec(width,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(150,View.MeasureSpec.EXACTLY))
            header.layout(0,0,width,150)
            val logo = header.findViewWithTag<View>("ime-toolbar-more")
            assertEquals(View.VISIBLE,logo.visibility); assertTrue(capsule.left >= logo.right)
            assertEquals(View.GONE,header.findViewWithTag<View>("ime-toolbar-fixed-slots").visibility)
            assertTrue(capsule.width > logo.width)
        }
        capsule.performClick(); refresh(); assertNull(chip())
        assertEquals("真实内容\n第二行",connection.editable.toString())
    }

    @Test fun staleClipAndPasswordCannotPasteAndDraftTakesPriority() {
        attach(); copy("旧文本"); val old = checkNotNull(chip()); copy("新文本")
        old.performClick(); assertEquals("",connection.editable.toString())
        panel.submitCandidates(emptyList(),"ni",displayFrame=true); refresh(); assertNull(chip())
        panel.submitCandidates(emptyList(),null,displayFrame=true)
        service.currentInputEditorInfo.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        copy("不应预览"); assertNull(chip())
    }

    @Test fun symbolCategoryChangesKeysWithoutLeavingUntilReturn() {
        val actions = mutableListOf<ImeKeyAction>()
        val keyboard = ImeTypingPanel(service, palette, header, { actions.add(it) }, {}, { false }, {})
        keyboard.renderKeyboard(ImeKeyboardLayer.SYMBOLS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "回车", false)
        fun key(id: String) = checkNotNull(keyboard.findViewWithTag<TextView>("ime-key-$id"))
        assertTrue(key("symbol_more").performClick())
        fun control(tag: String) = checkNotNull(keyboard.findViewWithTag<TextView>("ime-symbol-$tag"))
        val math = control("tab-数学")
        assertEquals("符号分类：数学", math.contentDescription.toString())
        assertTrue(math.performClick())
        assertEquals("+", control("cell-0").text.toString())
        assertTrue(control("rail-3").performClick())
        assertTrue(actions.isEmpty())
        val back = key("symbol_return")
        assertEquals("返回字母键盘", back.contentDescription.toString())
        assertTrue(back.performClick())
        assertEquals(listOf(ImeKeyAction.ToggleNumbers), actions)
    }

    @Test fun symbolLockAndPageBoundariesRespectCommitResult() {
        val values = mutableListOf<String>()
        var backs = 0
        val more = ImeSymbolMorePanel(service, palette, { values.add(it); values.size > 1 }, { backs++ })
        fun control(tag: String) = checkNotNull(more.findViewWithTag<TextView>("ime-symbol-$tag"))
        assertFalse(control("rail-1").isEnabled)
        control("cell-0").performClick()
        assertEquals(0, backs)
        control("rail-0").performClick()
        control("rail-2").performClick()
        control("cell-0").performClick()
        assertEquals(0, backs)
        control("rail-1").performClick()
        control("rail-0").performClick()
        control("cell-0").performClick()
        assertEquals(listOf("×", "—", "×"), values)
        assertEquals(1, backs)
    }

    @Test fun selectionUpdatesCalculateAndBothChipsAppendOnlyTheMissingSuffix() {
        attach()
        for (id in listOf("ime-math-result", "ime-math-equation")) {
            val layer = if (id.endsWith("result")) ImeKeyboardLayer.NUMBERS else ImeKeyboardLayer.SYMBOLS
            panel.renderKeyboard(layer,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"回车",false)
            connection.editable!!.clear(); connection.commitText("12+34",1)
            val reads = mathReads
            repeat(30) { service.onUpdateSelection(0,0,5,5,-1,-1) }
            assertEquals(reads, mathReads)
            settleSelection()
            assertEquals(reads + 1, mathReads)
            val button = checkNotNull(header.findViewWithTag<TextView>(id))
            assertEquals(if(id.endsWith("result")) "=46" else "12+34=46", button.text)
            assertEquals(View.VISIBLE, (button.parent as View).visibility)
            assertNull(panel.findViewWithTag<View>("ime-symbol-shortcuts"))
            button.performClick(); button.performClick()
            assertEquals("12+34=46",connection.editable.toString())
        }
    }

    @Test fun changedEditorInvalidatesCalculationAndZeroDivisionClearsRow() {
        attach(); connection.commitText("100/4",1); service.onUpdateSelection(0,0,5,5,-1,-1)
        settleSelection()
        val result = header.findViewWithTag<TextView>("ime-math-result")
        assertEquals("=25", result.text)
        connection.deleteSurroundingText(1,0); connection.commitText("0",1)
        result.performClick(); assertEquals("100/0",connection.editable.toString())
        service.onUpdateSelection(5,5,5,5,-1,-1)
        settleSelection()
        assertNull(header.findViewWithTag<View>("ime-math-result"))
    }

    @Test fun partialFramesDoNotCommitAndOnlyOwnedFinalCommitsOnce() = checkVoiceFrames(false)
    @Test fun styledEditorReplacesPartialAndCommitsOnce() = checkVoiceFrames(true)
    @Test fun fullSnapshotWithDefaultEndAllowsPreview() {
        snapshotEnd = 0
        checkVoiceFrames(true)
    }
    @Test fun partialSnapshotNeverStartsPreview() {
        snapshotStart = 0; snapshotEnd = 0
        styledPreview = true
        val preview = ImeStreamingPreview(connection)
        preview.update(connection, "今天")
        assertEquals("", connection.editable.toString())
    }
    private fun checkVoiceFrames(styled: Boolean) {
        styledPreview = styled
        attach()
        field("imeRequestId").setLong(service,7L)
        field("activeImeOwner").set(service,ImeRequestOwner(0,7))
        field("imeSessionId").set(service,"ours")
        field("state").set(service,"speaking")
        service.recording = true
        val receive = OpenLessImeService::class.java.getDeclaredMethod("onImeSessionEvent",String::class.java).apply { isAccessible=true }
        fun event(kind:String,text:String,offset:Int=0,session:String="ours") {
            receive.invoke(service,org.json.JSONObject().put("requestId",7).put("sessionId",session)
                .put("kind",kind).put("text",text).put("offset",offset).toString())
        }
        event("partial","今天")
        assertEquals(if (styled) "今天" else "", connection.editable.toString())
        event("partial","天气",2); event("partial","外部",session="other")
        assertEquals("今天天气",panel.findViewWithTag<TextView>("ime-voice-message").text)
        assertEquals(if (styled) "今天天气" else "",connection.editable.toString())
        assertEquals(0, finalWrites)
        field("imeStopRequested").setBoolean(service,true)
        event("partial", "迟到")
        assertEquals(if (styled) "今天天气" else "",connection.editable.toString())
        event("completed","今天天气好吗"); event("completed","重复")
        assertEquals(1, finalWrites)
        assertEquals("今天天气好吗？",connection.editable.toString())
        assertEquals("",(field("transcript").get(service) as ImeTranscript).caption)
    }

    @Test fun heldVoiceShowsAndClearsCaptionWithoutWriting() {
        val sheet = ImeVoiceOverlay(service,palette)
        sheet.render("当前识别内容",true,false,0.4f,false,ImeVoiceSlide.Target.POLISH)
        val label=sheet.findViewWithTag<TextView>("ime-voice-message")
        assertEquals(View.VISIBLE,label.visibility); assertEquals("当前识别内容",label.text)
        sheet.render("",false,false,null,false,null)
        assertEquals(View.GONE,sheet.visibility); assertEquals("",label.text)
    }
}
