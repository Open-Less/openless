package com.openless.app

import android.app.Activity
import android.app.Application
import android.content.res.Configuration
import android.graphics.Rect
import android.view.MotionEvent
import android.view.View
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeRoundOnePresentationTest {
    private fun layout(v:View,w:Int=1080,h:Int=600) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(h,View.MeasureSpec.EXACTLY));v.layout(0,0,w,h)
    }
    @Test fun panelHundredOffersApplyOnceBeforeViewMappingAndDetachDiscardsPending() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{})
            c.setContentView(panel);imePresentationFrame();layout(panel)
            val before=panel.candidateApplyCount
            repeat(100) { panel.submitCandidates(listOf(ImeTypingPanel.Candidate("词$it",{})),"code$it") }
            assertEquals(before,panel.candidateApplyCount);imePresentationFrame()
            assertEquals(before+1,panel.candidateApplyCount)
            assertEquals("编辑拼音：code99",panel.findViewWithTag<TextView>("ime-cand-preedit").contentDescription)
            panel.submitCandidates(emptyList(),"late")
            c.setContentView(View(c));imePresentationFrame()
            assertEquals(before+1,panel.candidateApplyCount)
        }
    }
    private fun item(text:String,source:String="local",handle:Int=1,select:()->Unit={}): ImeCandidateStrip.Item =
        ImeCandidateStrip.Item(text,select,identity=ImeCandidateIdentity(text,source,"$source:$text",handle))
    @Test fun exposureKeepsFirstScreenOrderAndWidthsWhenCloudArrives() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val strip=ImeCandidateStrip(c,ImePalette.resolve(false),false)
            c.setContentView(strip);strip.submit(listOf(item("甲"),item("原本的第二项")),composition="c")
            imePresentationFrame();layout(strip,700,70)
            val first=strip.findViewWithTag<TextView>("ime-cand-0");val second=strip.findViewWithTag<TextView>("ime-cand-1")
            val widths=listOf(first.width,second.width)
            strip.submit(listOf(item("甲",handle=2),item("新建议","cloud"),item("原本的第二项",handle=2)),composition="c")
            imePresentationFrame();layout(strip,700,70)
            assertEquals("甲",first.text.toString());assertEquals("原本的第二项",second.text.toString())
            assertEquals(widths,listOf(first.width,second.width))
            assertEquals("新建议",strip.findViewWithTag<TextView>("ime-cand-2").text.toString())
        }
    }
    @Test fun withdrawnLocalRowImmediatelyYieldsToAuthorizedCloudRow() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val strip=ImeCandidateStrip(c,ImePalette.resolve(false),false);var local=0;var cloud=0
            c.setContentView(strip);strip.submit(listOf(item("同词",select={local++})),composition="c");imePresentationFrame()
            strip.submit(listOf(item("同词","cloud",2){cloud++}),composition="c");imePresentationFrame()
            assertNull(strip.findViewWithTag<View>("ime-cand-1"))
            val active = strip.findViewWithTag<View>("ime-cand-0")
            assertTrue(active.isEnabled && active.isClickable)
            active.performClick()
            assertEquals(0,local);assertEquals(1,cloud)
        }
    }
    private fun send(root: View, action: Int, x: Float, y: Float, elapsed: Long = 0) {
        val event = MotionEvent.obtain(100, 100 + elapsed, action, x, y, 0)
        try { assertTrue(root.dispatchTouchEvent(event)) } finally { event.recycle() }
    }
    private fun tap(root: android.view.ViewGroup, target: View) {
        val rect = android.graphics.Rect()
        target.getDrawingRect(rect)
        root.offsetDescendantRectToMyCoords(target, rect)
        assertTrue(target.isEnabled && target.isClickable && target.alpha == 1f)
        send(root, MotionEvent.ACTION_DOWN, rect.exactCenterX(), rect.exactCenterY())
        send(root, MotionEvent.ACTION_UP, rect.exactCenterX(), rect.exactCenterY(), 20)
    }
    @Test fun tapUsesRenewedHandleForSameIdentityAndNeverCommitsWithdrawnWord() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val strip = ImeCandidateStrip(c, ImePalette.resolve(false), false)
            c.setContentView(strip)
            val commits = mutableListOf<Int>()
            fun offer(text: String, handle: Int) {
                strip.submit(listOf(item(text, handle = handle) { commits += handle }), composition = "a", displayFrame = true)
            }
            offer("你", 1)
            for (handle in 2..3) {
                layout(strip, 420, 64)
                val rect = android.graphics.Rect()
                val target = strip.findViewWithTag<View>("ime-cand-0")
                target.getDrawingRect(rect)
                strip.offsetDescendantRectToMyCoords(target, rect)
                send(strip, MotionEvent.ACTION_DOWN, rect.exactCenterX(), rect.exactCenterY())
                offer(if (handle == 2) "你" else "好", handle)
                send(strip, MotionEvent.ACTION_UP, rect.exactCenterX(), rect.exactCenterY(), 20)
            }
            assertEquals(listOf(2), commits)
        }
    }

    @Test fun twoStepSelectionAppliesNextFrameAndCommitsWithoutGreySlots() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val strip = ImeCandidateStrip(c, ImePalette.resolve(false), false)
            c.setContentView(strip)
            val editor = android.widget.EditText(c)
            val connection = editor.onCreateInputConnection(android.view.inputmethod.EditorInfo())!!
            val last = item("好") {
                connection.commitText("你好", 1)
                strip.submit(emptyList(), displayFrame = true)
            }
            val first = item("你") {
                connection.setComposingText("你hao", 1)
                strip.submit(listOf(last), composition = "same", displayFrame = true)
            }
            strip.submit(listOf(first), composition = "same", displayFrame = true)
            layout(strip, 420, 64)
            tap(strip, strip.findViewWithTag("ime-cand-0"))
            assertEquals("你hao", editor.text.toString())
            layout(strip, 420, 64)
            val next = strip.findViewWithTag<TextView>("ime-cand-0")
            assertEquals("好", next.text.toString())
            tap(strip, next)
            assertEquals("你好", editor.text.toString())
        }
    }
    @Test fun floatingSwipeAndParentCancelReleaseLatestFrameBeforeNextTap() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            c.getSharedPreferences("openless_ime_ui", 0).edit().putString("ime_keyboard_form", "Floating").commit()
            val strip = ImeCandidateStrip(c, ImePalette.resolve(false), false)
            val body = android.widget.FrameLayout(c).apply { addView(strip, -1, 64) }
            val shell = ImeFlexShell(c, body)
            c.setContentView(shell)
            var selected = 0
            for (end in listOf(MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL)) {
                strip.submit(List(40) { item("旧词$it") { fail("obsolete candidate") } }, composition = "a", displayFrame = true)
                layout(shell, 480, 640)
                val bounds = shell.touchBounds()
                val x = bounds.exactCenterX()
                val y = bounds.top + 32f
                send(shell, MotionEvent.ACTION_DOWN, x, y)
                send(shell, MotionEvent.ACTION_MOVE, x - 50, y, 12)
                send(shell, MotionEvent.ACTION_MOVE, x - 120, y, 24)
                assertTrue(strip.findScroll().scrollX > 0)
                strip.submit(listOf(item("新词") { selected++ }), composition = "b", displayFrame = true)
                send(shell, end, x - 120, y, 32)
                layout(shell, 480, 640)
                assertEquals(bounds, shell.touchBounds())
                val fresh = strip.findViewWithTag<TextView>("ime-cand-0")
                assertEquals("新词", fresh.text.toString())
                tap(shell, fresh)
            }
            assertEquals(2, selected)
        }
    }
    private fun android.view.ViewGroup.findScroll() = (0 until childCount).map(::getChildAt).filterIsInstance<android.widget.HorizontalScrollView>().single()

    @Test fun candidateTypographyFollowsFontScaleNotSurfaceWidth() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            fun textSize(fontScale:Float,width:Int):Float {
                val config=Configuration(c.resources.configuration).apply{this.fontScale=fontScale}
                val scoped=c.createConfigurationContext(config)
                val strip=ImeCandidateStrip(scoped,ImePalette.resolve(false),false)
                c.setContentView(strip);layout(strip,width,80);strip.submit(listOf(item("候选")))
                imePresentationFrame();layout(strip,width,80)
                return strip.findViewWithTag<TextView>("ime-cand-0").textSize
            }
            val baseline=textSize(1f,1080);val narrow=textSize(1f,320)
            assertEquals(baseline,narrow,.01f)
            assertTrue(textSize(1.3f,320)>baseline*1.25f)
            assertTrue(textSize(2f,320)>baseline*1.9f)
        }
    }
    @Test fun geometryChangeCancelsNonTypingPageTouchBeforeOldUp() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();c.getSharedPreferences("openless_ime_ui",0).edit().clear().putString("ime_keyboard_form","Floating").commit()
            var clicks=0
            val content=android.widget.FrameLayout(c)
            content.addView(android.widget.Button(c).apply{setOnClickListener{clicks++}},android.widget.FrameLayout.LayoutParams(-1,-1))
            val shell=ImeFlexShell(c,content);c.setContentView(shell);imePresentationFrame();layout(shell,600,600)
            val bounds=shell.touchBounds();val down=MotionEvent.obtain(0,1,0,bounds.exactCenterX(),bounds.exactCenterY(),0)
            shell.dispatchTouchEvent(down);down.recycle();layout(shell,500,500)
            val up=MotionEvent.obtain(0,2,1,bounds.exactCenterX(),bounds.exactCenterY(),0);shell.dispatchTouchEvent(up);up.recycle()
            assertEquals(0,clicks)
        }
    }
    @Test fun serviceClipsFinalUnionsInDockedAndFloatingSafeDomain() {
        for (form in listOf("Normal","Floating")) Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val service=Robolectric.buildService(OpenLessImeService::class.java).get()
            c.getSharedPreferences("openless_ime_ui",0).edit().clear().putString("ime_keyboard_form",form).commit()
            val shell=ImeFlexShell(c,View(c).apply{minimumHeight=300});c.setContentView(shell);imePresentationFrame()
            shell.dispatchApplyWindowInsets(android.view.WindowInsets.Builder().setSystemWindowInsets(android.graphics.Insets.of(11,17,23,31)).setStableInsets(android.graphics.Insets.of(11,17,23,31)).build())
            layout(shell,600,600)
            OpenLessImeService::class.java.getDeclaredField("flexShell").apply{isAccessible=true}.set(service,shell)
            for(name in listOf("mInputFrame","mCandidatesFrame")) android.inputmethodservice.InputMethodService::class.java.getDeclaredField(name).apply{isAccessible=true}.set(service,android.widget.FrameLayout(service))
            // A presentation extension deliberately extends past every edge. Final clipping must win.
            val extension=android.widget.Button(c);extension.layout(-100,-100,2000,2000)
            OpenLessImeService::class.java.getDeclaredField("speechConfirm").apply{isAccessible=true}.set(service,extension)
            val result=android.inputmethodservice.InputMethodService.Insets();service.onComputeInsets(result)
            val outside=android.graphics.Region(result.touchableRegion)
            outside.op(shell.safeWindowBounds(),android.graphics.Region.Op.DIFFERENCE)
            assertTrue("$form leaked outside safe frame",outside.isEmpty)
            assertFalse(result.touchableRegion.isEmpty)
        }
    }
    @Test fun ordinaryPressAndReleaseDoNotRequestLayoutAfterGeometryWarmup() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();c.getSharedPreferences("openless_ime_ui",0).edit().clear().commit()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{},{},{false},{})
            c.setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            imePresentationFrame();layout(panel);imePresentationFrame();layout(panel)
            val key=panel.findViewWithTag<View>("ime-key-letters_r1_c1")
            val rect=Rect(0,0,key.width,key.height);panel.offsetDescendantRectToMyCoords(key,rect)
            for(action in listOf(MotionEvent.ACTION_DOWN,MotionEvent.ACTION_UP)) {
                val now=android.os.SystemClock.uptimeMillis()
                val e=MotionEvent.obtain(now,now,action,rect.exactCenterX(),rect.exactCenterY(),0)
                panel.dispatchTouchEvent(e);e.recycle()
                assertFalse("ordinary action $action requested layout",panel.isLayoutRequested)
            }
        }
    }
}
