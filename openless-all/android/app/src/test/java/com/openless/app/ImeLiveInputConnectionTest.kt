package com.openless.app

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.text.InputType
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.widget.EditText
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
@LooperMode(LooperMode.Mode.PAUSED)
class ImeLiveInputConnectionTest {
    private fun <T> done(future:CompletableFuture<T>):T {shadowOf(Looper.getMainLooper()).idle();return future.get(5,TimeUnit.SECONDS)}
    private fun grant(snapshot:ImeLiveSnapshot,text:String,transaction:String="1",undo:Boolean=false):JSONObject = JSONObject()
        .put("scope",JSONObject().put("session","1").put("generation","1").put("revision",transaction))
        .put("token",JSONObject().put("session","1").put("transaction",transaction).put("attempt","1"))
        .put("kind",if(undo)"undo" else "commit").put("expected",snapshot.state)
        .put("replace",JSONObject().put("start",1).put("end",3)).put("text",text)
        .put("consume_end",if(undo)0 else 5).put("expected_inserted",if(undo)"你好" else JSONObject.NULL)
    @Test fun sameLabelCandidateReuseCannotRetargetInProgressGesture(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val strip=ImeCandidateStrip(activity.get(),ImePalette.resolve(false),false)
            activity.get().setContentView(strip)
            var old=0;var replacement=0
            strip.submit(listOf(ImeCandidateStrip.Item("你好",{old++})))
            strip.measure(android.view.View.MeasureSpec.makeMeasureSpec(400,android.view.View.MeasureSpec.EXACTLY),android.view.View.MeasureSpec.makeMeasureSpec(40,android.view.View.MeasureSpec.EXACTLY));strip.layout(0,0,400,40)
            val button=strip.findViewWithTag<android.view.View>("ime-cand-0")
            val event=android.view.MotionEvent.obtain(0,0,android.view.MotionEvent.ACTION_DOWN,10f,10f,0)
            button.dispatchTouchEvent(event);event.recycle()
            strip.submit(listOf(ImeCandidateStrip.Item("你好",{replacement++})))
            assertSame(button,strip.findViewWithTag<android.view.View>("ime-cand-0"))
            button.performClick();assertEquals(1,old);assertEquals(0,replacement)
            button.performClick();assertEquals(1,replacement)
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun realEditableInputConnectionCommitsUnicodeSelectionAndUndo(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("甲🙂旧乙");setSelection(1,4)}
            activity.get().setContentView(edit);edit.requestFocus()
            val connection=edit.onCreateInputConnection(EditorInfo())
            assertNotNull(connection)
            val port=AndroidImeLivePort(requireNotNull(connection),"10",{true},{true})
            val before=requireNotNull(port.readNow())
            assertEquals(1,before.state.getJSONObject("selection").getInt("start"));assertEquals(3,before.state.getJSONObject("selection").getInt("end"))
            val receipt=done(port.execute(grant(before,"你好")){true})
            assertEquals("applied",receipt.outcome);assertEquals("甲你好乙",edit.text.toString());assertEquals("🙂旧",receipt.replaced)
            val after=requireNotNull(receipt.snapshot)
            val undone=done(port.execute(grant(after,"🙂旧","2",true)){true})
            assertEquals("applied",undone.outcome);assertEquals("甲🙂旧乙",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun ordinaryGraphemeDeletionUsesExactRegionWithoutBreakingEmoji(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("甲👩🏽‍💻乙");setSelection(8)}
            activity.get().setContentView(edit);edit.requestFocus();val connection=requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            val port=AndroidImeLivePort(connection,"10",{true},{true});val before=requireNotNull(port.readNow())
            val action=grant(before,"",undo=true).put("kind","delete").put("replace",JSONObject().put("start",1).put("end",5)).put("expected_inserted","👩🏽‍💻")
            val receipt=done(port.execute(action){true});assertEquals("applied",receipt.outcome);assertEquals("甲乙",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun privacyAndFocusGatePreventExtractedTextReadsAndWrites(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("甲旧文乙");setSelection(1,3)}
            activity.get().setContentView(edit);edit.requestFocus()
            val actual=requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            var reads=0
            val spy=object:InputConnectionWrapper(actual,false){override fun getExtractedText(request:ExtractedTextRequest?,flags:Int):ExtractedText?{reads++;return super.getExtractedText(request,flags)}}
            val private=AndroidImeLivePort(spy,"10",{true},{false})
            assertNull(private.readNow());assertNull(done(private.capture()));assertEquals(0,reads)
            var alive=true
            val port=AndroidImeLivePort(spy,"10",{alive},{true});val snapshot=requireNotNull(port.readNow());reads=0;alive=false
            var claims=0;val receipt=done(port.execute(grant(snapshot,"你好")){claims++;true})
            assertEquals("not_applied",receipt.outcome);assertEquals(0,claims);assertEquals(0,reads);assertEquals("甲旧文乙",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun systemComposingRegionIsNotAdmitted(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("")}
            activity.get().setContentView(edit);edit.requestFocus()
            val connection=requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            assertTrue(connection.setComposingText("ni",1))
            val port=AndroidImeLivePort(connection,"10",{true},{true})
            assertNull(port.readNow());assertEquals("ni",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
}
