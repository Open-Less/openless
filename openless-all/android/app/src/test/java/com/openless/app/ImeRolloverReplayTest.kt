package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Rect
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImeRolloverReplayTest {
    private fun replay(secondTag:String, firstLate:Boolean):Pair<List<String>,List<ImeKeyAction>> {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val touches=mutableListOf<String>();val actions=mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(activity.get(),ImePalette.resolve(false),View(activity.get()),
                onAction={actions.add(it)},onFeedback={},onVoiceStart={false},onVoiceEnd={},
                collectLetterTrace={true},onLetterTouch={key,x,y,path ->
                    assertTrue(x in 0f..1f);assertTrue(y in 0f..1f)
                    touches.add(key);true
                })
            activity.get().setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));panel.layout(0,0,1080,900)
            fun key(tag:String):View = panel.findViewWithTag("ime-key-$tag") ?: error(tag)
            fun point(tag:String):Pair<Float,Float> { val v=key(tag);val r=Rect(0,0,v.width,v.height);panel.offsetDescendantRectToMyCoords(v,r);return r.exactCenterX() to r.exactCenterY() }
            val a=point("letters_r1_c1");val b=point(secondTag)
            val props=arrayOf(MotionEvent.PointerProperties().apply{id=0;toolType=MotionEvent.TOOL_TYPE_FINGER},MotionEvent.PointerProperties().apply{id=1;toolType=MotionEvent.TOOL_TYPE_FINGER})
            val coords=arrayOf(MotionEvent.PointerCoords().apply{x=a.first;y=a.second;pressure=1f;size=1f},MotionEvent.PointerCoords().apply{x=b.first;y=b.second;pressure=1f;size=1f})
            var time=10L
            fun send(action:Int, ids:IntArray) {
                time+=10
                val e=MotionEvent.obtain(10,time,action,ids.size,ids.map{props[it]}.toTypedArray(),ids.map{coords[it]}.toTypedArray(),0,0,1f,1f,0,0,InputDevice.SOURCE_TOUCHSCREEN,0)
                panel.dispatchTouchEvent(e);e.recycle()
            }
            send(MotionEvent.ACTION_DOWN,intArrayOf(0))
            send(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT),intArrayOf(0,1))
            // Batch 4: no early rollover commit; each finger owns its actual UP.
            assertTrue(touches.isEmpty())
            if(firstLate){
                send(MotionEvent.ACTION_POINTER_UP or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT),intArrayOf(0,1))
                send(MotionEvent.ACTION_UP,intArrayOf(0))
            }else{
                send(MotionEvent.ACTION_POINTER_UP,intArrayOf(0,1))
                send(MotionEvent.ACTION_UP,intArrayOf(1))
            }
            return touches to actions
        } finally {activity.pause().stop().destroy()}
    }
    @Test fun alternatingFingersBothReportSpatialSamples() {
        val (touches,actions)=replay("letters_r1_c2",false)
        assertEquals(listOf("q","w"),touches);assertTrue(actions.isEmpty())
    }
    @Test fun firstFingerLateUpDoesNotDuplicateEitherLetter() {
        val (touches,actions)=replay("letters_r1_c2",true)
        assertEquals(listOf("w","q"),touches);assertTrue(actions.isEmpty())
    }
    @Test fun secondFingerOnFunctionKeyDoesNotResendFirstLetter() {
        val (touches,actions)=replay("backspace",true)
        assertEquals(listOf("q"),touches);assertEquals(listOf<ImeKeyAction>(ImeKeyAction.Backspace),actions)
    }
    @Test fun leftSlideRightPullDownRecallAndReleaseDoNotSendLegacyBackspace() {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val updates=mutableListOf<Triple<Int,Boolean,Boolean>>()
            val panel=ImeTypingPanel(activity.get(),ImePalette.resolve(false),View(activity.get()),onAction={fail("gesture sent a legacy action")},onFeedback={},onVoiceStart={false},onVoiceEnd={},onDeleteWord={fail("gesture sent old delete word")},onDeleteGesture={steps,done,recall->updates.add(Triple(steps,done,recall));true})
            activity.get().setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));panel.layout(0,0,1080,900)
            val key=panel.findViewWithTag<View>("ime-key-backspace");val r=Rect(0,0,key.width,key.height);panel.offsetDescendantRectToMyCoords(key,r)
            fun send(action:Int,dx:Float,dy:Float=0f){val e=MotionEvent.obtain(10,20,action,r.exactCenterX()+dx,r.exactCenterY()+dy,0);panel.dispatchTouchEvent(e);e.recycle()}
            send(MotionEvent.ACTION_DOWN,0f);send(MotionEvent.ACTION_MOVE,-120f);val left=updates.last().first
            send(MotionEvent.ACTION_MOVE,-65f);assertTrue(updates.last().first<left)
            send(MotionEvent.ACTION_MOVE,-65f,80f);assertEquals(0,updates.last().first);assertTrue(updates.last().third)
            send(MotionEvent.ACTION_UP,-65f,80f);assertTrue(updates.last().second)
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun accessibilityClickReportsLetterCenterThroughSameEntry() {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val touches=mutableListOf<String>()
            val panel=ImeTypingPanel(activity.get(),ImePalette.resolve(false),View(activity.get()),onAction={fail("letter bypassed spatial callback")},onFeedback={},onVoiceStart={false},onVoiceEnd={},collectLetterTrace={true},onLetterTouch={key,_,_,_ ->touches.add(key);true})
            activity.get().setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));panel.layout(0,0,1080,900)
            panel.findViewWithTag<View>("ime-key-letters_r1_c1").performClick()
            assertEquals(listOf("q"),touches)
        } finally {activity.pause().stop().destroy()}
    }
}
