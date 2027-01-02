package com.openless.app

import android.app.Application
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.concurrent.CompletableFuture

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeBatchTwoStateTest {
    private fun field(o:Any,name:String):Any?=o.javaClass.getDeclaredField(name).apply{isAccessible=true}.get(o)
    private fun call(o:Any,name:String)=o.javaClass.getDeclaredMethod(name).apply{isAccessible=true}.invoke(o)
    private fun model()=ImeLiveSession({_,_,_->"{}"},object:ImeLivePort {
        override fun capture()=CompletableFuture.completedFuture<ImeLiveSnapshot?>(null)
        override fun execute(grant:org.json.JSONObject,claim:(ImeLiveSnapshot)->Boolean)=CompletableFuture.completedFuture(ImeLiveReceipt("not_applied",null,""))
        override fun legacyBackspace()=CompletableFuture.completedFuture(Unit)
    },object:ImeLiveDecoder {override fun decode(raw:String)=CompletableFuture.completedFuture(emptyList<String>())},{_,_,_->},{},proConfig="{\"translation\":true,\"ai_panel\":true}")
    @Test fun extensionsKeepCandidatesClickableAndRendererDetachDoesNotExitTool() {
        val c=Robolectric.buildService(OpenLessImeService::class.java).get()
        for(tool in listOf("translation","polish")) {
            var selected=0;var exits=0
            val model=model()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{},onRequestFeature={model},onExitFeature={exits++})
            panel.openTool(tool)
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好",{selected++})),"nihao","事务候选")
            panel.renderVoice("",false,false)
            panel.setClipboardSuggestion(null,{},{})
            assertEquals(View.VISIBLE,(field(panel,"candidateStrip") as View).visibility)
            @Suppress("UNCHECKED_CAST")
            val candidates=field(panel,"candidates") as List<ImeTypingPanel.Candidate>
            candidates.single().select();assertEquals(1,selected)
            val state=panel.presentation();panel.detachRenderer();panel.closeTransientUi()
            assertEquals(0,exits)
            val next=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{},onExitFeature={exits++})
            next.setStudioOwner(model);next.restorePresentation(state)
            assertTrue(next.presentation().feature);assertTrue(next.presentation().ai)
            next.closeTransientUi();assertEquals(1,exits)
            model.close()
        }
    }
    @Test fun positionOverlayIsRestoredWithoutReenteringTools() {
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { activity ->
            val c=activity.get()
            fun layout(v:View) {v.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(240,View.MeasureSpec.EXACTLY));v.layout(0,0,1080,240)}
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{})
            c.setContentView(panel,android.view.ViewGroup.LayoutParams(1080,240));call(panel,"showPositionEditor");layout(panel)
            val state=panel.presentation();assertTrue(state.position);assertEquals(0,state.scroll)
            val next=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{})
            c.setContentView(next,android.view.ViewGroup.LayoutParams(1080,240));next.restorePresentation(state);layout(next);shadowOf(Looper.getMainLooper()).idle()
            assertNotNull(next.findViewWithTag<View>("ime-position-height"))
            assertTrue(field(next,"localPanel") is ImeDockedPositionEditor)
        }
    }
    @Test fun realServiceRebuildKeepsPositionOverlayAndStoredDimensions() {
        val c=Robolectric.buildService(OpenLessImeService::class.java).get()
        c.inputMode=OpenLessImeService.InputMode.ENGLISH
        c.onCreateInputView()
        val old=field(c,"typingPanel") as ImeTypingPanel
        call(old,"showPositionEditor")
        c.getSharedPreferences("openless_ime_ui",0).edit().putInt("keyboard_height_dp",340).putInt("keyboard_raise_dp",24).commit()
        c.refreshInputView()
        val next=field(c,"typingPanel") as ImeTypingPanel
        assertNotSame(old,next)
        assertTrue(next.presentation().position)
        assertNotNull(next.findViewWithTag<View>("ime-position-height"))
        assertNotNull(next.findViewWithTag<View>("ime-position-raise"))
        assertEquals(340,OpenLessImeService.panelHeightDp(c))
        assertEquals(24,OpenLessImeService.raiseHeightDp(c))
    }
    @Test fun nonTypingHeaderRoutesCustomToolsThroughTheService() {
        for(mode in listOf(OpenLessImeService.InputMode.VOICE,OpenLessImeService.InputMode.STROKE,OpenLessImeService.InputMode.CLIPBOARD)) {
            val c=Robolectric.buildService(OpenLessImeService::class.java).get();c.inputMode=mode
            c.onCreateInputView()
            val header=c.buildKeyboardHeader() as ImeKeyboardHeader
            header.onToolbarAction!!.invoke("customize")
            assertEquals(OpenLessImeService.InputMode.ENGLISH,c.inputMode)
            val panel=field(c,"typingPanel") as ImeTypingPanel
            assertNotNull(panel.findViewWithTag<View>("ime-toolbar-editor"))
        }
    }
    @Test fun sameTargetRestartKeepsVerifiedActorButChangedConnectionDoesNot() {
        val c=Robolectric.buildService(OpenLessImeService::class.java).get()
        val info=android.view.inputmethod.EditorInfo().apply {packageName="fixture";fieldId=1;inputType=android.text.InputType.TYPE_CLASS_TEXT}
        val document=android.text.SpannableStringBuilder("host").apply{android.text.Selection.setSelection(this,length)}
        val editor=object:android.view.inputmethod.BaseInputConnection(View(c),true) {
            override fun getEditable():android.text.Editable=document
            override fun getExtractedText(request:android.view.inputmethod.ExtractedTextRequest?,flags:Int)=android.view.inputmethod.ExtractedText().apply {
                text=document;startOffset=0;partialStartOffset=-1;partialEndOffset=-1;selectionStart=4;selectionEnd=4
            }
        }
        val base=android.inputmethodservice.InputMethodService::class.java
        base.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(c,editor)
        base.getDeclaredField("mInputEditorInfo").apply{isAccessible=true}.set(c,info)
        val port=AndroidImeLivePort(editor,"1",{c.currentInputConnection===editor},{true})
        assertNotNull(port.readNow())
        val model=model()
        OpenLessImeService::class.java.getDeclaredField("liveIme").apply{isAccessible=true}.set(c,model)
        OpenLessImeService::class.java.getDeclaredField("liveImePort").apply{isAccessible=true}.set(c,port)
        c.onStartInput(info,true)
        assertSame(model,field(c,"liveIme"))
        base.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(c,android.view.inputmethod.BaseInputConnection(View(c),true))
        c.onStartInput(info,true)
        assertNull(field(c,"liveIme"))
        model.close()
    }
    @Test fun numberAndSymbolLayersStillRouteToolbarTools() {
        val c=Robolectric.buildService(OpenLessImeService::class.java).get()
        for(layer in listOf(ImeKeyboardLayer.NUMBERS,ImeKeyboardLayer.SYMBOLS)) {
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{})
            panel.renderKeyboard(layer,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            header.onToolbarAction!!.invoke("customize")
            assertNotNull(panel.findViewWithTag<View>("ime-toolbar-editor"))
        }
    }
    @Test fun globalScriptMigratesOnceAndRemovesPerEngineOverrides() {
        val c=Robolectric.buildService(OpenLessImeService::class.java).get()
        val p=c.getSharedPreferences("openless_ime_ui",0)
        p.edit().clear().putBoolean("stroke_traditional_output",true).putString("ime_actor_pro","{\"traditional\":false,\"t9\":true}").commit()
        assertTrue(ImeScriptPreference.read(c));assertFalse(p.contains("stroke_traditional_output"))
        assertFalse(org.json.JSONObject(p.getString("ime_actor_pro","{}")).has("traditional"))
        assertTrue(org.json.JSONObject(p.getString("ime_actor_pro","{}")).getBoolean("t9"))
        ImeScriptPreference.write(c,false);assertFalse(ImeScriptPreference.read(c))
        call(c,"restoreScriptPreference");assertEquals("汉语",c.outputScript("汉语"))
        c.onCreateInputView();c.toggleScriptPreference();assertEquals("漢語",c.outputScript("汉语"))
        assertTrue(ImeScriptPreference.read(c))
    }
    @Test fun pinyinKeepsShiftWhileIdleAndUsesSeparateLanguageSwitch() {
        val pinyin=ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.CAPS_LOCK,"Enter").flatten()
        assertEquals(ImeKeyAction.Shift,pinyin.single{it.id=="shift"}.action)
        assertEquals(1,pinyin.count{it.action==ImeKeyAction.Language})
        val english=ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.CAPS_LOCK,"Enter").flatten()
        assertEquals("⇪",english.single{it.action==ImeKeyAction.Shift}.label)
    }
    @Test fun keyOriginReleaseOnEmptySideCannotSwitchHandButRealSideTapCan() {
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { activity ->
            val c=activity.get();val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{})
            c.setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));panel.layout(0,0,1080,900)
            panel.setKeyboardForm(ImeKeyboardForm.Right)
            val body=field(panel,"body") as View
            val y=body.top+(body.height-128*c.resources.displayMetrics.density)/2f+32*c.resources.displayMetrics.density
            val side=panel.paddingLeft/2f
            fun touch(action:Int,x:Float) {MotionEvent.obtain(0,0,action,x,y,0).also{panel.dispatchTouchEvent(it);it.recycle()}}
            touch(MotionEvent.ACTION_DOWN,540f);touch(MotionEvent.ACTION_MOVE,side);touch(MotionEvent.ACTION_UP,side)
            assertEquals(ImeKeyboardForm.Right,field(panel,"keyboardForm"))
            touch(MotionEvent.ACTION_DOWN,side);touch(MotionEvent.ACTION_UP,side)
            assertEquals(ImeKeyboardForm.Left,field(panel,"keyboardForm"))
        }
    }
    @Test fun sideButtonsRequireOwnDownSamePointerSlopAndSameButton() {
        val g=ImeSideGesture(8f)
        assertNull(g.event(MotionEvent.ACTION_UP,0,0f,0f,0))
        g.down(0,0f,0f,0);assertEquals(0,g.event(MotionEvent.ACTION_UP,0,1f,1f,0))
        g.down(0,0f,0f,0);assertNull(g.event(MotionEvent.ACTION_UP,1,0f,0f,0))
        g.down(0,0f,0f,0);g.event(MotionEvent.ACTION_MOVE,0,20f,0f,0);assertNull(g.event(MotionEvent.ACTION_UP,0,0f,0f,0))
        g.down(0,0f,0f,0);g.event(MotionEvent.ACTION_POINTER_DOWN,1,0f,0f,0);assertNull(g.event(MotionEvent.ACTION_UP,0,0f,0f,0))
        g.down(0,0f,0f,0);assertNull(g.event(MotionEvent.ACTION_UP,0,0f,0f,1))
        g.down(0,0f,0f,0);g.event(MotionEvent.ACTION_CANCEL,0,0f,0f,0);assertNull(g.event(MotionEvent.ACTION_UP,0,0f,0f,0))
    }
}
