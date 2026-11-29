package com.openless.app.mainui.screens

import org.json.JSONArray
import org.json.JSONObject

/** Immutable screen DTOs decoded by NativeRuntime workers, never View construction. */
data class NativeMainCapabilities(val commands: Set<String>, val voice: Boolean, val overlay: Boolean,
                                  val readyForDistribution: Boolean)
data class NativeHistoryRecord(val id: String, val createdAt: String, val raw: String, val finalText: String,
                               val hasAudio: Boolean?)
data class NativeVocabulary(val id: String, val phrase: String, val note: String, val enabled: Boolean)
data class NativeStyle(val id: String, val name: String, val description: String, val enabled: Boolean)
data class NativeActivityDay(val date: String, val count: Long, val chars: Long, val durationMs: Long)
data class NativeChannel(val id: String, val name: String, val provider: String, val enabled: Boolean)
enum class NativeChannelAction { PREFER, TOGGLE_ENABLED, RENAME, DELETE, SET_API_KEY }
data class NativeChannelCommand(val command:String,val args:JSONObject)
data class NativeSettings(val theme: String, val retentionDays: Int, val debugAudio: Boolean)
data class NativeSettingsSnapshot(val preferences:NativeSettings,val revision:Long)
data class NativeCredentialsStatus(val activeAsrProvider:String,val activeLlmProvider:String,val pipelineMode:String,val asrConfigured:Boolean,val llmConfigured:Boolean,val omniConfigured:Boolean)
data class NativeProviderDescriptor(val providerType:String,val labelKey:String,val authRequirement:String,val defaultEndpoint:String?)
data class NativeLocalModel(val runtime:String,val modelId:String,val displayName:String,val family:String,val mode:String?,val installed:Boolean,val downloadedBytes:Long,val sizeBytes:Long?)
data class NativeCredentialField(val account:String,val label:String,val secret:Boolean=true)
data class NativeListPage<T>(val total: Int, val items: List<T>)

object NativeScreenData {
    fun capabilities(value: Any): NativeMainCapabilities {
        val o = value as? JSONObject ?: error("Invalid native capabilities")
        check(o.getString("contractVersion") == "2.0.0") { "Unsupported capability contract" }
        val commands = o.getJSONArray("supportedCommands")
        val platform = o.getJSONObject("platform")
        val status = o.getJSONObject("portStatus")
        return NativeMainCapabilities((0 until commands.length()).map { commands.getString(it) }.toSet(),
            platform.optBoolean("supportsInAppDictation", false), platform.optBoolean("supportsOverlay", false),
            status.optBoolean("readyForDistribution", false))
    }
    /** Bounded display only; never split a UTF-16 surrogate pair or alter stored text. */
    fun preview(text: String, maxCodePoints: Int = 200): String {
        require(maxCodePoints >= 0)
        val count = text.codePointCount(0, text.length)
        return if (count <= maxCodePoints) text else text.substring(0, text.offsetByCodePoints(0, maxCodePoints))
    }
    fun retainedCount(value: Any): Long {
        val n = value as? Number ?: error("Invalid retained history count")
        check(n.toLong() >= 0) { "Invalid retained history count" }; return n.toLong()
    }
    private fun <T> rows(value: Any, decode: (JSONObject) -> T): List<T> {
        val array = value as? JSONArray ?: error("Invalid native list")
        return (0 until array.length()).map { decode(array.getJSONObject(it)) }
    }
    private fun <T> bounded(value: Any, decode: (JSONObject) -> T): NativeListPage<T> {
        val array = value as? JSONArray ?: error("Invalid native list")
        return NativeListPage(array.length(), (0 until minOf(array.length(), 100)).map { decode(array.getJSONObject(it)) })
    }
    private fun optional(o: JSONObject, key: String): String = if (o.isNull(key)) "" else o.optString(key, "")
    fun history(value: Any): NativeListPage<NativeHistoryRecord> = bounded(value) { o ->
        NativeHistoryRecord(o.getString("id"), o.getString("createdAt"), o.getString("rawTranscript"),
            o.getString("finalText"), if (o.isNull("hasAudioRecording")) null else o.getBoolean("hasAudioRecording"))
    }
    fun historyPage(value: Any): NativeListPage<NativeHistoryRecord> {
        val o=value as? JSONObject ?: error("Invalid native history page")
        val total=o.getInt("total");check(total>=0){"Invalid history total"}
        val items=history(o.getJSONArray("items"))
        check(items.items.size<=100 && items.items.size<=total){"Invalid history page size"}
        return NativeListPage(total,items.items)
    }
    fun vocabulary(value: Any): NativeListPage<NativeVocabulary> = bounded(value) { o ->
        NativeVocabulary(o.getString("id"), o.getString("phrase"), optional(o, "note"), o.getBoolean("enabled"))
    }
    fun styles(value: Any): NativeListPage<NativeStyle> = bounded(value) { o ->
        NativeStyle(o.getString("id"), o.getString("name"), o.getString("description"), o.getBoolean("enabled"))
    }
    fun activity(value: Any): List<NativeActivityDay> = rows(value) { o ->
        NativeActivityDay(o.getString("date"), o.getLong("count"), o.getLong("chars"), o.getLong("durationMs"))
    }
    fun channels(value: Any): NativeListPage<NativeChannel> = bounded(value) { o ->
        NativeChannel(o.getString("id"), o.getString("name"), o.getString("providerType"), o.getBoolean("enabled"))
    }
    fun createChannelCommand(kind:String,providerType:String,name:String):NativeChannelCommand {
        require(kind in setOf("asr","llm"));val provider=providerType.trim();require(provider.isNotEmpty());check(provider!="chatgpt_siwc")
        return NativeChannelCommand("create_channel",JSONObject().put("kind",kind).put("providerType",provider).put("name",name.trim()).also{require(name.trim().isNotEmpty())})
    }
    fun credentialFields(kind:String,channel:NativeChannel):List<NativeCredentialField> {
        require(kind in setOf("asr","llm"));check(channel.provider!="chatgpt_siwc" && channel.provider!="codex_oauth")
        return if(kind=="asr") when(channel.provider){
            "volcengine"->listOf(NativeCredentialField("volcengine.app_key","App Key"),NativeCredentialField("volcengine.access_key","Access Key"))
            "iflytek"->listOf(NativeCredentialField("xfyun.app_id","App ID"),NativeCredentialField("xfyun.api_key","API Key"))
            "tencent-cloud"->listOf(NativeCredentialField("tencent_cloud.app_id","App ID"),NativeCredentialField("tencent_cloud.secret_id","Secret ID"),NativeCredentialField("tencent_cloud.secret_key","Secret Key"))
            "whisper","bailian"->listOf(NativeCredentialField("asr.api_key","API Key"))
            else->emptyList()
        } else when(channel.provider) {
            "codex_oauth","chatgpt_siwc"->error("OAuth or login-bound provider credentials are not editable here")
            "lmstudio"->listOf(NativeCredentialField("ark.endpoint","Endpoint",false),NativeCredentialField("ark.model_id","Model",false))
            "gemini"->listOf(NativeCredentialField("ark.api_key","API Key"))
            else->listOf(NativeCredentialField("ark.api_key","API Key"),NativeCredentialField("ark.endpoint","Endpoint",false),NativeCredentialField("ark.model_id","Model",false))
        }
    }
    fun credentialCommand(kind:String,channel:NativeChannel,field:NativeCredentialField,value:String):NativeChannelCommand {
        val allowed=credentialFields(kind,channel);check(allowed.any{it.account==field.account});val secret=value.trim();require(secret.isNotEmpty())
        return NativeChannelCommand("set_credential",JSONObject().put("account",field.account).put("provider",channel.id).put("value",secret))
    }
    fun channelCommand(kind:String,channel:NativeChannel,action:NativeChannelAction,name:String?=null):NativeChannelCommand {
        require(kind in setOf("asr","llm")){"Unsupported channel kind"}
        require(channel.id.isNotBlank()){ "Missing channel identity" }
        check(channel.provider!="chatgpt_siwc"){"Login-bound channel actions are not connected"}
        val args=JSONObject().put("kind",kind).put("id",channel.id)
        return when(action){
            NativeChannelAction.PREFER->{
                check(channel.enabled){"Enable a channel before selecting it"}
                // Core reorders this known ID first and appends ALL other current
                // IDs. Never replace the list from a bounded/stale screen preview.
                NativeChannelCommand("reorder_channels",JSONObject().put("kind",kind).put("ids",JSONArray().put(channel.id)))
            }
            NativeChannelAction.TOGGLE_ENABLED->NativeChannelCommand("set_channel_enabled",args.put("enabled",!channel.enabled))
            NativeChannelAction.RENAME->{val value=name?.trim().orEmpty();require(value.isNotEmpty());NativeChannelCommand("rename_channel",args.put("name",value))}
            NativeChannelAction.DELETE->NativeChannelCommand("delete_channel",args)
            NativeChannelAction.SET_API_KEY->{
                val field=credentialFields(kind,channel).singleOrNull() ?: error("Provider requires multiple or non-API-key credentials")
                credentialCommand(kind,channel,field,name?.trim().orEmpty())
            }
        }
    }
    fun settings(value: Any): NativeSettings {
        val o = value as? JSONObject ?: error("Invalid preferences")
        return NativeSettings(o.getString("themeMode"), o.getInt("historyRetentionDays"), o.getBoolean("recordAudioForDebug"))
    }
    fun credentials(value: Any): NativeCredentialsStatus {
        val o=value as? JSONObject ?: error("Invalid credentials status")
        return NativeCredentialsStatus(o.getString("activeAsrProvider"),o.getString("activeLlmProvider"),o.getString("pipelineMode"),o.getBoolean("asrConfigured"),o.getBoolean("llmConfigured"),o.getBoolean("omniConfigured"))
    }
    fun providerDescriptors(value: Any): List<NativeProviderDescriptor> {
        val a=value as? JSONArray ?: error("Invalid provider descriptors")
        return (0 until a.length()).map { index ->
            val o=a.getJSONObject(index)
            NativeProviderDescriptor(o.getString("providerType"),o.getString("labelKey"),o.getString("authRequirement"),if(o.isNull("defaultEndpoint"))null else o.getString("defaultEndpoint"))
        }
    }
    fun localModels(value:Any): List<NativeLocalModel> {
        val a=value as? JSONArray ?: error("Invalid local models")
        return (0 until a.length()).map { index ->
            val o=a.getJSONObject(index); val target=o.getJSONObject("target")
            NativeLocalModel(target.getString("runtime"),target.getString("modelId"),o.getString("displayName"),o.getString("family"),if(o.isNull("mode"))null else o.getString("mode"),o.getBoolean("installed"),o.getLong("downloadedBytes"),if(o.isNull("sizeBytes"))null else o.getLong("sizeBytes"))
        }
    }
    fun settingsSnapshot(value:Any):NativeSettingsSnapshot {
        val o=value as? JSONObject?:error("Invalid settings snapshot")
        val revision=o.opt("revision")
        check(revision is Long || revision is Int){"Settings revision must be an integer"}
        val version=(revision as Number).toLong();check(version>=0){"Invalid settings revision"}
        val preferences=settings(o.getJSONObject("preferences"))
        check(preferences.retentionDays>=0){"Invalid history retention"}
        return NativeSettingsSnapshot(preferences,version)
    }
    fun themePatch(snapshot:NativeSettingsSnapshot,theme:String):JSONObject {
        require(theme in setOf("system","light","dark"))
        val edits=JSONObject()
        if(theme!=snapshot.preferences.theme)edits.put("/themeMode",theme)
        return JSONObject().put("edits",edits).put("expectedRevision",snapshot.revision)
    }
    fun retentionPatch(snapshot:NativeSettingsSnapshot,days:Int,debugAudio:Boolean):JSONObject {
        require(days>=0)
        val edits=JSONObject()
        if(days!=snapshot.preferences.retentionDays)edits.put("/historyRetentionDays",days)
        if(debugAudio!=snapshot.preferences.debugAudio)edits.put("/recordAudioForDebug",debugAudio)
        return JSONObject().put("edits",edits).put("expectedRevision",snapshot.revision)
    }
    fun completedMutation(value: Any): Boolean {
        check(value === JSONObject.NULL) { "Unexpected mutation reply" }; return true
    }
    fun createdVocabulary(value: Any): NativeVocabulary {
        val o = value as? JSONObject ?: error("Invalid created vocabulary")
        return NativeVocabulary(o.getString("id"), o.getString("phrase"), optional(o, "note"), o.getBoolean("enabled"))
    }
}

class MainUiCopy {
    private val chinese = java.util.Locale.getDefault().language.startsWith("zh")
    fun text(zh: String, en: String): String = if (chinese) zh else en
}
