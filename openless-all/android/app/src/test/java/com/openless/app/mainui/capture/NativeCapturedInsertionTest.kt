package com.openless.app.mainui.capture

import org.junit.Assert.*
import org.junit.Test

class NativeCapturedInsertionTest {
    @Test fun strictNativeFieldEvidenceRejectsUnknownAndPasswordWithoutChangingLegacyPolicy(){
        val check=com.openless.app.OpenLessAccessibilityService::strictInsertionFieldEvidence
        assertFalse(check(true,false,0));assertFalse(check(false,false,1));assertFalse(check(true,true,1))
        assertFalse(check(true,false,android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD))
        assertFalse(check(true,false,android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD))
        assertFalse(check(true,false,android.text.InputType.TYPE_CLASS_TEXT or android.text.InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD))
        assertFalse(check(true,false,android.text.InputType.TYPE_CLASS_NUMBER or android.text.InputType.TYPE_NUMBER_VARIATION_PASSWORD))
        assertTrue(check(true,false,android.text.InputType.TYPE_CLASS_TEXT))
    }
    @Test fun serviceInstanceReplacementClearsOldOpaqueTokensEvenIfNumericGenerationRepeats(){
        var writes=0;val targets=CapturedInsertionTargets({"1|app|1|0|0|text"},{_,_->writes++;"success"},{0})
        val token=targets.capture();targets.clear();targets.capture()
        assertEquals("target_changed",targets.finish(token,"wrong"));assertEquals(0,writes)
    }
    @Test fun caretInsertionPreservesBothSidesAndNoPlaintextLeavesCapture(){
        val calls=mutableListOf<Pair<Long,String>>()
        val targets=CapturedInsertionTargets({"4|other.app|7|3|3|abcDEF"},{g,t->calls+=g to t;"success"},{0})
        val token=targets.capture();assertEquals(36,token.length);assertFalse(token.contains("abc"))
        assertEquals("success",targets.finish(token,"voice"));assertEquals(listOf(4L to "abcvoiceDEF"),calls)
        assertEquals("target_changed",targets.finish(token,"again"));assertEquals(1,calls.size)
    }
    @Test fun selectedRangeUsesExistingStrictPartialReplaceNotFullField(){
        var replacement=""
        val targets=CapturedInsertionTargets({"9|other.app|1|5|2|abcdef|tail"},{_,t->replacement=t;"success"},{0})
        assertEquals("success",targets.finish(targets.capture(),"voice"));assertEquals("voice",replacement)
    }
    @Test fun abortExpiryAndRestartNeverRecaptureANewFocus(){
        var time=0L;var captures=0;var writes=0
        fun table()=CapturedInsertionTargets({captures++;"1|other.app|1|0|0|original"},{_,_->writes++;"success"},{time})
        val original=table();val aborted=original.capture();original.abort(aborted)
        assertEquals("target_changed",original.finish(aborted,"x"))
        val expired=original.capture();time=300001
        assertEquals("target_changed",original.finish(expired,"x"))
        val fresh=original.capture();assertEquals("target_changed",table().finish(fresh,"x"))
        assertEquals(0,writes);assertEquals(3,captures)
    }
    @Test fun changedOrUnknownOutcomeIsConsumedNotRetried(){
        var writes=0
        val targets=CapturedInsertionTargets({"1|other.app|1|1|1|abc"},{_,_->writes++;"target_changed"},{0})
        val token=targets.capture();assertEquals("target_changed",targets.finish(token,"x"))
        assertEquals("target_changed",targets.finish(token,"x"));assertEquals(1,writes)
    }
    @Test fun malformedUnknownOrSurrogateSplitCaptureFailsClosed(){
        for(raw in listOf("","bad","1||1|0|0|abc","0|app|1|0|0|abc","1|app|-1|0|0|abc","1|app|1|-1|0|abc","1|app|1|0|4|abc","1|app|1|1|1|\uD83D\uDE00")){
            val targets=CapturedInsertionTargets({raw},{_,_->fail("no write");"success"},{0})
            assertEquals("unavailable",targets.capture())
        }
    }
    @Test fun targetTableIsBoundedAndExpiredPlaintextIsDiscarded(){
        var now=0L;val targets=CapturedInsertionTargets({"1|app|1|0|0|text"},{_,_->"success"},{now})
        repeat(64){assertEquals(36,targets.capture().length)}
        assertEquals("unavailable",targets.capture());now=300001;assertEquals(36,targets.capture().length)
    }
    @Test fun emptyOrOversizedCommitNeverCallsPlatform(){
        var writes=0;val targets=CapturedInsertionTargets({"1|app|1|0|0|"},{_,_->writes++;"success"},{0})
        assertEquals("target_changed",targets.finish(targets.capture(),""))
        assertEquals("target_changed",targets.finish(targets.capture(),"x".repeat(131073)));assertEquals(0,writes)
    }
    @Test fun emojiCaretInsertionUsesUtf16BoundaryWithoutCorruptingPair(){
        var text="";val targets=CapturedInsertionTargets({"1|app|1|2|2|\uD83D\uDE00end"},{_,t->text=t;"success"},{0})
        assertEquals("success",targets.finish(targets.capture(),"voice"));assertEquals("\uD83D\uDE00voiceend",text)
    }
}
