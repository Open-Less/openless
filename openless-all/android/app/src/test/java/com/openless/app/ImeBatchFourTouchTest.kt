package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Rect
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeBatchFourTouchTest {
    private class Fixture(val activity: Activity) {
        val actions=mutableListOf<ImeKeyAction>()
        val moves=mutableListOf<Int>()
        var feedback=0
        val prefs=activity.getSharedPreferences("openless_ime_ui",0)
        val panel: ImeTypingPanel
        var time=android.os.SystemClock.uptimeMillis()
        init {
            prefs.edit().clear().putBoolean("ime_letter_cursor",false).putInt("ime_hold_delay",250).commit()
            panel=ImeTypingPanel(activity,ImePalette.resolve(false),View(activity),{actions.add(it)},{feedback++},{false},{},
                onCursorMove={moves.add(it)},collectLetterTrace={true},onLetterTouch={_,_,_,_->false})
            activity.setContentView(panel,ViewGroup.LayoutParams(1080,900))
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            layout()
        }
        fun layout(w:Int=1080,h:Int=900) {
            panel.measure(View.MeasureSpec.makeMeasureSpec(w,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(h,View.MeasureSpec.EXACTLY));panel.layout(0,0,w,h)
        }
        fun point(id:String):Pair<Float,Float> {
            val key=panel.findViewWithTag<View>("ime-key-$id")
            val r=Rect(0,0,key.width,key.height);panel.offsetDescendantRectToMyCoords(key,r)
            return r.exactCenterX() to r.exactCenterY()
        }
        fun touch(action:Int,point:Pair<Float,Float>) {
            time+=10
            val event=MotionEvent.obtain(0,time,action,point.first,point.second,0)
            panel.dispatchTouchEvent(event);event.recycle()
        }
        fun multi(action:Int,ids:List<Int>,points:List<Pair<Float,Float>>) {
            val properties=ids.map{MotionEvent.PointerProperties().apply{id=it;toolType=MotionEvent.TOOL_TYPE_FINGER}}.toTypedArray()
            val coords=points.map{MotionEvent.PointerCoords().apply{x=it.first;y=it.second;pressure=1f;size=1f}}.toTypedArray()
            time+=10
            val e=MotionEvent.obtain(0,time,action,ids.size,properties,coords,0,0,1f,1f,0,0,0,0)
            panel.dispatchTouchEvent(e);e.recycle()
        }
    }
    private fun run(body:(Fixture)->Unit) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner->body(Fixture(owner.get())) }
    }
    @Test fun twoThumbsCancelBeforeReleaseProducesZeroText()=run { f ->
        val a=f.point("letters_r1_c1");val b=f.point("letters_r1_c2")
        f.multi(0,listOf(17),listOf(a));f.multi(5 or (1 shl 8),listOf(17,3),listOf(a,b))
        assertTrue(f.actions.isEmpty());f.multi(3,listOf(17,3),listOf(a,b));shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(700))
        assertTrue(f.actions.isEmpty())
    }
    @Test fun layoutResizeRevokesOldUpAndTimer()=run { f ->
        val a=f.point("letters_r1_c1");f.touch(0,a);f.layout(700,600);f.touch(1,a)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(700));assertTrue(f.actions.isEmpty())
    }
    @Test fun pageSwitchRevokesOldUp()=run { f ->
        val a=f.point("letters_r1_c1");f.touch(0,a)
        f.panel.renderKeyboard(ImeKeyboardLayer.NUMBERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
        f.layout();f.touch(1,a);assertTrue(f.actions.isEmpty())
    }
    @Test fun focusLossAndHideCancelWithoutTap()=run { f ->
        val a=f.point("letters_r1_c1");f.touch(0,a);f.panel.dispatchWindowFocusChanged(false);f.touch(1,a);assertTrue(f.actions.isEmpty())
        f.panel.dispatchWindowFocusChanged(true);f.touch(0,a);f.panel.visibility=View.GONE;f.panel.visibility=View.VISIBLE;f.touch(1,a);assertTrue(f.actions.isEmpty())
    }
    @Test fun swipeRetreatDoesNotSendOriginalLetter()=run { f ->
        val a=f.point("letters_r1_c1");f.touch(0,a);f.touch(2,a.first to a.second-90);f.touch(2,a);f.touch(1,a)
        assertTrue(f.actions.isEmpty());assertEquals(2,f.feedback)
    }
    @Test fun frozenPriorPublicationDoesNotRetargetCurrentPointer()=run { f ->
        f.prefs.edit().putString("ime_dynamic_hit_mode","BOUNDED").commit()
        val (layout,composition)=f.panel.touchFieldIdentity()
        val a=f.point("letters_r1_c1");val b=f.point("letters_r1_c2")
        val p=(a.first+b.first)/2+2 to a.second
        f.touch(0,p)
        assertTrue(f.panel.publishTouchPrior(layout,composition,mapOf("letters_r1_c1" to 1f,"letters_r1_c2" to .00001f)))
        f.touch(1,p);assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("w")),f.actions)
        f.actions.clear();f.touch(0,p);f.touch(1,p);assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("q")),f.actions)
    }
    @Test fun stalePriorRejectedAndShadowDoesNotModifyHit()=run { f ->
        val (layout,composition)=f.panel.touchFieldIdentity()
        assertFalse(f.panel.publishTouchPrior(layout+1,composition,mapOf("letters_r1_c1" to 1f)))
        val a=f.point("letters_r1_c1");val b=f.point("letters_r1_c2");val p=(a.first+b.first)/2+2 to a.second
        assertTrue(f.panel.publishTouchPrior(layout,composition,mapOf("letters_r1_c1" to 1f)))
        f.touch(0,p);f.touch(1,p);assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("w")),f.actions)
        assertEquals(1L,f.panel.touchShadowCounts().second)
        f.panel.submitCandidates(emptyList(),"new-prefix")
        assertFalse(f.panel.publishTouchPrior(layout,composition,mapOf("letters_r1_c1" to 1f)))
    }
    @Test fun sameKeySuppressedFingerCannotReleasePopupOwner()=run { f ->
        val a=f.point("letters_r1_c1")
        f.multi(0,listOf(17),listOf(a));shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
        f.multi(5 or (1 shl 8),listOf(17,3),listOf(a,a))
        f.multi(6 or (1 shl 8),listOf(17,3),listOf(a,a))
        assertEquals(View.VISIBLE,f.panel.findViewWithTag<View>("ime-long-press-choices").visibility)
        assertTrue(f.panel.findViewWithTag<View>("ime-key-letters_r1_c1").isPressed)
        f.multi(1,listOf(17),listOf(a));assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("1")),f.actions)
    }
    @Test fun ownerFirstReleaseAndPointerIdReuseNeverPromotesSuppressedFinger()=run { f ->
        val a=f.point("letters_r1_c1")
        f.multi(0,listOf(17),listOf(a));shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
        f.multi(5 or (1 shl 8),listOf(17,3),listOf(a,a));f.multi(6,listOf(17,3),listOf(a,a))
        f.multi(1,listOf(3),listOf(a));assertEquals(1,f.actions.size)
        f.multi(0,listOf(3),listOf(a));f.multi(1,listOf(3),listOf(a))
        assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("1"),ImeKeyAction.Text("q")),f.actions)
    }
    @Test fun splitGapFirstFingerPreventsSecondFingerPopupEvenAfterGapUp()=run { f ->
        f.prefs.edit().putString("ime_keyboard_form","Split").commit()
        f.panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false);f.layout()
        val a=f.point("letters_r1_c1");val gap=540f to a.second
        f.multi(0,listOf(17),listOf(gap));f.multi(5 or (1 shl 8),listOf(17,3),listOf(gap,a))
        f.multi(6,listOf(17,3),listOf(gap,a));shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(700))
        f.multi(1,listOf(3),listOf(a));assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("q")),f.actions)
    }
    @Test fun popupOwnerConsumesLateFingerWithoutUnderlyingTap()=run { f ->
        val a=f.point("letters_r1_c1");val b=f.point("letters_r2_c2")
        f.multi(0,listOf(17),listOf(a));shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(300))
        assertEquals(View.VISIBLE,f.panel.findViewWithTag<View>("ime-long-press-choices").visibility)
        f.multi(5 or (1 shl 8),listOf(17,3),listOf(a,b));f.multi(6 or (1 shl 8),listOf(17,3),listOf(a,b))
        assertTrue(f.actions.isEmpty());f.multi(1,listOf(17),listOf(a));assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Text("1")),f.actions)
    }
}
