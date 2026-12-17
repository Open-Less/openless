package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.CheckBox
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImeRealDeviceFeedbackTest {
    private fun all(v:View):List<View> = listOf(v)+if(v is ViewGroup)(0 until v.childCount).flatMap{all(v.getChildAt(it))}else emptyList()
    private fun tool(panel:ImeTypingPanel,id:String) { ImeTypingPanel::class.java.getDeclaredMethod("openTool",String::class.java).apply{isAccessible=true}.invoke(panel,id) }
    private fun layout(v:View) { v.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));v.layout(0,0,1080,900) }
    @Test fun toolbarCapDisablesAddsAndRemovingReenablesThemWithoutOverflow() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val prefs=c.getSharedPreferences("openless_ime_ui",0)
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{})
            c.setContentView(panel);layout(panel);tool(panel,"customize")
            fun draft() = ImeToolbarConfig.labels.keys.filter { panel.findViewWithTag<View>("ime-toolbar-slot-$it") != null }
            repeat(20) {
                val visible=draft()
                all(panel).firstOrNull{it.tag?.toString()?.startsWith("ime-toolbar-option-")==true && it.tag.toString().removePrefix("ime-toolbar-option-") !in visible && it.isEnabled}?.performClick()
            }
            assertEquals(ImeToolbarConfig.MAX_VISIBLE,draft().size)
            val visible=draft()
            assertTrue(all(panel).filter{it.tag?.toString()?.startsWith("ime-toolbar-option-")==true && it.tag.toString().removePrefix("ime-toolbar-option-") !in visible}.all{!it.isEnabled})
            panel.findViewWithTag<View>("ime-toolbar-delete-${visible.first()}").performClick()
            assertTrue(panel.findViewWithTag<View>("ime-toolbar-option-${visible.first()}").isEnabled)
            prefs.edit().putString("ime_toolbar_hidden","").apply()
            assertEquals(ImeToolbarConfig.MAX_VISIBLE,ImeToolbarConfig.visible(prefs).size)
        }
    }
    @Test fun toolsUseViewportPagesOfTwoRowsAndSingleHandDefaultsRight() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{})
            c.setContentView(panel);header.onTools?.invoke();layout(panel)
            val tools=panel.findViewWithTag<ViewGroup>("ime-tools-panel")
            val pager=tools.findViewWithTag<ImeToolPager>("ime-tool-pager")
            val scroll=all(tools).filterIsInstance<HorizontalScrollView>().single()
            val pages=scroll.getChildAt(0) as LinearLayout
            assertEquals((ImeToolbarConfig.tools.size+7)/8,pages.childCount)
            repeat(pages.childCount) { index ->
                pager.showPage(index,false);layout(panel)
                val page=pager.findViewWithTag<LinearLayout>("ime-tool-page-$index")
                assertEquals(scroll.width,page.width)
                assertEquals(2,page.childCount)
                repeat(2) { row -> assertEquals(4,(page.getChildAt(row) as ViewGroup).childCount) }
            }
            assertFalse(scroll.isHorizontalScrollBarEnabled)
            tool(panel,"onehand");layout(panel)
            assertEquals("Right",c.getSharedPreferences("openless_ime_ui",0).getString("ime_keyboard_form",null))
            val controls=panel.findViewWithTag<ViewGroup>("ime-onehand-controls")
            assertEquals(View.VISIBLE,controls.visibility)
            controls.getChildAt(0).performClick()
            assertEquals("Left",c.getSharedPreferences("openless_ime_ui",0).getString("ime_keyboard_form",null))
            controls.getChildAt(1).performClick();assertEquals(View.GONE,controls.visibility)
        }
    }
    @Test fun floatingHasNoDedicatedHandleOrSettingsPopup() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{})
            c.setContentView(panel);layout(panel);tool(panel,"floating");layout(panel)
            assertNull(panel.findViewWithTag<View>("ime-floating-drag-handle"))
            assertTrue(panel.isFloatingForm)
            assertNull(panel.findViewWithTag<View>("ime-toolbar-editor"))
        }
    }
    @Test fun clipboardChipRequiresRealCopyNotificationAndExpiresOrDismisses() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        val panel=ImeTypingPanel(service,ImePalette.resolve(false),View(service),{},{},{false},{})
        val snapshot=ImeLiveSnapshot(org.json.JSONObject("""{"editor":"1","document_revision":"1","selection":{"start":0,"end":0},"field":"normal","verified":true,"composing_region":false,"document":""}"""),"","")
        val port=object:ImeLivePort {
            override fun capture()=java.util.concurrent.CompletableFuture.completedFuture<ImeLiveSnapshot?>(snapshot)
            override fun execute(grant:org.json.JSONObject,claim:(ImeLiveSnapshot)->Boolean)=java.util.concurrent.CompletableFuture.completedFuture(ImeLiveReceipt("not_applied",snapshot,""))
            override fun legacyBackspace()=java.util.concurrent.CompletableFuture.completedFuture(Unit)
        }
        val model=ImeLiveSession({_,_,_->"{\"ok\":true,\"response\":\"{\\\"events\\\":[]}\"}"},port,object:ImeLiveDecoder{override fun decode(raw:String)=java.util.concurrent.CompletableFuture.completedFuture(emptyList<String>())},{_,_,_->},{})
        fun field(name:String)=OpenLessImeService::class.java.getDeclaredField(name).apply{isAccessible=true}
        fun render()=OpenLessImeService::class.java.getDeclaredMethod("renderClipboardQuickChip").apply{isAccessible=true}.invoke(service)
        try {
            android.inputmethodservice.InputMethodService::class.java.getDeclaredField("mInputEditorInfo").apply{isAccessible=true}.set(service,android.view.inputmethod.EditorInfo().apply{inputType=android.text.InputType.TYPE_CLASS_TEXT})
            for(name in listOf("mIsInputViewShown","mDecorViewVisible")) android.inputmethodservice.InputMethodService::class.java.getDeclaredField(name).apply{isAccessible=true}.setBoolean(service,true)
            android.inputmethodservice.InputMethodService::class.java.getDeclaredField("mStartedInputConnection").apply{isAccessible=true}.set(service,android.view.inputmethod.BaseInputConnection(View(service),true))
            field("typingPanel").set(service,panel);field("liveIme").set(service,model)
            render();assertNull(panel.findViewWithTag<View>("ime-cand-quick-chip"))
            val clipboard=service.getSystemService(android.content.Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
            clipboard.setPrimaryClip(android.content.ClipData.newPlainText("copy","new content"))
            (field("clipboardHistoryListener").get(service) as android.content.ClipboardManager.OnPrimaryClipChangedListener).onPrimaryClipChanged()
            org.junit.Assert.assertEquals("new content", OpenLessClipboardHistory.load(service).first().text)
            assertNotNull(panel.findViewWithTag<View>("ime-cand-quick-chip"))
            clipboard.clearPrimaryClip()
            (field("clipboardHistoryListener").get(service) as android.content.ClipboardManager.OnPrimaryClipChangedListener).onPrimaryClipChanged()
            val retained=panel.findViewWithTag<View>("ime-cand-quick-chip")
            assertEquals(View.GONE,(retained.parent.parent as View).visibility)
            field("clipboardChangedAtMs").setLong(service,android.os.SystemClock.elapsedRealtime()-120_001)
            render();assertSame(retained,panel.findViewWithTag<View>("ime-cand-quick-chip"))
            assertEquals(View.GONE,(retained.parent.parent as View).visibility)
        } finally { model.close() }
    }
    @Test fun failedOverlayStopCanBeRetriedWithoutLosingSessionOwnership() {
        val binding=OverlayProducerBinding(CaptureProducerOwner(CaptureProducerSource.OVERLAY,1,1)){7}
        val session="00000000-0000-0000-0000-000000000001"
        binding.start();binding.started(7,session)
        assertNotNull(binding.end());assertTrue(binding.ending)
        binding.endRejected(6);assertTrue(binding.ending)
        binding.endRejected(7);assertFalse(binding.ending);assertTrue(binding.active)
        assertEquals(session,binding.end()?.sessionId)
        assertTrue(binding.terminal(7,session));assertFalse(binding.active)
    }
}
