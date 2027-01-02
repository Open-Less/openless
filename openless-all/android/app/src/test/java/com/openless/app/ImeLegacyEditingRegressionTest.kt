package com.openless.app

import android.app.Application
import android.inputmethodservice.InputMethodService
import android.text.Editable
import android.text.Selection
import android.text.SpannableStringBuilder
import android.text.InputType
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeLegacyEditingRegressionTest {
    private class Editor(service:OpenLessImeService, text:String):BaseInputConnection(View(service),true) {
        val document=SpannableStringBuilder(text).apply{Selection.setSelection(this,length)}
        var partial=false
        var composingWrites=0
        val commits = mutableListOf<String>()
        override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
            composingWrites++
            return super.setComposingText(text, newCursorPosition)
        }
        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
            commits += text.toString()
            return super.commitText(text, newCursorPosition)
        }
        override fun getEditable():Editable=document
        override fun getExtractedText(request:ExtractedTextRequest?,flags:Int)=ExtractedText().apply {
            text=android.text.SpannedString(document);startOffset=0;partialStartOffset=if(partial)0 else -1;partialEndOffset=-1
            selectionStart=Selection.getSelectionStart(document);selectionEnd=Selection.getSelectionEnd(document)
        }
    }
    private fun fixture(text:String, body:(OpenLessImeService,Editor)->Unit) {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        val editor=Editor(service,text)
        service.inputMode=OpenLessImeService.InputMode.ENGLISH
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,editor)
        InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply{isAccessible=true}.set(service,EditorInfo().apply{inputType=InputType.TYPE_CLASS_TEXT})
        body(service,editor)
    }
    private fun delete(service:OpenLessImeService,steps:Int,end:Boolean,recall:Boolean=false) =
        OpenLessImeService::class.java.getDeclaredMethod("legacyDeleteGesture",Int::class.javaPrimitiveType,Boolean::class.javaPrimitiveType,Boolean::class.javaPrimitiveType).apply{isAccessible=true}.invoke(service,steps,end,recall)
    private fun prepareEnglish(service:OpenLessImeService,word:String) {
        val cls=OpenLessImeService::class.java
        cls.getDeclaredField("learningMigrationComplete").apply{isAccessible=true}.setBoolean(service,true)
        (cls.getDeclaredField("englishComposingWord").apply{isAccessible=true}.get(service) as StringBuilder).append(word)
        cls.getDeclaredMethod("updateEnglishCandidates").apply{isAccessible=true}.invoke(service)
    }
    private fun chooseEnglish(service:OpenLessImeService) {
        OpenLessImeService::class.java.getDeclaredMethod("selectEnglishCandidate",String::class.java).apply{isAccessible=true}.invoke(service,"hello")
    }
    @Test fun handwritingCorrectionReplacesOneCodePointOnlyAtTheOriginalCursor() = fixture("前文") { service, editor ->
        service.getSharedPreferences("openless_ime_ui", 0).edit().putString("ime_keyboard_choice", "handwriting").commit()
        service.javaClass.getDeclaredField("latinInputMode").apply { isAccessible = true }
            .set(service, OpenLessImeService.LatinInputMode.PINYIN)
        val write = service.javaClass.getDeclaredMethod("writeInk", String::class.java).apply { isAccessible = true }
        @Suppress("UNCHECKED_CAST")
        fun ink(text: String) = write.invoke(service, text) as (String) -> Unit
        ink("𠀀")("你")
        assertEquals("前文你", editor.document.toString())
        val correct = ink("好")
        editor.setSelection(1, 1)
        correct("号")
        assertEquals("前文你好", editor.document.toString())
    }
    @Test fun englishCandidateCannotMigrateToANewCursorOrOnlyMatchAShortSuffix() = fixture("hel xx l") {service,editor ->
        editor.setSelection(3,3);prepareEnglish(service,"hel")
        editor.setSelection(8,8);chooseEnglish(service)
        assertEquals("hel xx l",editor.document.toString())
    }
    @Test fun englishCandidateRejectsChangedDocumentEvenWhenPrefixAndCursorMatch() = fixture("hel tail") {service,editor ->
        editor.setSelection(3,3);prepareEnglish(service,"hel")
        editor.document.replace(4,8,"edit");editor.setSelection(3,3);chooseEnglish(service)
        assertEquals("hel edit",editor.document.toString())
    }
    @Test fun englishCandidateRejectsSelectionAndNewConnection() = fixture("hel") {service,editor ->
        prepareEnglish(service,"hel");editor.setSelection(0,3);chooseEnglish(service)
        assertEquals("hel",editor.document.toString())
        editor.setSelection(3,3);prepareEnglish(service,"hel")
        val next=Editor(service,"hel")
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,next)
        chooseEnglish(service);assertEquals("hel",next.document.toString())
    }
    @Test fun anchoredEnglishCandidatePreservesOriginalCapitalization() = fixture("Hel") {service,editor ->
        prepareEnglish(service,"hel");chooseEnglish(service)
        assertEquals("Hello ",editor.document.toString())
    }
    @Test fun anchoredEnglishCandidateReplacesExactlyTheWholePrefix() = fixture("hel") {service,editor ->
        prepareEnglish(service,"hel");chooseEnglish(service)
        assertEquals("hello ",editor.document.toString())
    }
    @Test fun swipeEditsImmediatelyAndRestoresOnlyTheReversedSteps() = fixture("one two three") {service,editor ->
        assertEquals(true,delete(service,1,false))
        assertEquals("one two thre",editor.document.toString())
        delete(service,4,false);assertEquals("one two t",editor.document.toString())
        delete(service,2,false);assertEquals("one two thr",editor.document.toString())
        delete(service,2,true);assertEquals("one two thr",editor.document.toString())
    }
    @Test fun cancellingSwipeRestoresCursorWithoutDeletingOrRetainingAnOldAnchor() = fixture("one two three") {service,editor ->
        delete(service,2,false);delete(service,0,true,true)
        assertEquals("one two three",editor.document.toString())
        assertEquals(13,Selection.getSelectionStart(editor.document));assertEquals(13,Selection.getSelectionEnd(editor.document))
        editor.setSelection(3,3);delete(service,1,true)
        assertEquals("on two three",editor.document.toString())
    }
    @Test fun serviceToolAdmissionNeverMutatesPersistentNormalEngineConfiguration() = fixture("host") {service,_ ->
        val prefs=service.getSharedPreferences("openless_ime_ui",0)
        prefs.edit().clear().putBoolean("ime_actor_enabled",false).putString("ime_actor_pro","{\"scheme\":\"full\",\"translation\":false}").commit()
        // Isolate tool admission from ImeScriptPreference's lazy one-time
        // migration: the first read() after clear() persists the derived
        // ime_traditional_output (fallback: chineseScriptPreference). Compare
        // migration before/after, then snapshot: entering a tool must not
        // rewrite the already-migrated persistent configuration.
        val migrated=ImeScriptPreference.read(service)
        assertTrue(prefs.contains("ime_traditional_output"))
        assertTrue(prefs.getBoolean("ime_traditional_output",!migrated)==migrated)
        val original=prefs.all.toMap()
        val request=OpenLessImeService::class.java.getDeclaredMethod("requestTypingFeature",String::class.java).apply{isAccessible=true}
        for(tool in listOf("translation","handwriting","polish","traditional")) {
            request.invoke(service,tool)
            assertEquals(tool,original,prefs.all)
        }
    }
    @Test fun cancellingSwipeRestoresAnExistingReversedSelection() = fixture("one two three") {service,editor ->
        editor.setSelection(7,2)
        delete(service,2,false);delete(service,0,true,true)
        assertEquals("one two three",editor.document.toString())
        assertEquals(7,Selection.getSelectionStart(editor.document));assertEquals(2,Selection.getSelectionEnd(editor.document))
    }
    @Test fun emojiThroughRealPanelAndControllerCommitsCompositionBeforeLiteral() = fixture("") {service,editor ->
        val cls=OpenLessImeService::class.java
        val mode=cls.getDeclaredField("latinInputMode").apply{isAccessible=true}
        mode.set(service,mode.type.enumConstants.single{(it as Enum<*>).name=="PINYIN"})
        var input="ni";var commit=""
        val operations=java.util.Collections.synchronizedList(mutableListOf<String>())
        val controller=RimePinyinController(service,request={op,_,_->
            operations+=op
            when(op){"confirm"->{input="";commit="你"};"ack"->commit=""}
            org.json.JSONObject().put("session","fixture").put("input",input).put("preedit",input).put("commit",commit).put("candidates",org.json.JSONArray()).put("revision",1)
        },initialize={},ready={true},engineGeneration={1L})
        cls.getDeclaredField("rimePinyinController\$delegate").apply{isAccessible=true}.set(service,lazyOf(controller))
        val commitMethod=cls.getDeclaredMethod("commitPinyinText",String::class.java).apply{isAccessible=true}
        controller.bindDelivery{commitMethod.invoke(service,it) as ImePendingWrite.Outcome}
        val insert=cls.getDeclaredMethod("insertTypingLiteral",String::class.java).apply{isAccessible=true}
        val header=ImeKeyboardHeader(service,ImePalette.resolve(false),View(service),null,{},{},{},{})
        val panel=ImeTypingPanel(service,ImePalette.resolve(false),header,{},{},{false},{},onLiteral={insert.invoke(service,it) as Boolean})
        cls.getDeclaredField("typingPanel").apply{isAccessible=true}.set(service,panel)
        ImeTypingPanel::class.java.getDeclaredMethod("openTool",String::class.java).apply{isAccessible=true}.invoke(panel,"kaomoji")
        fun descendants(v:View):List<View> = listOf(v)+if(v is android.view.ViewGroup)(0 until v.childCount).flatMap{descendants(v.getChildAt(it))}else emptyList()
        descendants(panel).single{it.contentDescription=="输入 😀"}.performClick()
        val deadline=System.nanoTime()+java.util.concurrent.TimeUnit.SECONDS.toNanos(5)
        while(editor.document.toString()!="你😀" && System.nanoTime()<deadline) {
            org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
            Thread.yield()
        }
        org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        assertEquals("你😀",editor.document.toString())
        assertTrue(operations.indexOf("confirm")<operations.indexOf("ack"))
        assertEquals(listOf("你", "😀"), editor.commits)
        assertEquals(0, editor.composingWrites)
        assertEquals(-1,BaseInputConnection.getComposingSpanStart(editor.document))
        assertTrue(controller.isEmpty())
        controller.shutdown()
    }
    private fun withPinyin(service: OpenLessImeService, body: (RimePinyinController) -> Unit) {
        val cls = OpenLessImeService::class.java
        val mode = cls.getDeclaredField("latinInputMode").apply { isAccessible = true }
        mode.set(service, mode.type.enumConstants.single { (it as Enum<*>).name == "PINYIN" })
        var raw = ""
        var pending = ""
        val controller = RimePinyinController(service, request = { op, _, arg ->
            when (op) {
                "key" -> when (arg.toInt()) {
                    65288 -> raw = raw.dropLast(1)
                    32 -> { raw = ""; pending = "你" }
                    else -> raw += arg.toInt().toChar()
                }
                "select_absolute" -> { raw = ""; pending = "你" }
                "clear", "destroy" -> raw = ""
                "ack" -> pending = ""
            }
            org.json.JSONObject().put("session", "fixture").put("input", raw).put("preedit", raw)
                .put("commit", pending).put("revision", 1)
                .put("candidates", org.json.JSONArray(if (raw.isNotEmpty()) listOf("你") else emptyList<String>()))
        }, initialize = {}, ready = { true }, engineGeneration = { 1L })
        cls.getDeclaredField("rimePinyinController\$delegate").apply { isAccessible = true }.set(service, lazyOf(controller))
        val commit = cls.getDeclaredMethod("commitPinyinText", String::class.java).apply { isAccessible = true }
        controller.bindDelivery { commit.invoke(service, it) as ImePendingWrite.Outcome }
        try { body(controller) } finally { controller.shutdown() }
    }

    private fun type(service: OpenLessImeService, action: ImeKeyAction) {
        OpenLessImeService::class.java.getDeclaredMethod("handleTypingAction", ImeKeyAction::class.java)
            .apply { isAccessible = true }.invoke(service, action)
    }

    @Test fun pinyinShiftLocksUntilTappedAgain() = fixture("") { service, editor ->
        withPinyin(service) { controller ->
            type(service, ImeKeyAction.Shift)
            type(service, ImeKeyAction.Text("a"))
            type(service, ImeKeyAction.Text("B"))
            assertEquals(listOf("A", "B"), editor.commits)
            assertFalse(controller.hasCompositionWork())
            type(service, ImeKeyAction.Shift)
            type(service, ImeKeyAction.Text("n"))
            await("pinyin resumed") { controller.currentEncoding() == "n" }
            assertEquals("AB", editor.document.toString())
        }
    }

    @Test fun englishShiftAndImmediateWordReplacement() = fixture("") { service, editor ->
        prepareEnglish(service, "")
        service.getSharedPreferences("openless_ime_ui", 0).edit().putBoolean("ime_shift_lock", true).commit()
        val shift = service.javaClass.getDeclaredField("shiftState").apply { isAccessible = true }
        fun letter(key: String) {
            val state = when (shift.get(service).toString()) {
                "OFF" -> ImeLetterCase.LOWER
                "SHIFT_ONCE" -> ImeLetterCase.SHIFT
                else -> ImeLetterCase.CAPS_LOCK
            }
            val keys = ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, state, "Enter")
            type(service, keys.flatten().single { it.label.equals(key, true) }.action)
        }
        type(service, ImeKeyAction.Shift)
        letter("h"); assertEquals("H", editor.document.toString())
        letter("e"); letter("l")
        assertEquals(listOf("H", "e", "l"), editor.commits)
        chooseEnglish(service)
        assertEquals("Hello ", editor.document.toString())
        repeat(2) { type(service, ImeKeyAction.Shift) }
        letter("a"); letter("b")
        type(service, ImeKeyAction.Shift)
        letter("c")
        assertEquals("Hello ABc", editor.document.toString())
        assertEquals(0, editor.composingWrites)
    }

    private fun await(description: String, ready: () -> Boolean) {
        val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
        val deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(5)
        while (!ready() && System.nanoTime() < deadline) {
            main.idleFor(java.time.Duration.ofMillis(17))
            Thread.yield()
        }
        main.idleFor(java.time.Duration.ofMillis(17))
        assertTrue(description, ready())
    }

    @Test fun lastPinyinBackspaceNeverDeletesTheHostSelection() = fixture("正文") { service, editor ->
        withPinyin(service) { controller ->
            editor.setSelection(0, 2)
            type(service, ImeKeyAction.Text("n"))
            await("first letter decoded") { controller.currentEncoding() == "n" }
            assertEquals("正文", editor.getSelectedText(0).toString())
            assertEquals(-1, BaseInputConnection.getComposingSpanStart(editor.document))
            type(service, ImeKeyAction.Backspace)
            await("last letter removed") { controller.isEmpty() }
            assertEquals("正文", editor.getSelectedText(0).toString())
            assertEquals(0, editor.composingWrites)
            assertTrue(editor.commits.isEmpty())
        }
    }

    @Test fun candidateSpaceAndEnterWriteOnlyTheirConfirmedOutput() = fixture("") { service, editor ->
        withPinyin(service) { controller ->
            Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
                val context = owner.get()
                val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
                OpenLessImeService::class.java.getDeclaredField("typingPanel").apply { isAccessible = true }.set(service, panel)
                owner.get().setContentView(panel)
                fun spell() {
                    type(service, ImeKeyAction.Text("n"))
                    await("pinyin is shown in the keyboard") {
                        panel.preeditHeadroom.findViewWithTag<View>("ime-preedit-pill").visibility == View.VISIBLE
                    }
                }
                spell()
                assertEquals("", editor.document.toString())
                assertTrue(panel.findViewWithTag<View>("ime-cand-0").performClick())
                await("candidate tap committed") { controller.isEmpty() && editor.commits.size == 1 }
                spell(); type(service, ImeKeyAction.Space)
                await("space committed") { controller.isEmpty() && editor.commits.size == 2 }
                spell(); type(service, ImeKeyAction.Enter)
                await("enter committed raw spelling") { controller.isEmpty() && editor.commits.size == 3 }
                assertEquals(listOf("你", "你", "n"), editor.commits)
                assertEquals("你你n", editor.document.toString())
                assertEquals(0, editor.composingWrites)
            }
        }
    }

    @Test fun pendingSpellingClearsWithoutExtractedTextAndDoesNotLeakOnHideOrEditorSwitch() = fixture("正文") { service, editor ->
        withPinyin(service) { controller ->
            editor.partial = true
            type(service, ImeKeyAction.Text("n"))
            clearLease(service)()
            await("queued spelling discarded") { !controller.hasCompositionWork() }
            assertEquals("正文", editor.document.toString())
            type(service, ImeKeyAction.Text("n"))
            await("draft before hide") { controller.currentEncoding() == "n" }
            service.onFinishInputView(false)
            assertTrue(controller.isEmpty())
            type(service, ImeKeyAction.Text("n"))
            await("draft before focus change") { controller.currentEncoding() == "n" }
            val replacement = Editor(service, "新正文").apply { setSelection(1, 3) }
            InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply { isAccessible = true }.set(service, replacement)
            service.onStartInput(EditorInfo().apply { inputType = InputType.TYPE_CLASS_TEXT; fieldId = 2 }, false)
            assertTrue(controller.isEmpty())
            assertEquals("正文", editor.document.toString())
            assertEquals("正文", replacement.getSelectedText(0).toString())
            for (target in listOf(editor, replacement)) {
                assertEquals(0, target.composingWrites)
                assertTrue(target.commits.isEmpty())
            }
        }
    }
    @Test fun wordSwipeNeverSplitsASupplementaryUnicodeCharacter() = fixture("one 😀") {service,editor ->
        delete(service,1,false);assertEquals("one ",editor.document.toString())
        delete(service,0,false);assertEquals("one 😀",editor.document.toString())
        delete(service,1,true);assertEquals("one ",editor.document.toString())
    }
    @Test fun lateSwipeReleaseNeverDeletesOrCollapsesSelectionInANewEditor() = fixture("one two three") {service,original ->
        delete(service,2,false)
        val replacement=Editor(service,"keep this").apply{setSelection(1,4)}
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,replacement)
        delete(service,2,false);delete(service,2,true)
        assertEquals("keep this",replacement.document.toString())
        assertEquals(1,Selection.getSelectionStart(replacement.document));assertEquals(4,Selection.getSelectionEnd(replacement.document))
        assertEquals("one two thr",original.document.toString())
    }
    @Test fun externalDocumentChangeRevokesTheEntireHeldSwipeNotJustItsNextMove() = fixture("one two three") {service,editor ->
        delete(service,1,false);editor.document.append(" changed")
        delete(service,2,false);delete(service,2,true)
        assertEquals("one two thre changed",editor.document.toString())
    }
    @Suppress("UNCHECKED_CAST")
    private fun clearLease(service: OpenLessImeService): () -> Unit =
        OpenLessImeService::class.java.getDeclaredMethod("acquireTypingClear").apply { isAccessible=true }.invoke(service) as () -> Unit

    @Test fun clearGestureRejectsBodyChangedAfterDown() = fixture("original") { service,editor ->
        val clear=clearLease(service);editor.document.append(" new");clear()
        assertEquals("original new",editor.document.toString())
    }
    @Test fun clearGestureNeverDeletesForeignImmutableComposingSpan() = fixture("composing") { service,editor ->
        BaseInputConnection.setComposingSpans(editor.document)
        val clear=clearLease(service);clear();assertEquals("composing",editor.document.toString())
    }
    @Test fun clearGestureRejectsExternalSelectionAfterDown() = fixture("original") { service,editor ->
        val clear=clearLease(service);Selection.setSelection(editor.document,1,3);clear()
        assertEquals("original",editor.document.toString());assertEquals(1,Selection.getSelectionStart(editor.document))
    }
    @Test fun clearGestureRejectsSwitchToAnotherConnection() = fixture("original") { service,editor ->
        val clear=clearLease(service);val next=Editor(service,"new editor")
        InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,next)
        clear();assertEquals("original",editor.document.toString());assertEquals("new editor",next.document.toString())
    }
    @Test fun clearGestureRejectsDocumentChangedAndRestoredWithNewRevision() = fixture("original") { service,editor ->
        val clear=clearLease(service)
        service.onUpdateExtractedText(1,ExtractedText().apply{text="external"})
        clear();assertEquals("original",editor.document.toString())
    }
    @Test fun clearGestureIsRevokedWhenInputViewFinishes() = fixture("original") { service,editor ->
        val clear=clearLease(service);service.onFinishInputView(false);clear()
        assertEquals("original",editor.document.toString())
    }
    @Test fun upSwipeClearsFullLegacyFieldButNeverTreatsPartialExtractionAsWholeDocument() = fixture("你好 world") {service,editor ->
        fun lease(): () -> Unit {
            @Suppress("UNCHECKED_CAST")
            return OpenLessImeService::class.java.getDeclaredMethod("acquireTypingClear").apply{isAccessible=true}.invoke(service) as () -> Unit
        }
        editor.partial=true;lease()();assertEquals("你好 world",editor.document.toString())
        editor.partial=false;val clear=lease();clear();clear();assertEquals("",editor.document.toString())
    }
}
