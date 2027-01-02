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
    @Test fun toolbarCapRejectsAddsAndRemovingAllowsThemWithoutOverflow() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val prefs=c.getSharedPreferences("openless_ime_ui",0)
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{})
            c.setContentView(panel);layout(panel);tool(panel,"customize")
            fun draft() = ImeToolbarConfig.labels.keys.filter { panel.findViewWithTag<View>("ime-toolbar-slot-$it") != null }
            val visible=draft()
            assertEquals(ImeToolbarConfig.MAX_VISIBLE,visible.size)
            for (id in ImeToolbarConfig.labels.keys - visible.toSet()) {
                val option = panel.findViewWithTag<View>("ime-toolbar-option-$id")
                assertEquals("${ImeToolbarConfig.labels.getValue(id)}，工具栏已满，移除一项后可添加",option.contentDescription)
                assertTrue(option.performClick())
                assertTrue(all(panel).filterIsInstance<android.widget.TextView>().any { it.text == "工具栏已满，请先移除一项" })
                assertEquals(visible,draft())
            }
            panel.findViewWithTag<View>("ime-toolbar-delete-${visible.first()}").performClick()
            assertEquals(visible.drop(1),draft())
            val removed = visible.first()
            val option = panel.findViewWithTag<View>("ime-toolbar-option-$removed")
            assertTrue(option.isEnabled)
            assertEquals("${ImeToolbarConfig.labels.getValue(removed)}，点按添加",option.contentDescription)
            assertTrue(option.performClick())
            assertEquals(visible,draft())
            prefs.edit().putString("ime_toolbar_hidden","").apply()
            assertEquals(ImeToolbarConfig.MAX_VISIBLE,ImeToolbarConfig.visible(prefs).size)
        }
    }
    @Test fun toolsUseViewportPagesOfTwoRowsAndSingleHandDefaultsRight() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val routed = mutableListOf<String>()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{},onToolbarRoute={ routed += it })
            c.setContentView(panel);header.onTools?.invoke();layout(panel)
            val tools=panel.findViewWithTag<ViewGroup>("ime-tools-panel")
            val pager=tools.findViewWithTag<ImeToolPager>("ime-tool-pager")
            val scroll=all(tools).filterIsInstance<HorizontalScrollView>().single()
            val pages=scroll.getChildAt(0) as LinearLayout
            val commonPages = (ImeToolbarConfig.tools.size+7)/8
            assertEquals(commonPages+2,pages.childCount)
            val seen = mutableListOf<String>()
            repeat(pages.childCount) { index ->
                pager.showPage(index,false);layout(panel)
                assertEquals(index,pager.selectedPage)
                assertEquals(index*scroll.width,scroll.scrollX)
                if (index >= commonPages) {
                    val prefix = if (index == commonPages) "ime-tools-input-" else "ime-tools-keyboard-form-"
                    val viewport = pages.getChildAt(index) as ViewGroup
                    assertEquals(scroll.width,viewport.width)
                    val grid = viewport.getChildAt(0) as ViewGroup
                    assertEquals(2,grid.childCount)
                    repeat(2) { assertEquals(4,(grid.getChildAt(it) as ViewGroup).childCount) }
                    assertTrue(all(grid).any { (it.tag as? String)?.startsWith(prefix) == true && it.isShown })
                    return@repeat
                }
                val page=pager.findViewWithTag<LinearLayout>("ime-tool-page-$index")
                assertEquals(scroll.width,page.width)
                assertEquals(2,page.childCount)
                repeat(2) { rowIndex ->
                    val row = page.getChildAt(rowIndex) as ViewGroup
                    assertEquals(4,row.childCount)
                    assertTrue(row.height > 0)
                    assertTrue(row.top >= page.paddingTop && row.bottom <= page.height-page.paddingBottom)
                    if (rowIndex > 0) assertTrue(page.getChildAt(rowIndex-1).bottom <= row.top)
                    repeat(4) { column ->
                        val slot = row.getChildAt(column) as ViewGroup
                        assertTrue(slot.left >= 0 && slot.right <= row.width)
                        if (column > 0) assertTrue(row.getChildAt(column-1).right <= slot.left)
                        val itemIndex = index*8+rowIndex*4+column
                        assertEquals(if (itemIndex < ImeToolbarConfig.tools.size) 1 else 0,slot.childCount)
                        if (slot.childCount == 1) {
                            val tile = slot.getChildAt(0)
                            val id = ImeToolbarConfig.tools.keys.elementAt(itemIndex)
                            assertEquals("ime-toolbar-$id",tile.tag)
                            seen += id
                            assertTrue(tile.isShown && tile.isEnabled && tile.isClickable)
                            assertTrue(tile.width > 0 && tile.height > 0)
                            val bounds = android.graphics.Rect(0,0,tile.width,tile.height)
                            panel.offsetDescendantRectToMyCoords(tile,bounds)
                            assertTrue(bounds.left >= 0 && bounds.top >= 0 && bounds.right <= panel.width && bounds.bottom <= panel.height)
                            assertTrue(tile.performClick())
                            assertEquals(seen,routed)
                        }
                    }
                }
            }
            assertEquals(ImeToolbarConfig.tools.keys.toList(),seen)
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
