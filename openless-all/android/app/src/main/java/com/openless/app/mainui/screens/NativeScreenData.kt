package com.openless.app.mainui.screens

import org.json.JSONArray
import org.json.JSONObject
import java.time.LocalDate

data class NativeMainCapabilities(val commands: Set<String>, val voice: Boolean, val overlay: Boolean,
                                  val readyForDistribution: Boolean)
data class NativeHistoryRecord(val id: String, val createdAt: String, val raw: String, val finalText: String,
                               val hasAudio: Boolean?, val durationMs: Long? = null, val errorCode: String? = null,
                               val asrTranscript: String? = null) {
    /** Null means an older record; an explicitly empty ASR result remains empty. */
    val original: String get() = asrTranscript ?: raw
}
enum class NativeVocabularySource { LEARNED, MANUAL, UNKNOWN }
data class NativeVocabulary(val id: String, val phrase: String, val note: String, val enabled: Boolean,
                            val source: NativeVocabularySource = NativeVocabularySource.UNKNOWN)
data class NativeLanguage(val code: String, val name: String)
data class NativeTranslationConfig(val target: String, val effective: Boolean, val revision: Long,
                                   val writable: Boolean, val catalog: List<NativeLanguage>)
data class NativeStyle(val id: String, val name: String, val description: String, val enabled: Boolean, val active: Boolean = false, val originPackId: String? = null,
                       val kind: String = "unknown", val version: String = "", val baseMode: String = "", val author: String = "") {
    val removable get() = kind == "imported"
    val builtin get() = kind == "builtin"
    val raw get() = id == "builtin.raw"
}
data class NativeStyleExample(val title: String, val input: String, val output: String)
data class NativeInstalledStyleDetail(val style: NativeStyle, val prompt: String, val examples: List<NativeStyleExample>)
data class NativeMarketPack(val id: String, val name: String, val description: String, val author: String,
                            val version: String, val baseMode: String, val tags: List<String>, val downloads: Long?, val likes: Long?)
data class NativeMarketDetail(val pack: NativeMarketPack, val prompt: String)
data class NativeActivityDay(val date: String, val count: Long, val chars: Long, val durationMs: Long)
data class NativeTrendPoint(val date: String, val label: String, val count: Long, val fraction: Float)
data class NativeOverviewTrend(val points: List<NativeTrendPoint>, val totalCount: Long)
data class NativeOverviewActivity(val today: NativeActivityDay, val week: NativeOverviewTrend,
                                  val month: NativeOverviewTrend, val totalChars: Long = today.chars,
                                  val totalCount: Long = today.count, val totalDurationMs: Long = today.durationMs) {
    /** Explicit UI estimate against 40 characters/minute typing, not measured time saved. */
    val estimatedSavedMinutes: Long get() = ((totalChars.toDouble() / 40.0 - totalDurationMs / 60000.0)
        .coerceAtLeast(0.0)).toLong()
    val averageDurationMs: Long = if (today.count == 0L) 0L else today.durationMs / today.count
}
data class NativeChannel(val id: String, val name: String, val provider: String, val enabled: Boolean, val lastTestOk: Boolean? = null)
enum class NativeChannelAction { PREFER, TOGGLE_ENABLED, RENAME, DELETE, SET_API_KEY }
data class NativeChannelCommand(val command:String,val args:JSONObject)
data class NativeSettings(val theme: String, val retentionDays: Int, val debugAudio: Boolean,
                          val overlayMode: String = "background", val overlayActivation: String = "tap", val overlaySize: Int = 72,
                          val pipelineMode: String = "traditional", val multimodalEnabled: Boolean = false,
                          val localFallback: Boolean = false, val historyMaxEntries: Int? = null,
                          val cursorContextEnabled: Boolean = true, val polishSkipMaxChars: Int = 0,
                          val polishContextWindowMinutes: Int = 5, val polishStrategyEnabled: Boolean = false)
data class NativeSettingsSnapshot(val preferences:NativeSettings,val revision:Long)
data class NativeCredentialsStatus(val activeAsrProvider:String,val activeLlmProvider:String,val pipelineMode:String,val asrConfigured:Boolean,val llmConfigured:Boolean,val omniConfigured:Boolean)
data class NativeProviderDescriptor(val providerType:String,val labelKey:String,val authRequirement:String,val defaultEndpoint:String?, val defaultModel: String? = null, val staticModels: List<String> = emptyList(), val endpointPresets: List<String> = emptyList())
data class NativeLocalModel(val runtime:String,val modelId:String,val displayName:String,val family:String,val mode:String?,val installed:Boolean,val downloadedBytes:Long,val sizeBytes:Long?,
                            val supportedMirrors: List<String> = listOf("huggingface", "hf-mirror"))
data class NativeCredentialField(val account:String,val label:String,val secret:Boolean=true)
data class NativeListPage<T>(val total: Int, val items: List<T>, val activeChannelId: String? = null, val activeChannelReady: Boolean = true)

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
            o.getString("finalText"), if (o.isNull("hasAudioRecording")) null else o.getBoolean("hasAudioRecording"),
            if (o.isNull("durationMs")) null else o.getLong("durationMs").takeIf { it >= 0 },
            optional(o, "errorCode").takeIf { it.isNotBlank() },
            if (o.isNull("asrTranscript")) null else o.getString("asrTranscript"))
    }
    /** Legacy history is a complete array; decode all pages before applying UI search. */
    fun completeHistory(value: Any): NativeListPage<NativeHistoryRecord> {
        val array = value as? JSONArray ?: error("Invalid native history list")
        val items = (0 until array.length()).chunked(100).flatMap { indices ->
            history(JSONArray().apply { indices.forEach { put(array.getJSONObject(it)) } }).items
        }
        return NativeListPage(array.length(), items)
    }
    /** Identity lookup for restoring details on older hosts, beyond the 100-row UI preview. */
    fun historyRecord(value: Any, id: String): NativeHistoryRecord? {
        val array = value as? JSONArray ?: error("Invalid native history list")
        for (index in 0 until array.length()) {
            val record = array.getJSONObject(index)
            if (record.getString("id") == id) return history(JSONArray().put(record)).items.single()
        }
        return null
    }
    fun historyPage(value: Any): NativeListPage<NativeHistoryRecord> {
        val o=value as? JSONObject ?: error("Invalid native history page")
        val total=o.getInt("total");check(total>=0){"Invalid history total"}
        val items=history(o.getJSONArray("items"))
        check(items.items.size<=100 && items.items.size<=total){"Invalid history page size"}
        return NativeListPage(total,items.items)
    }
    private fun vocabularyEntry(o: JSONObject): NativeVocabulary {
        val note = optional(o, "note")
        // Match Core's exact learning marker for older hosts. Unknown explicit sources stay unknown.
        val source = if (o.isNull("source")) {
            if (note == "从手改中自动收集") NativeVocabularySource.LEARNED else NativeVocabularySource.MANUAL
        } else when (o.getString("source")) {
            "learned" -> NativeVocabularySource.LEARNED
            "manual" -> NativeVocabularySource.MANUAL
            else -> NativeVocabularySource.UNKNOWN
        }
        return NativeVocabulary(o.getString("id"), o.getString("phrase"), note, o.getBoolean("enabled"), source)
    }
    fun vocabulary(value: Any): NativeListPage<NativeVocabulary> = bounded(value, ::vocabularyEntry)
    fun vocabularyPage(value: Any): NativeListPage<NativeVocabulary> {
        val o = value as JSONObject
        val items = rows(o.getJSONArray("items"), ::vocabularyEntry)
        val total = o.getInt("total")
        check(total >= items.size && items.size <= 100)
        return NativeListPage(total, items)
    }
    fun translationConfig(value: Any): NativeTranslationConfig {
        val o = value as JSONObject
        val catalog = rows(o.getJSONArray("catalog")) { NativeLanguage(it.getString("code"), it.getString("nativeName")) }
        val revision = o.getLong("revision")
        check(revision >= 0 && catalog.isNotEmpty() && catalog.all { it.code.isNotBlank() && it.name.isNotBlank() })
        return NativeTranslationConfig(o.getString("targetLanguage"), o.getBoolean("effective"), revision,
            o.optBoolean("writable"), catalog)
    }
    fun translationPatch(config: NativeTranslationConfig, target: String): JSONObject {
        require(config.writable && (target.isEmpty() || config.catalog.any { it.name == target }))
        return JSONObject().put("expectedRevision", config.revision)
            .put("edits", JSONObject().put("/translationTargetLanguage", target))
    }
    fun translationSaved(value: Any, config: NativeTranslationConfig, target: String): Boolean {
        val o = value as JSONObject
        check(o.getLong("revision") > config.revision && o.getJSONObject("preferences").getString("translationTargetLanguage") == target)
        return true
    }
    private fun style(o: JSONObject) = NativeStyle(o.getString("id"), o.getString("name"),
        o.getString("description"), o.getBoolean("enabled"), o.optBoolean("active"), optional(o, "originPackId").takeIf { it.isNotBlank() },
        optional(o, "kind").ifBlank { "unknown" }, optional(o, "version"), optional(o, "baseMode"), optional(o, "author"))
    fun styles(value: Any): NativeListPage<NativeStyle> = bounded(value, ::style)
    fun installedStyles(value: Any): List<NativeStyle> = rows(value, ::style)
    fun installedStyleDetail(value: Any): NativeInstalledStyleDetail {
        val o = value as JSONObject
        val examples = o.optJSONArray("examples") ?: JSONArray()
        return NativeInstalledStyleDetail(style(o), o.optString("prompt"), (0 until examples.length()).map { index ->
            val e = examples.getJSONObject(index)
            NativeStyleExample(optional(e, "title"), e.getString("input"), e.getString("output"))
        })
    }
    private fun marketPack(o: JSONObject) = NativeMarketPack(o.getString("id"), o.getString("name"),
        optional(o, "description"), optional(o, "authorLogin"), optional(o, "version"), optional(o, "baseMode"),
        o.optJSONArray("tags")?.let { tags -> (0 until minOf(tags.length(), 16)).mapNotNull { tags.optString(it).takeIf(String::isNotBlank) } }.orEmpty(),
        if (o.isNull("downloadCount")) null else o.getLong("downloadCount"),
        if (o.isNull("likeCount")) null else o.getLong("likeCount"))
    fun marketplace(value: Any): List<NativeMarketPack> {
        check((value as JSONArray).length() <= 200) { "Marketplace result exceeds supported limit" }
        return rows(value, ::marketPack)
    }
    fun marketplaceDetail(value: Any): NativeMarketDetail {
        val o = value as JSONObject
        return NativeMarketDetail(marketPack(o), optional(o, "prompt"))
    }
    fun installedMatch(styles: List<NativeStyle>, id: String): NativeStyle? = styles
        .filter { it.id == id || it.originPackId == id }.let { matches -> matches.firstOrNull { it.active } ?: matches.firstOrNull() }
    fun activity(value: Any): List<NativeActivityDay> = rows(value) { o ->
        NativeActivityDay(o.getString("date"), o.getLong("count"), o.getLong("chars"), o.getLong("durationMs")).also {
            check(it.count >= 0 && it.chars >= 0 && it.durationMs >= 0) { "Negative activity totals" }
        }
    }
    /** Worker-side snapshot: parse each day once, fill calendar gaps (not 24-hour offsets),
     * and cache both ranges and bar heights. No history-retention total is inferred here. */
    fun overviewActivity(value: Any, today: LocalDate = LocalDate.now()): NativeOverviewActivity {
        val byDate = linkedMapOf<LocalDate, NativeActivityDay>()
        activity(value).forEach { day ->
            val date = LocalDate.parse(day.date)
            check(date.toString() == day.date) { "Non-canonical activity date" }
            check(byDate.put(date, day) == null) { "Duplicate activity date" }
        }
        fun trend(length: Int): NativeOverviewTrend {
            val days = (length - 1 downTo 0).map { today.minusDays(it.toLong()) }
            val counts = days.map { byDate[it]?.count ?: 0L }
            val peak = counts.maxOrNull() ?: 0L
            return NativeOverviewTrend(days.mapIndexed { index, date ->
                NativeTrendPoint(date.toString(), "${date.monthValue}/${date.dayOfMonth}", counts[index],
                    if (peak == 0L) 0f else (counts[index].toDouble() / peak).toFloat())
            }, counts.fold(0L) { total, count -> Math.addExact(total, count) })
        }
        val recorded = byDate.filterKeys { !it.isAfter(today) }.values
        return NativeOverviewActivity(byDate[today] ?: NativeActivityDay(today.toString(), 0, 0, 0), trend(7), trend(30),
            recorded.fold(0L) { sum, day -> Math.addExact(sum, day.chars) },
            recorded.fold(0L) { sum, day -> Math.addExact(sum, day.count) },
            recorded.fold(0L) { sum, day -> Math.addExact(sum, day.durationMs) })
    }
    fun channels(value: Any): NativeListPage<NativeChannel> {
        val page = bounded(if (value is JSONObject) value.getJSONArray("items") else value) { o -> NativeChannel(o.getString("id"), o.getString("name"), o.getString("providerType"), o.getBoolean("enabled"), o.optJSONObject("lastTest")?.let { if(it.opt("ok") is Boolean) it.getBoolean("ok") else null }) }
        val o = value as? JSONObject
        return page.copy(activeChannelId = o?.optString("activeChannelId")?.takeIf(String::isNotBlank),
            activeChannelReady = o?.optBoolean("activeChannelReady", true) ?: true)
    }
    fun validProviderEndpoint(value: String, provider: NativeProviderDescriptor): Boolean {
        val schemes = listOfNotNull(provider.defaultEndpoint).plus(provider.endpointPresets)
            .mapNotNull { runCatching { java.net.URI(it).scheme?.lowercase(java.util.Locale.ROOT) }.getOrNull() }.toSet()
        return validProviderEndpoint(value, allowWebSocket = schemes.any { it in setOf("ws", "wss") })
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
    fun modelNames(values: JSONArray): List<String> = (0 until minOf(values.length(), 500))
        .mapNotNull { values.optString(it).takeIf { value -> value.isNotBlank() && value.length <= 512 && value.none(Char::isISOControl) } }.distinct()
    fun listModels(value: Any): List<String> = modelNames((value as JSONObject).getJSONArray("models"))
    fun pipelinePatch(snapshot: NativeSettingsSnapshot, multimodal: Boolean): JSONObject = JSONObject()
        .put("expectedRevision", snapshot.revision).put("edits", JSONObject()
            .put("/pipelineMode", if (multimodal) "multimodal" else "traditional").put("/multimodalPipelineEnabled", multimodal))
    fun editorCredentialFields(kind: String, channel: NativeChannel): List<NativeCredentialField> {
        if (kind == "omni") return listOf(NativeCredentialField("omni.endpoint", "Base URL", false),
            NativeCredentialField("omni.model", "Model", false), NativeCredentialField("omni.api_key", "API Key"))
        if (kind == "llm") {
            val current = credentialFields(kind, channel)
            return (listOf(NativeCredentialField("ark.endpoint", "Base URL", false),
                NativeCredentialField("ark.model_id", "Model", false), NativeCredentialField("ark.api_key", "API Key")) + current).distinctBy { it.account }
        }
        require(kind == "asr")
        if (channel.provider.startsWith("local-") || channel.provider.startsWith("experimental-") ||
            channel.provider.startsWith("foundry-") || channel.provider in setOf("sherpa-onnx-local", "apple-speech")) return emptyList()
        val auth = credentialFields(kind, channel).ifEmpty { listOf(NativeCredentialField("asr.api_key", "API Key")) }
        return listOf(NativeCredentialField("asr.endpoint", "Base URL", false),
            NativeCredentialField("asr.model", "Model", false)) + auth
    }
    /** Mirrors Core provider_rules::api_key_required; vendor presets are not custom endpoints. */
    fun optionalProviderKey(provider: NativeProviderDescriptor, endpoint: String): Boolean {
        fun normalize(value: String) = value.trim().trimEnd('/').removeSuffix("/chat/completions")
            .removeSuffix("/responses").removeSuffix("/messages").trimEnd('/').lowercase(java.util.Locale.ROOT)
        fun matchesPreset(preset: String): Boolean = runCatching {
            val current = java.net.URI(endpoint.trim()); val target = java.net.URI(preset)
            fun port(uri: java.net.URI) = if (uri.port >= 0) uri.port else if (uri.scheme.equals("https", true)) 443 else 80
            fun path(uri: java.net.URI): String {
                val base = uri.path.orEmpty().trimEnd('/')
                val suffix = listOf("/chat/completions", "/responses", "/messages", "/models").firstOrNull { base.endsWith(it) }
                return (if (suffix == null) base else base.removeSuffix(suffix)).removeSuffix("/v3")
            }
            current.scheme.equals(target.scheme, true) && current.host.equals(target.host, true) &&
                port(current) == port(target) && current.rawUserInfo == null && current.rawQuery == null && current.rawFragment == null &&
                path(current) == path(target)
        }.getOrDefault(false)
        return when (provider.authRequirement) {
            "none", "endpoint_model_optional_api_key" -> true
            "api_key_unless_custom_endpoint" -> endpoint.isNotBlank() &&
                provider.defaultEndpoint?.let { normalize(it) == normalize(endpoint) } != true &&
                provider.endpointPresets.none(::matchesPreset)
            else -> false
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
        return NativeSettings(o.getString("themeMode"), o.getInt("historyRetentionDays"), o.getBoolean("recordAudioForDebug"),
            o.optString("androidOverlayTrigger", "background").let { if (it == "keyboard") "background" else it },
            o.optString("androidOverlayActivationMode", "tap"), o.optInt("androidOverlaySizeDp", 72).coerceIn(48, 120),
            o.optString("pipelineMode", "traditional"), o.optBoolean("multimodalPipelineEnabled"), o.optBoolean("localAsrFallbackEnabled"),
            if (o.isNull("historyMaxEntries")) null else o.getInt("historyMaxEntries"),
            o.optBoolean("cursorContextEnabled", true), o.optInt("polishSkipMaxChars", 0),
            o.optInt("polishContextWindowMinutes", 5), o.optBoolean("polishStrategyEnabled", false))
    }
    fun credentials(value: Any): NativeCredentialsStatus {
        val o=value as? JSONObject ?: error("Invalid credentials status")
        return NativeCredentialsStatus(o.getString("activeAsrProvider"),o.getString("activeLlmProvider"),o.getString("pipelineMode"),o.getBoolean("asrConfigured"),o.getBoolean("llmConfigured"),o.getBoolean("omniConfigured"))
    }
    fun providerDescriptors(value: Any): List<NativeProviderDescriptor> {
        val a=value as? JSONArray ?: error("Invalid provider descriptors")
        return (0 until a.length()).map { index ->
            val o=a.getJSONObject(index)
            NativeProviderDescriptor(o.getString("providerType"),o.getString("labelKey"),o.getString("authRequirement"),if(o.isNull("defaultEndpoint"))null else o.getString("defaultEndpoint"),
                if(o.isNull("defaultModel")) null else o.getString("defaultModel"),
                o.optJSONArray("staticModels")?.let(::modelNames).orEmpty(),
                o.optJSONArray("endpointPresets")?.let { presets -> (0 until presets.length()).mapNotNull { presets.optJSONObject(it)?.optString("endpoint")?.takeIf(String::isNotBlank) } }.orEmpty())
        }
    }
    fun localModels(value:Any): List<NativeLocalModel> {
        val a=value as? JSONArray ?: error("Invalid local models")
        return (0 until a.length()).map { index ->
            val o=a.getJSONObject(index); val target=o.getJSONObject("target")
            NativeLocalModel(target.getString("runtime"),target.getString("modelId"),o.getString("displayName"),o.getString("family"),if(o.isNull("mode"))null else o.getString("mode"),o.getBoolean("installed"),o.getLong("downloadedBytes"),if(o.isNull("sizeBytes"))null else o.getLong("sizeBytes"),
                o.optJSONArray("supportedMirrors")?.let { mirrors -> (0 until mirrors.length()).map { mirrors.getString(it) }
                    .filter { it in setOf("huggingface", "hf-mirror", "modelscope", "github-release") }.distinct() }
                    ?: listOf("huggingface", "hf-mirror"))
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
    fun historyCountPatch(snapshot: NativeSettingsSnapshot, count: Int): JSONObject {
        require(count in 5..200)
        return JSONObject().put("expectedRevision", snapshot.revision).put("edits", JSONObject().apply {
            if (count != (snapshot.preferences.historyMaxEntries ?: 200)) put("/historyMaxEntries", count)
        })
    }
    fun overlayPatch(snapshot: NativeSettingsSnapshot, mode: String): JSONObject {
        require(mode in setOf("always", "background", "never"))
        return JSONObject().put("expectedRevision", snapshot.revision)
            .put("edits", JSONObject().put("/androidOverlayTrigger", mode))
    }
    fun validProviderEndpoint(value: String, allowWebSocket: Boolean = false): Boolean = runCatching {
        val uri = java.net.URI(value)
        if (uri.host.isNullOrBlank()) return@runCatching false
        // Core supports explicit HTTP endpoints, including LAN-hosted LM Studio servers.
        (uri.scheme.equals("https", true) || uri.scheme.equals("http", true) ||
            (allowWebSocket && uri.scheme.lowercase() in setOf("ws", "wss"))) &&
            uri.rawUserInfo == null && uri.rawQuery == null && uri.rawFragment == null
    }.getOrDefault(false)
    fun completedMutation(value: Any): Boolean {
        check(value === JSONObject.NULL) { "Unexpected mutation reply" }; return true
    }
    fun createdVocabulary(value: Any): NativeVocabulary = vocabularyEntry(value as JSONObject)
}

class MainUiCopy {
    fun text(zh: String, en: String): String = when (java.util.Locale.getDefault().language) {
        "zh" -> zh
        "ja" -> NativeJapaneseCopy.text(en)
        else -> en
    }
}
