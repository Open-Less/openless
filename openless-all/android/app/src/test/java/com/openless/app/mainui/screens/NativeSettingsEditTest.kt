package com.openless.app.mainui.screens

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class NativeSettingsEditTest {
    @Test fun historyUsesCountWithoutChangingAudioAgeOrEnabledFlag() {
        val snapshot = NativeSettingsSnapshot(NativeSettings("system", 7, true, historyMaxEntries = 20), 8)
        val edits = NativeScreenData.historyCountPatch(snapshot, 50).getJSONObject("edits")
        assertEquals(50, edits.getInt("/historyMaxEntries"))
        assertFalse(edits.has("/historyRetentionDays")); assertFalse(edits.has("/recordAudioForDebug"))
        assertEquals(0, NativeScreenData.historyCountPatch(snapshot, 20).getJSONObject("edits").length())
        for (bad in listOf(-1, 0, 4, 201)) assertTrue(runCatching { NativeScreenData.historyCountPatch(snapshot, bad) }.isFailure)
    }
    private fun snapshot(revision:Any=7)=JSONObject().put("revision",revision)
        .put("preferences",JSONObject().put("themeMode","system").put("historyRetentionDays",30).put("recordAudioForDebug",false))
    @Test fun snapshotCarriesTheSamePreferencesAndExactRevision(){
        val s=NativeScreenData.settingsSnapshot(snapshot())
        assertEquals(7L,s.revision);assertEquals(30,s.preferences.retentionDays);assertFalse(s.preferences.debugAudio)
    }
    @Test fun themePatchUsesOnlyThemeAndExactRevision(){
        val s=NativeScreenData.settingsSnapshot(snapshot())
        val args=NativeScreenData.themePatch(s,"dark")
        assertEquals(7L,args.getLong("expectedRevision"));assertEquals("dark",args.getJSONObject("edits").getString("/themeMode"));assertEquals(1,args.getJSONObject("edits").length())
        assertEquals(0,NativeScreenData.themePatch(s,"system").getJSONObject("edits").length())
        assertTrue(runCatching{NativeScreenData.themePatch(s,"sepia")}.isFailure)
    }
    @Test fun fieldPatchNeverReplacesThemeOrUnrelatedPreferences(){
        val s=NativeScreenData.settingsSnapshot(snapshot())
        val args=NativeScreenData.retentionPatch(s,90,true)
        assertEquals(7L,args.getLong("expectedRevision"))
        val edits=args.getJSONObject("edits")
        assertEquals(2,edits.length());assertEquals(90,edits.getInt("/historyRetentionDays"));assertTrue(edits.getBoolean("/recordAudioForDebug"))
        assertFalse(edits.has("/themeMode"));assertFalse(args.has("preferences"))
    }
    @Test fun unchangedControlsProduceNoDispatchedMutation(){
        val s=NativeScreenData.settingsSnapshot(snapshot())
        assertEquals(0,NativeScreenData.retentionPatch(s,30,false).getJSONObject("edits").length())
    }
    @Test fun disablingDebugAudioRetainsTheExplicitFalseValue(){
        val s=NativeSettingsSnapshot(NativeSettings("system",30,true),42)
        val edits=NativeScreenData.retentionPatch(s,30,false).getJSONObject("edits")
        assertEquals(1,edits.length());assertTrue(edits.has("/recordAudioForDebug"));assertFalse(edits.getBoolean("/recordAudioForDebug"))
    }
    @Test fun malformedRevisionOrRetentionCannotBeSilentlyCoerced(){
        for(value in listOf("7",7.5,-1))assertTrue(runCatching{NativeScreenData.settingsSnapshot(snapshot(value))}.isFailure)
        val s=NativeScreenData.settingsSnapshot(snapshot())
        assertTrue(runCatching{NativeScreenData.retentionPatch(s,-1,true)}.isFailure)
    }
}
