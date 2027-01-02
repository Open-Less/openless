package com.openless.app.mainui.screens

import org.junit.Assert.*
import org.junit.Test

class NativeChannelActionsTest {
    private val row=NativeChannel("saved-custom-channel","My channel","openai-compatible",true)
    @Test fun createCarriesOnlyValidatedChannelMetadata(){
        val request=NativeScreenData.createChannelCommand("asr"," openai "," My cloud ")
        assertEquals("create_channel",request.command);assertEquals("openai",request.args.getString("providerType"));assertEquals("My cloud",request.args.getString("name"))
        assertTrue(runCatching{NativeScreenData.createChannelCommand("omni","openai","x")}.isFailure)
        assertTrue(runCatching{NativeScreenData.createChannelCommand("llm","chatgpt_siwc","x")}.isFailure)
    }
    @Test fun apiKeyMutationBindsTheChannelAndNeverUsesAnActiveGlobalProvider(){
        val apiRow=row.copy(provider="gemini")
        val request=NativeScreenData.channelCommand("llm",apiRow,NativeChannelAction.SET_API_KEY," secret ")
        assertEquals("set_credential",request.command);assertEquals("ark.api_key",request.args.getString("account"));assertEquals(apiRow.id,request.args.getString("provider"));assertEquals("secret",request.args.getString("value"))
        assertTrue(runCatching{NativeScreenData.channelCommand("llm",apiRow,NativeChannelAction.SET_API_KEY," ")}.isFailure)
        val volc=row.copy(provider="volcengine")
        assertTrue(runCatching{NativeScreenData.channelCommand("asr",volc,NativeChannelAction.SET_API_KEY,"secret")}.isFailure)
    }
    @Test fun providerSpecificCredentialFieldsUseCoreAccountNames(){
        assertEquals(listOf("volcengine.app_key","volcengine.access_key"),NativeScreenData.credentialFields("asr",row.copy(provider="volcengine")).map{it.account})
        assertEquals(listOf("xfyun.app_id","xfyun.api_key"),NativeScreenData.credentialFields("asr",row.copy(provider="iflytek")).map{it.account})
        assertEquals(listOf("tencent_cloud.app_id","tencent_cloud.secret_id","tencent_cloud.secret_key"),NativeScreenData.credentialFields("asr",row.copy(provider="tencent-cloud")).map{it.account})
        val fields=NativeScreenData.credentialFields("asr",row.copy(provider="iflytek"))
        val command=NativeScreenData.credentialCommand("asr",row.copy(provider="iflytek"),fields[1]," secret ")
        assertEquals("xfyun.api_key",command.args.getString("account"));assertEquals(row.id,command.args.getString("provider"));assertEquals("secret",command.args.getString("value"))
    }
    @Test fun oauthSiwcAndEndpointOnlyProvidersCannotUseApiKeyEditor(){
        assertTrue(runCatching{NativeScreenData.credentialFields("llm",row.copy(provider="codex_oauth"))}.isFailure)
        assertTrue(runCatching{NativeScreenData.credentialFields("llm",row.copy(provider="chatgpt_siwc"))}.isFailure)
        val lmstudio=NativeScreenData.credentialFields("llm",row.copy(provider="lmstudio"))
        assertEquals(listOf("ark.endpoint","ark.model_id"),lmstudio.map{it.account})
        assertTrue(lmstudio.all{!it.secret})
        val compatible=NativeScreenData.credentialFields("llm",row)
        assertEquals(listOf("ark.api_key","ark.endpoint","ark.model_id"),compatible.map{it.account})
        assertTrue(compatible[0].secret); assertFalse(compatible[1].secret); assertFalse(compatible[2].secret)
        assertEquals("ark.endpoint",NativeScreenData.credentialCommand("llm",row,lmstudio[0]," https://example.test ").args.getString("account"))
        assertEquals("ark.model_id",NativeScreenData.credentialCommand("llm",row,lmstudio[1]," model ").args.getString("account"))
        assertTrue(runCatching{NativeScreenData.credentialCommand("asr",row.copy(provider="volcengine"),NativeCredentialField("asr.api_key","API Key"),"x")}.isFailure)
    }
    @Test fun preferPassesOnlyTheChosenIdentityAndLetsCoreRetainAllOthers(){
        val request=NativeScreenData.channelCommand("llm",row,NativeChannelAction.PREFER)
        assertEquals("reorder_channels",request.command)
        assertEquals("llm",request.args.getString("kind"))
        val ids=request.args.getJSONArray("ids");assertEquals(1,ids.length());assertEquals(row.id,ids.getString(0))
        assertFalse(request.args.has("providers"));assertFalse(request.args.has("credentials"))
    }
    @Test fun disabledChannelCannotBePretendedToBePreferred(){
        assertTrue(runCatching{NativeScreenData.channelCommand("asr",row.copy(enabled=false),NativeChannelAction.PREFER)}.isFailure)
    }
    @Test fun disableAndEnableAreExplicitInverseBooleanMutations(){
        val disable=NativeScreenData.channelCommand("llm",row,NativeChannelAction.TOGGLE_ENABLED)
        assertEquals("set_channel_enabled",disable.command);assertFalse(disable.args.getBoolean("enabled"))
        val enable=NativeScreenData.channelCommand("llm",row.copy(enabled=false),NativeChannelAction.TOGGLE_ENABLED)
        assertTrue(enable.args.getBoolean("enabled"));assertEquals(row.id,enable.args.getString("id"))
    }
    @Test fun renameOnlyCarriesTheExactMetadataIdentityAndTrimmedName(){
        val request=NativeScreenData.channelCommand("llm",row,NativeChannelAction.RENAME," Renamed ")
        assertEquals("rename_channel",request.command);assertEquals("Renamed",request.args.getString("name"))
        assertEquals(row.id,request.args.getString("id"));assertEquals(3,request.args.length())
        assertTrue(runCatching{NativeScreenData.channelCommand("llm",row,NativeChannelAction.RENAME,"  ")}.isFailure)
    }
    @Test fun deletionNeverCarriesAnUnscopedGlobalOrSecretReplacement(){
        val request=NativeScreenData.channelCommand("asr",row,NativeChannelAction.DELETE)
        assertEquals("delete_channel",request.command);assertEquals(2,request.args.length())
        assertEquals(row.id,request.args.getString("id"));assertEquals("asr",request.args.getString("kind"))
    }
    @Test fun unsupportedNamespaceMissingIdentityAndLoginBoundEffectsFailClosed(){
        assertTrue(runCatching{NativeScreenData.channelCommand("omni",row,NativeChannelAction.PREFER)}.isFailure)
        assertTrue(runCatching{NativeScreenData.channelCommand("llm",row.copy(id=""),NativeChannelAction.DELETE)}.isFailure)
        for(action in NativeChannelAction.values())assertTrue(runCatching{
            NativeScreenData.channelCommand("llm",row.copy(provider="chatgpt_siwc"),action,"name")
        }.isFailure)
    }
}
