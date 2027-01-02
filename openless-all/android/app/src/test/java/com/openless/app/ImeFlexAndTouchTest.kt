package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Rect
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImeFlexAndTouchTest {
    private fun layout(v:View,h:Int=900) { v.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(h,View.MeasureSpec.EXACTLY));v.layout(0,0,1080,h) }
    private fun send(v:View,action:Int,x:Float,y:Float,time:Long=20) { MotionEvent.obtain(10,time,action,x,y,0).also { v.dispatchTouchEvent(it);it.recycle() } }
    private fun point(root:ViewGroup,v:View):Pair<Float,Float> { val r=Rect(0,0,v.width,v.height);root.offsetDescendantRectToMyCoords(v,r);return r.exactCenterX() to r.exactCenterY() }
    private fun panel(c:Activity,actions:MutableList<ImeKeyAction>,cursor:MutableList<Int> = mutableListOf()):ImeTypingPanel {
        c.getSharedPreferences("openless_ime_ui",0).edit().clear().apply()
        return ImeTypingPanel(c,ImePalette.resolve(false),ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{}),{actions.add(it)},{},{false},{},onCursorMove={cursor.add(it)}).also {
            c.setContentView(it,ViewGroup.LayoutParams(1080,900));shadowOf(Looper.getMainLooper()).idle();it.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false);layout(it)
        }
    }
    @Test fun dominantDirectionUsesDisplacementNotAnExclusiveMode() {
        assertEquals(ImeLetterTouchPolicy.Direction.CURSOR,ImeLetterTouchPolicy.direction(80f,-35f,18f,26f))
        assertEquals(ImeLetterTouchPolicy.Direction.SECONDARY,ImeLetterTouchPolicy.direction(35f,-80f,18f,26f))
        assertEquals(ImeLetterTouchPolicy.Direction.TAP,ImeLetterTouchPolicy.direction(10f,-8f,18f,26f))
        assertEquals(ImeLetterTouchPolicy.Direction.TAP,ImeLetterTouchPolicy.direction(10f,80f,18f,26f))
    }
    @Test fun normalTapLocksDownKeyAcrossNeighbourAndOutsideGrid() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions=mutableListOf<ImeKeyAction>();val p=panel(owner.get(),actions)
            val key=p.findViewWithTag<View>("ime-key-letters_r1_c1");val a=point(p,key)
            val b=point(p,p.findViewWithTag("ime-key-letters_r1_c2"))
            // Tiny boundary crossing remains below gesture slop.
            val x=(a.first+b.first)/2-2
            send(p,MotionEvent.ACTION_DOWN,x,a.second);send(p,MotionEvent.ACTION_MOVE,x+5,a.second);send(p,MotionEvent.ACTION_UP,x+5,a.second)
            assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("q")),actions)
        }
    }
    @Test fun upwardSwipeAndHorizontalCursorBothWorkOnSameLetter() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions=mutableListOf<ImeKeyAction>();val cursor=mutableListOf<Int>();val p=panel(owner.get(),actions,cursor)
            val a=point(p,p.findViewWithTag("ime-key-letters_r1_c1"))
            send(p,0,a.first,a.second);send(p,2,a.first+2,a.second-100);send(p,1,a.first+2,a.second-100)
            assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("1")),actions)
            actions.clear();send(p,0,a.first,a.second);send(p,2,a.first+60,a.second-2);send(p,2,a.first+100,a.second-2);send(p,1,a.first+100,a.second-2)
            assertTrue(actions.isEmpty());assertTrue(cursor.sum()>0)
        }
    }
    @Test fun acquiredSwipeCannotBeStolenByLaterHorizontalMove() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions=mutableListOf<ImeKeyAction>();val cursor=mutableListOf<Int>();val p=panel(owner.get(),actions,cursor)
            val a=point(p,p.findViewWithTag("ime-key-letters_r1_c1"))
            send(p,0,a.first,a.second);send(p,2,a.first,a.second-100);send(p,2,a.first+180,a.second-70);send(p,1,a.first+180,a.second-70)
            assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("1")),actions);assertTrue(cursor.isEmpty())
        }
    }
    @Test fun longPressShowsVariantsSlidesHighlightAndCommitsOnce() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions=mutableListOf<ImeKeyAction>();val p=panel(owner.get(),actions)
            val a=point(p,p.findViewWithTag("ime-key-letters_r2_c1"))
            send(p,0,a.first,a.second)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(600));layout(p)
            val bubble=p.findViewWithTag<LinearLayout>("ime-long-press-choices")
            assertEquals(View.VISIBLE,bubble.visibility);assertEquals(3,bubble.childCount)
            assertEquals("A",bubble.getChildAt(0).contentDescription)
            assertTrue(bubble.getChildAt(1).isSelected)
            assertEquals("a",bubble.getChildAt(2).contentDescription)
            val center=point(p,bubble.getChildAt(2))
            val target=(center.first+bubble.translationX) to center.second
            send(p,2,target.first,a.second,650);assertTrue("target=$target x=${bubble.x} w=${bubble.width} selected=${(0 until bubble.childCount).filter { bubble.getChildAt(it).isSelected }}",bubble.getChildAt(2).isSelected)
            send(p,1,target.first,a.second,660)
            assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("a")),actions);assertEquals(View.GONE,bubble.visibility)
        }
    }
    @Test fun longPressCancelNeverCommits() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions=mutableListOf<ImeKeyAction>();val p=panel(owner.get(),actions)
            val a=point(p,p.findViewWithTag("ime-key-letters_r1_c1"))
            send(p,0,a.first,a.second);shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(600));send(p,3,a.first,a.second)
            assertTrue(actions.isEmpty());assertEquals(View.GONE,p.findViewWithTag<View>("ime-long-press-choices").visibility)
        }
    }
    @Test fun candidateToolbarVisibilityTracksLetterSymbolAndNumberPages() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val p=panel(owner.get(),mutableListOf());p.submitCandidates(listOf(ImeTypingPanel.Candidate("你好",{})),"nihao");imePresentationFrame()
            assertEquals(View.GONE, p.findViewWithTag<View>("ime-toolbar-hide").visibility)
            val shortcuts=p.findViewWithTag<View>("ime-toolbar-fixed-slots")
            assertEquals(View.INVISIBLE,shortcuts.visibility)
            for(layer in listOf(ImeKeyboardLayer.SYMBOLS,ImeKeyboardLayer.NUMBERS)) {
                p.renderKeyboard(layer,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
                p.submitCandidates(listOf(ImeTypingPanel.Candidate("你好",{})),"nihao");imePresentationFrame()
                assertEquals(View.INVISIBLE,shortcuts.visibility)
                assertEquals(View.GONE,p.findViewWithTag<View>("ime-toolbar-hide").visibility)
                assertEquals(View.GONE, p.findViewWithTag<View>("ime-toolbar-more").visibility)
                assertEquals("OpenLess 工具",
                    p.findViewWithTag<View>("ime-toolbar-more").contentDescription)
            }
            p.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
            assertEquals(View.INVISIBLE,shortcuts.visibility)
        }
    }
    @Test fun floatingToolbarDragLiftsWholePanelAndPersistsAcrossRecreation() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val p=panel(c,mutableListOf());p.useFlexShell()
            c.getSharedPreferences("openless_ime_ui",0).edit().putString("ime_keyboard_form","Floating").apply()
            (p.parent as ViewGroup).removeView(p)
            val box=LinearLayout(c).apply { addView(p,LinearLayout.LayoutParams(-1,600)) }
            val shell=ImeFlexShell(c,box);c.setContentView(shell);layout(shell,1500)
            assertNull(shell.findViewWithTag<View>("ime-floating-drag-handle"))
            val a=point(shell,p.findViewWithTag("ime-toolbar-more"));val before=shell.touchBounds()
            send(shell,0,a.first,a.second);send(shell,2,a.first+30,a.second-200);send(shell,2,a.first+50,a.second-240);layout(shell,1500);send(shell,1,a.first+50,a.second-240)
            assertTrue(shell.touchBounds().bottom<before.bottom);assertTrue(shell.touchBounds().bottom<shell.height)
            val lift=c.getSharedPreferences("openless_ime_ui",0).getInt("ime_floating_y",0);assertTrue(lift>0)
            val restored=ImeFlexShell(c,View(c).apply { minimumHeight=600 });layout(restored,1500)
            assertEquals(shell.touchBounds().bottom,restored.touchBounds().bottom)
            assertFalse(shell.touchBounds().contains(0,0))
        }
    }
    @Test fun oneHandShellControlsApplyToStrokeWithoutInnerPadding() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val prefs=c.getSharedPreferences("openless_ime_ui",0)
            prefs.edit().clear().putString("ime_keyboard_form","Right").apply()
            val stroke=ImeStrokePanel(c,ImePalette.resolve(false),View(c),false,{},{},{})
            val shell=ImeFlexShell(c,stroke);c.setContentView(shell);layout(shell)
            assertEquals((1080*.78f).toInt(),stroke.width);assertTrue(stroke.left>0)
            val controls=shell.findViewWithTag<LinearLayout>("ime-shell-onehand-controls")
            controls.getChildAt(0).performClick();layout(shell);assertEquals(0,stroke.left)
            controls.getChildAt(1).performClick();layout(shell);assertEquals(1080,stroke.width);assertEquals(View.GONE,controls.visibility)
        }
    }
    @Test fun strokeToolbarPresentationActionsNeverSwitchInputMode() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        val mode=OpenLessImeService::class.java.getDeclaredField("inputMode").apply { isAccessible=true }
        val stroke=mode.type.enumConstants.first { (it as Enum<*>).name=="STROKE" };mode.set(service,stroke)
        val prefs=service.getSharedPreferences("openless_ime_ui",0);prefs.edit().clear().apply()
        service.routeToolbarAction("floating");assertEquals("Floating",prefs.getString("ime_keyboard_form",null));assertSame(stroke,mode.get(service))
        service.routeToolbarAction("onehand");assertEquals("Right",prefs.getString("ime_keyboard_form",null));assertSame(stroke,mode.get(service))
    }
    @Test fun strokeAndAllPagesUseServiceShellAndFloatingInsets() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        for(name in listOf("mInputFrame","mCandidatesFrame")) android.inputmethodservice.InputMethodService::class.java.getDeclaredField(name).apply { isAccessible=true }.set(service,android.widget.FrameLayout(service))
        service.getSharedPreferences("openless_ime_ui",0).edit().putString("ime_keyboard_form","Floating").putInt("ime_floating_y",120).apply()
        val wrap=OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise",View::class.java).apply { isAccessible=true }
        for(tag in listOf("stroke","qwerty","t9","symbols","emoji","tools","voice")) {
            val page=if(tag=="stroke") ImeStrokePanel(service,ImePalette.resolve(false),ImeKeyboardHeader(service,ImePalette.resolve(false),View(service),null,{},{},{},{}),false,{},{},{}) else View(service).apply { this.tag=tag }
            val shell=wrap.invoke(service,page) as ImeFlexShell
            layout(shell,1500);assertTrue(shell.floating);assertTrue(shell.touchBounds().bottom<shell.height)
            val inset=android.inputmethodservice.InputMethodService.Insets();service.onComputeInsets(inset)
            assertEquals(android.inputmethodservice.InputMethodService.Insets.TOUCHABLE_INSETS_REGION,inset.touchableInsets)
            assertEquals(shell.height,inset.contentTopInsets);assertFalse(inset.touchableRegion.contains(0,0))
        }
    }
}
