package com.openless.app.mainui.core

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class NativeCapsuleFramesTest {
    private val sid="00000000-0000-4000-8000-000000000001"
    private fun event(inner:String=sid,phase:String="recording")=JSONObject().put("sessionId",sid)
        .put("kind",JSONObject().put("type","dictation_state_changed").put("payload",JSONObject()
            .put("sessionId",inner).put("phase",phase).put("recordingReady",true).put("level",0.4).put("message",JSONObject.NULL))).toString()
    @Test fun identifiedRecordingProjectsRealFiniteLevel(){
        val frame=NativeCapsuleFrames.decode(event())!!
        assertEquals(sid,frame.sessionId);assertEquals("recording",frame.state);assertEquals(.4f,frame.level,0f);assertNull(frame.message)
    }
    @Test fun wrongOrMissingIdentityNeverDrivesAnExternalMirror(){
        assertNull(NativeCapsuleFrames.decode(event("00000000-0000-4000-8000-000000000002")))
        assertNull(NativeCapsuleFrames.decode("{}"));assertNull(NativeCapsuleFrames.decode("not json"))
    }
    @Test fun terminalAndProcessingFramesCannotCarryGhostLevel(){
        assertEquals(0f,NativeCapsuleFrames.decode(event(phase="polishing"))!!.level,0f)
        assertEquals("done",NativeCapsuleFrames.decode(event(phase="completed"))!!.state)
        assertNull(NativeCapsuleFrames.decode(event(phase="idle")))
    }
}
