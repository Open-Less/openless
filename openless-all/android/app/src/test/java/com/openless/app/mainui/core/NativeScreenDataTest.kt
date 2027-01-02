package com.openless.app.mainui.core

import com.openless.app.mainui.screens.NativeScreenData
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class NativeScreenDataTest {
    private fun history() = JSONObject().put("id", "fixture-id").put("createdAt", "2026-01-01T00:00:00Z")
        .put("rawTranscript", "原文").put("finalText", "结果")

    @Test fun historyOriginalPreservesAsrAndFallsBackOnlyForMissingOrNullAsr() {
        val rows=JSONArray().put(history().put("rawTranscript","10例").put("asrTranscript","10粒"))
            .put(history().put("asrTranscript",JSONObject.NULL)).put(history()).put(history().put("asrTranscript",""))
        val items=NativeScreenData.history(rows).items
        assertEquals(listOf("10粒","原文","原文",""),items.map{it.original})
        assertEquals("10例",items.first().raw)
        val page=NativeScreenData.historyPage(JSONObject().put("total",4).put("items",rows))
        assertEquals("10粒",page.items.first().original)
        assertEquals("10粒",NativeScreenData.historyRecord(rows,"fixture-id")!!.original)
    }
    @Test fun historyKeepsTrueFalseAndUnknownAudioDistinct() {
        val rows = JSONArray().put(history().put("hasAudioRecording", true))
            .put(history().put("hasAudioRecording", false))
            .put(history().put("hasAudioRecording", JSONObject.NULL)).put(history())
        val items = NativeScreenData.history(rows).items
        assertEquals(listOf(true, false, null, null), items.map { it.hasAudio })
    }
    @Test fun boundedPagesKeepTheActualTotalAndNeverPretendAllRowsWereShown() {
        val rows = JSONArray()
        repeat(137) { rows.put(history().put("id", "id-$it")) }
        val page = NativeScreenData.history(rows)
        assertEquals(137, page.total); assertEquals(100, page.items.size)
        assertEquals("id-99", page.items.last().id)
    }
    @Test fun detailIdentityLookupCanRestoreBeyondLegacyPreviewWithoutChangingAudioUnknown() {
        val rows = JSONArray()
        repeat(137) { rows.put(history().put("id", "id-$it")) }
        val record = NativeScreenData.historyRecord(rows, "id-130")!!
        assertEquals("id-130", record.id)
        assertEquals("原文", record.raw)
        assertNull(record.hasAudio)
        assertNull(NativeScreenData.historyRecord(rows, "removed-id"))
        assertEquals(100, NativeScreenData.history(rows).items.size)
    }
    @Test fun historyPagePreservesTotalAndRejectsImpossiblePages() {
        val rows=JSONArray().put(history().put("id","page-1")).put(history().put("id","page-2"))
        val page=NativeScreenData.historyPage(JSONObject().put("total",7).put("items",rows))
        assertEquals(7,page.total);assertEquals(listOf("page-1","page-2"),page.items.map{it.id})
        assertThrows(IllegalStateException::class.java){NativeScreenData.historyPage(JSONObject().put("total",1).put("items",rows))}
    }
    @Test fun previewDoesNotSplitSurrogatePairsOrMutateFullText() {
        val original = "a".repeat(199) + "😀" + "suffix"
        val preview = NativeScreenData.preview(original)
        assertEquals(200, preview.codePointCount(0, preview.length))
        assertTrue(preview.endsWith("😀")); assertTrue(original.endsWith("suffix"))
        assertEquals("", NativeScreenData.preview(original, 0))
        assertThrows(IllegalArgumentException::class.java) { NativeScreenData.preview(original, -1) }
    }
    @Test fun credentialsStatusDecodesOnlySafeConfiguredState() {
        val status=NativeScreenData.credentials(JSONObject().put("activeAsrProvider","cloud").put("activeLlmProvider","llm").put("pipelineMode","traditional").put("asrConfigured",true).put("llmConfigured",false).put("omniConfigured",false))
        assertEquals("cloud",status.activeAsrProvider);assertTrue(status.asrConfigured);assertFalse(status.llmConfigured)
    }
    @Test fun localModelsDecodeInstalledAndPartialStatesWithoutMutation() {
        val models=NativeScreenData.localModels(JSONArray().put(JSONObject().put("target",JSONObject().put("runtime","sherpa_onnx").put("modelId","sense-voice-small-zh")).put("displayName","SenseVoice").put("family","sense_voice").put("mode","offline").put("installed",true).put("downloadedBytes",12).put("sizeBytes",100)))
        assertEquals(1,models.size);assertTrue(models.single().installed);assertEquals("sense-voice-small-zh",models.single().modelId);assertEquals(100L,models.single().sizeBytes)
    }
    @Test fun modelDownloadSourcesAreExplicitPerModelAndLegacyFallbackNeverInventsGithubSupport() {
        fun model()=JSONObject().put("target",JSONObject().put("runtime","sherpa_onnx").put("modelId","sense-voice-small-zh"))
            .put("displayName","SenseVoice").put("family","sense_voice").put("installed",false).put("downloadedBytes",0)
        val items=NativeScreenData.localModels(JSONArray().put(model())
            .put(model().put("supportedMirrors",JSONArray(listOf("github-release","unknown-source","github-release"))))
            .put(model().put("supportedMirrors",JSONArray())))
        assertEquals(listOf("huggingface","hf-mirror"),items[0].supportedMirrors)
        assertEquals(listOf("github-release"),items[1].supportedMirrors)
        assertTrue(items[2].supportedMirrors.isEmpty())
    }
    @Test fun providerDescriptorsRemainMetadataOnlyAndDecodeNullableEndpoint() {
        val descriptors=NativeScreenData.providerDescriptors(JSONArray().put(JSONObject().put("providerType","openai").put("labelKey","OpenAI").put("authRequirement","apiKey").put("defaultEndpoint",JSONObject.NULL)))
        assertEquals(1,descriptors.size);assertEquals("openai",descriptors.single().providerType);assertNull(descriptors.single().defaultEndpoint)
    }
    @Test fun preferencesAndMutationsFollowTheRealWireShape() {
        val prefs = JSONObject().put("themeMode", "dark").put("historyRetentionDays", 30).put("recordAudioForDebug", false)
        assertEquals("dark", NativeScreenData.settings(prefs).theme)
        assertThrows(IllegalStateException::class.java) { NativeScreenData.completedMutation(JSONObject()) }
        assertTrue(NativeScreenData.completedMutation(JSONObject.NULL))
    }
    @Test fun capabilitiesFailClosedAndDataReadinessDoesNotGrantVoiceOrOverlay() {
        val o = JSONObject().put("contractVersion", "2.0.0")
            .put("supportedCommands", JSONArray().put("get_history"))
            .put("platform", JSONObject()).put("portStatus", JSONObject())
        val caps = NativeScreenData.capabilities(o)
        assertFalse(caps.voice); assertFalse(caps.overlay); assertFalse(caps.readyForDistribution)
        assertEquals(setOf("get_history"), caps.commands)
        assertThrows(IllegalStateException::class.java) {
            NativeScreenData.capabilities(JSONObject(o.toString()).put("contractVersion", "wrong"))
        }
    }
}
