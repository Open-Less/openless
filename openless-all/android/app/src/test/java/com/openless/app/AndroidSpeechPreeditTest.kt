package com.openless.app

import android.app.Activity
import android.app.Application
import android.text.InputType
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.widget.EditText
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class AndroidSpeechPreeditTest {
    private fun fixture(test:(EditText,InputConnection)->Unit) {
        val a=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val e=EditText(a.get()).apply { inputType=InputType.TYPE_CLASS_TEXT;setText("甲乙");setSelection(1) }
            a.get().setContentView(e);e.requestFocus()
            test(e,requireNotNull(e.onCreateInputConnection(EditorInfo())))
        } finally { a.pause().stop().destroy() }
    }
    @Test fun defaultOffAndPrivateFieldNeverReadOrWrite()=fixture { e,c ->
        var reads=0;var writes=0
        val spy=object:InputConnectionWrapper(c,false) {
            override fun getExtractedText(r:android.view.inputmethod.ExtractedTextRequest?,f:Int):android.view.inputmethod.ExtractedText? { reads++;return super.getExtractedText(r,f) }
            override fun setComposingText(t:CharSequence?,p:Int):Boolean { writes++;return super.setComposingText(t,p) }
        }
        assertFalse(AndroidSpeechPreedit(spy,1,1,{true},{true}).apply(1,"草稿"))
        assertFalse(AndroidSpeechPreedit(spy,1,1,{true},{false},true).apply(1,"草稿"))
        assertEquals(0,reads);assertEquals(0,writes);assertEquals("甲乙",e.text.toString())
    }
    @Test fun composingRewritesOnlyOwnedRangeAndFinishesOnce()=fixture { e,c ->
        val p=AndroidSpeechPreedit(c,1,1,{true},{true},true)
        assertTrue(p.apply(1,"👩🏽‍💻草稿"));assertEquals("甲👩🏽‍💻草稿乙",e.text.toString())
        assertFalse(p.apply(1,"旧revision"));assertTrue(p.apply(2,"改写"))
        assertEquals("甲改写乙",e.text.toString());assertTrue(p.apply(3,"最终。",true))
        assertEquals("甲最终。乙",e.text.toString());assertFalse(p.apply(4,"迟到",true))
    }
    @Test fun cursorMovedThenRestoredStillRevoked()=fixture { e,c ->
        val p=AndroidSpeechPreedit(c,1,1,{true},{true},true);assertTrue(p.apply(1,"草稿"))
        p.observeSelection(0,0,1,3);p.observeSelection(3,3,1,3)
        assertFalse(p.apply(2,"不能覆盖"));assertEquals("甲草稿乙",e.text.toString())
    }
    @Test fun silentlyFinishedComposingDoesNotBecomeSecondInsertion()=fixture { e,c ->
        val p=AndroidSpeechPreedit(c,1,1,{true},{true},true);assertTrue(p.apply(1,"草稿"))
        c.finishComposingText();assertFalse(p.apply(2,"润色"));assertEquals("甲草稿乙",e.text.toString())
    }
    @Test fun externalSameCaretEditRevokesEvenAfterAba()=fixture { e,c ->
        val p=AndroidSpeechPreedit(c,1,1,{true},{true},true);assertTrue(p.apply(1,"草稿"))
        p.observeExternalEdit();assertFalse(p.apply(2,"润色"));assertEquals("甲草稿乙",e.text.toString())
    }
    @Test fun unsupportedRegionNeverFallsBackToCommitOrDelete()=fixture { e,c ->
        var inserts=0;var deletes=0;var compositions=0
        val bad=object:InputConnectionWrapper(c,false) {
            override fun setComposingRegion(s:Int,e:Int)=false
            override fun setComposingText(t:CharSequence?,p:Int):Boolean { compositions++;return true }
            override fun commitText(t:CharSequence?,p:Int):Boolean { inserts++;return true }
            override fun deleteSurroundingText(b:Int,a:Int):Boolean { deletes++;return true }
        }
        val p=AndroidSpeechPreedit(bad,1,1,{true},{true},true)
        assertFalse(p.apply(1,"草稿"));assertFalse(p.apply(2,"草稿"));assertEquals(0,inserts);assertEquals(0,deletes);assertEquals(0,compositions);assertEquals("甲乙",e.text.toString())
    }
    @Test fun staleUiFrameIsDiscardedWithoutRevokingLeaseOrWritingOldText()=fixture { e,c ->
        var stale=true
        val p=AndroidSpeechPreedit(c,1,1,{true},{true},true)
        assertTrue(p.bindCore {op,_,_,_->if(op=="speech_lease_plan" && stale)throw ImeSpeechStaleFrame();true})
        assertFalse(p.apply(1,"旧帧"));assertTrue(p.staleFrame);assertTrue(p.valid);assertFalse(p.touched)
        stale=false;assertTrue(p.apply(2,"新草稿"));assertEquals("甲新草稿乙",e.text.toString())
    }
    @Test fun corePlanMustAuthorizeBeforeAnyOsWrite()=fixture { e,c ->
        val calls=mutableListOf<String>();val p=AndroidSpeechPreedit(c,1,1,{true},{true},true)
        assertTrue(p.acquire());assertTrue(p.bindCore {op,_,_,_->calls.add(op);op!="speech_lease_plan"})
        assertFalse(p.apply(1,"草稿"));assertFalse(p.touched);assertEquals("甲乙",e.text.toString())
        assertEquals(listOf("speech_lease_acquire","speech_lease_plan"),calls)
    }
    @Test fun coreAckFailureNeverRepeatsAnUnknownNativeWrite()=fixture { e,c ->
        val p=AndroidSpeechPreedit(c,1,1,{true},{true},true)
        assertTrue(p.bindCore {op,_,_,_->op!="speech_lease_ack"})
        assertFalse(p.apply(1,"草稿"));assertTrue(p.touched);assertEquals("甲草稿乙",e.text.toString())
        assertFalse(p.apply(2,"重复插入"));assertEquals("甲草稿乙",e.text.toString())
    }
    @Test fun leaseIsBoundBeforeTheFirstPartialAndCursorMoveRevokes()=fixture { e,c ->
        val p=AndroidSpeechPreedit(c,1,1,{true},{true},true);assertTrue(p.acquire())
        p.observeSelection(0,0,-1,-1)
        assertFalse(p.apply(1,"迟到首条partial"));assertEquals("甲乙",e.text.toString())
    }
    @Test fun monitoredSameCaretTextChangeRevokesBeforeFirstPartial()=fixture { e,c ->
        var token=0
        val spy=object:InputConnectionWrapper(c,false){
            override fun getExtractedText(r:android.view.inputmethod.ExtractedTextRequest?,f:Int):android.view.inputmethod.ExtractedText? { token=r?.token?:0;return super.getExtractedText(r,f) }
        }
        val p=AndroidSpeechPreedit(spy,1,1,{true},{true},true);assertTrue(p.acquire())
        val changed=android.view.inputmethod.ExtractedText().apply {text="用户输入";selectionStart=1;selectionEnd=1;startOffset=0;partialStartOffset=-1;partialEndOffset=-1}
        p.observeExtracted(token,changed);assertFalse(p.valid);assertFalse(p.apply(1,"覆盖"));assertEquals("甲乙",e.text.toString())
    }
    @Test fun confirmationRevalidatesCoreLeaseAndConsumesExactlyOnce()=fixture { e,c ->
        val calls=mutableListOf<String>();var acquired=false
        val p=AndroidSpeechPreedit(c,1,1,{true},{true},true)
        assertTrue(p.bindCore {op,_,_,_->calls.add(op);if(op=="speech_lease_acquire"){if(acquired)false else {acquired=true;true}}else true});calls.clear()
        assertTrue(p.confirmOnce(1,"确认"));assertFalse(p.confirmOnce(2,"重复"))
        assertEquals(listOf("speech_lease_plan","speech_lease_ack"),calls)
        assertEquals("甲确认乙",e.text.toString())
    }
    @Test fun confirmationRejectsExistingComposingStrippedStylesAndChangedAnchor()=fixture { e,c ->
        var commits=0
        val spy=object:InputConnectionWrapper(c,false){
            override fun commitText(t:CharSequence?,p:Int):Boolean {commits++;return super.commitText(t,p)}
        }
        val p=AndroidSpeechPreedit(spy,1,1,{true},{true},true)
        assertTrue(p.bindCore {_,_,_,_->true})
        c.setComposingRegion(0,1)
        assertFalse(p.confirmOnce(1,"覆盖"));assertFalse(p.touched);assertEquals(0,commits)
        c.finishComposingText()
        val stripped=object:InputConnectionWrapper(spy,false){
            override fun getExtractedText(r:android.view.inputmethod.ExtractedTextRequest?,f:Int):android.view.inputmethod.ExtractedText? = super.getExtractedText(r,f)?.apply { text=text.toString() }
        }
        val q=AndroidSpeechPreedit(stripped,1,2,{true},{true},true)
        assertFalse(q.bindCore {_,_,_,_->true});assertFalse(q.confirmOnce(1,"覆盖"))
        val r=AndroidSpeechPreedit(spy,1,3,{true},{true},true)
        assertTrue(r.bindCore {_,_,_,_->true});e.setSelection(0)
        assertFalse(r.confirmOnce(1,"覆盖"));assertEquals(0,commits);assertEquals("甲乙",e.text.toString())
    }
    @Test fun confirmationFalseAfterWriteThrowAndBadReadbackNeverRetry()=fixture { e,c ->
        for(mode in 0..2){
            e.setText("甲乙");e.setSelection(1)
            var writes=0
            val bad=object:InputConnectionWrapper(c,false){
                override fun setComposingText(t:CharSequence?,p:Int):Boolean {
                    writes++;super.setComposingText(t,p)
                    if(mode==1)throw IllegalStateException("injected after write")
                    if(mode==2)super.finishComposingText()
                    return mode!=0
                }
                override fun commitText(t:CharSequence?,p:Int):Boolean = error("bare commit forbidden")
            }
            val p=AndroidSpeechPreedit(bad,1,mode.toLong()+1,{true},{true},true)
            assertTrue(p.bindCore {_,_,_,_->true})
            assertFalse(p.confirmOnce(1,"确认"));assertTrue(p.touched)
            assertFalse(p.confirmOnce(2,"重复"));assertEquals(1,writes)
            assertEquals("甲确认乙",e.text.toString());c.finishComposingText()
        }
    }
    @Test fun focusLostBeforePolishNeverFinishesNewEditor()=fixture { e,c ->
        var alive=true;val p=AndroidSpeechPreedit(c,1,1,{alive},{true},true);assertTrue(p.apply(1,"草稿"))
        alive=false;assertFalse(p.apply(2,"润色",true));assertEquals("甲草稿乙",e.text.toString())
    }
}
