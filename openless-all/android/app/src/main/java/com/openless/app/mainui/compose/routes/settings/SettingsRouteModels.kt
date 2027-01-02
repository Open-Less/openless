package com.openless.app.mainui.compose.routes.settings

import androidx.compose.runtime.Immutable
import com.openless.app.mainui.screens.NativeSettingsSnapshot

const val SETTINGS_ROUTE_MAX_QUERY_LENGTH = 120
const val SETTINGS_ROUTE_MAX_ERROR_LENGTH = 240
const val SETTINGS_ROUTE_VERSION = "OpenLess 0.1.0"

@Immutable
data class SettingsRouteSnapshot(
    val theme: SettingsRouteTheme,
    val retentionDays: Int,
    val debugAudio: Boolean,
    val revision: Long,
) {
    init {
        require(retentionDays >= 0) { "Retention days must be non-negative" }
        require(revision >= 0L) { "Settings revision must be non-negative" }
    }

    companion object {
        fun fromNative(value: NativeSettingsSnapshot): SettingsRouteSnapshot? = runCatching {
            SettingsRouteSnapshot(
                theme = SettingsRouteTheme.fromWire(value.preferences.theme) ?: error("Unknown theme"),
                retentionDays = value.preferences.retentionDays,
                debugAudio = value.preferences.debugAudio,
                revision = value.revision,
            )
        }.getOrNull()
    }
}

enum class SettingsRouteTheme(val wireValue: String, val label: String) {
    SYSTEM("system", "System"),
    LIGHT("light", "Light"),
    DARK("dark", "Dark");

    fun displayName(chinese: Boolean): String = if (!chinese) label else when (this) {
        SYSTEM -> "跟随系统"
        LIGHT -> "浅色"
        DARK -> "深色"
    }

    companion object {
        fun fromWire(value: String): SettingsRouteTheme? = values().firstOrNull { it.wireValue == value }
    }
}

@Immutable
data class SettingsRouteSearchRow(
    val id: String,
    val title: String,
    val value: String? = null,
    val keywords: String = "",
    val destination: SettingsRowDestination = SettingsRowDestination.Appearance,
) {
    fun matches(query: String): Boolean {
        val normalizedQuery = query.trim()
        return normalizedQuery.isBlank() ||
            "$title $keywords ${value.orEmpty()}".contains(normalizedQuery, ignoreCase = true)
    }
}

enum class SettingsRowDestination {
    Keyboard, Voice, Schemes, Layout, Feedback, Typing, Hardware, Computer, Appearance, Retention, DebugAudio,
    Help, ReleaseNotes, Privacy, Licenses,
}

@Immutable
data class SettingsRouteSearchSections(
    val input: List<SettingsRouteSearchRow>,
    val appearance: List<SettingsRouteSearchRow>,
    val retention: List<SettingsRouteSearchRow>,
    val about: List<SettingsRouteSearchRow>,
    val showTrial: Boolean = false,
    val speech: List<SettingsRouteSearchRow> = emptyList(),
    val devices: List<SettingsRouteSearchRow> = emptyList(),
) {
    val showSave: Boolean get() = appearance.isNotEmpty() || retention.isNotEmpty()
    val hasVisibleSections: Boolean
        get() = showTrial || input.isNotEmpty() || speech.isNotEmpty() || devices.isNotEmpty() || appearance.isNotEmpty() || retention.isNotEmpty() || about.isNotEmpty()
}

fun settingsRouteSearchSections(
    snapshot: SettingsRouteSnapshot,
    query: String,
    draft: SettingsRouteDraft = SettingsRouteDraft.from(snapshot),
    chinese: Boolean = false,
): SettingsRouteSearchSections {
    fun input(id: String, zh: String, en: String, keywords: String, destination: SettingsRowDestination) =
        SettingsRouteSearchRow(id, if (chinese) zh else en, keywords = "$zh $en $keywords", destination = destination)

    fun matched(rows: List<SettingsRouteSearchRow>): List<SettingsRouteSearchRow> = rows.filter { it.matches(query) }

    // High-frequency keyboard and speech/polishing first; device and remote
    // entries grouped together; diagnostics-related retention/debug last via
    // section order in the UI. Route IDs and destinations are unchanged.
    val keyboardRows = matched(
        listOf(
            input("keyboard", "添加 OpenLess 键盘", "Add OpenLess Keyboard", "install enable 启用 键盘设置", SettingsRowDestination.Keyboard),
            input("schemes", "输入方案与词库", "Input schemes & dictionaries",
                "dictionary fuzzy Pinyin Wubi local terms 拼音 模糊音 模糊拼音 九键 双拼 五笔 本地词库 词库", SettingsRowDestination.Schemes),
            input("layout", "外观与布局", "Appearance & layout",
                "height toolbar number row one-handed mode floating font size 键盘高度 工具栏 字号 数字行 悬浮 单手模式", SettingsRowDestination.Layout),
            input("feedback", "按键反馈与手势", "Key feedback & gestures",
                "sound vibration glide typing handwriting long press 声音 振动 震动 长按 滑动 气泡 滑行输入 手写", SettingsRowDestination.Feedback),
            input("typing", "打字习惯", "Typing habits",
                "typing settings 英文与自动排版 英文单词提示 英文句首自动大写 双击空格插入句号 中英自动空格 中数自动空格 短信验证码提示 " +
                    "word suggestions capitalize sentences double-space for a period automatic spacing SMS code suggestions", SettingsRowDestination.Typing),
        ),
    )
    val speechRows = matched(
        listOf(
            input("voice", "语音、润色与翻译", "Speech, polishing and translation",
                "语音设置 microphone speech voice polishing 润色 润色模型 翻译 文本模型 识别引擎 provider asr llm omni sherpa 麦克风", SettingsRowDestination.Voice),
        ),
    )
    val deviceRows = matched(
        listOf(
            input("hardware", "外接键盘", "External keyboard",
                "hardware 物理键盘 单按 Shift 切换中英文 Ctrl + 空格切换中英文 语音快捷键 数字小键盘选词 " +
                    "Tap Shift Ctrl + Space Ctrl+Space voice shortcuts Ctrl+Shift+V F4 number pad 设备", SettingsRowDestination.Hardware),
            input("computer", "连接电脑", "Connect to computer", "pair LAN 输入到电脑 局域网 配对 扫码 远程 设备 remote", SettingsRowDestination.Computer),
        ),
    )
    return SettingsRouteSearchSections(
        showTrial = "空白试打 立即试打 Blank typing test Try now".contains(query.trim(), ignoreCase = true),
        input = keyboardRows,
        speech = speechRows,
        devices = deviceRows,
        appearance = matched(
            listOf(
                SettingsRouteSearchRow(
                    "appearance",
                    "Language & appearance",
                    value = draft.theme.label,
                    keywords = "theme language accent 语言 外观 主题 浅色 深色 跟随系统",
                    destination = SettingsRowDestination.Appearance,
                ),
            ),
        ),
        retention = matched(
            listOf(
                SettingsRouteSearchRow(
                    "retention",
                    "History retention days",
                    value = draft.retentionDaysText,
                    keywords = "history retention records 历史记录 保留天数",
                    destination = SettingsRowDestination.Retention,
                ),
                SettingsRouteSearchRow(
                    "debug-audio",
                    "Retain debug audio",
                    value = if (draft.debugAudio) "On" else "Off",
                    keywords = "debug recording audio 保留调试音频 录音",
                    destination = SettingsRowDestination.DebugAudio,
                ),
            ),
        ),
        about = matched(
            listOf(
                input("help", "帮助中心", "Help center", "documentation 文档", SettingsRowDestination.Help),
                input("release-notes", "更新日志", "Release notes", "updates 版本说明", SettingsRowDestination.ReleaseNotes),
                input("privacy", "隐私与数据", "Privacy & data", "security 安全", SettingsRowDestination.Privacy),
                input("license", "开源许可", "Open source licenses", "license 许可证", SettingsRowDestination.Licenses),
            ),
        ),
    )
}

@Immutable
data class SettingsRouteDraft(
    val baseRevision: Long,
    val theme: SettingsRouteTheme,
    val retentionDaysText: String,
    val debugAudio: Boolean,
) {
    init {
        require(baseRevision >= 0L) { "Draft revision must be non-negative" }
    }

    val retentionDays: Int? get() = retentionDaysText.toIntOrNull()?.takeIf { it >= 0 }
    val validationMessage: String?
        get() = when {
            retentionDaysText.isBlank() -> "Retention days are required."
            retentionDays == null -> "Retention days must be a non-negative integer."
            else -> null
        }

    companion object {
        const val MAX_RETENTION_INPUT_LENGTH = 10

        fun from(snapshot: SettingsRouteSnapshot): SettingsRouteDraft = SettingsRouteDraft(
            baseRevision = snapshot.revision,
            theme = snapshot.theme,
            retentionDaysText = snapshot.retentionDays.toString(),
            debugAudio = snapshot.debugAudio,
        )
    }
}

@Immutable
data class SettingsRouteEdits(
    val theme: SettingsRouteTheme? = null,
    val retentionDays: Int? = null,
    val debugAudio: Boolean? = null,
) {
    val isEmpty: Boolean get() = theme == null && retentionDays == null && debugAudio == null

    /** True when every requested field is represented by the returned authoritative document. */
    fun isReflectedIn(snapshot: SettingsRouteSnapshot): Boolean =
        (theme == null || theme == snapshot.theme) &&
            (retentionDays == null || retentionDays == snapshot.retentionDays) &&
            (debugAudio == null || debugAudio == snapshot.debugAudio)

    companion object {
        fun between(snapshot: SettingsRouteSnapshot, draft: SettingsRouteDraft): SettingsRouteEdits? {
            if (snapshot.revision != draft.baseRevision) return null
            val days = draft.retentionDays ?: return null
            return SettingsRouteEdits(
                theme = draft.theme.takeIf { it != snapshot.theme },
                retentionDays = days.takeIf { it != snapshot.retentionDays },
                debugAudio = draft.debugAudio.takeIf { it != snapshot.debugAudio },
            )
        }
    }
}

@Immutable
data class SettingsRouteSaveRequest(
    val expectedRevision: Long,
    val edits: SettingsRouteEdits,
) {
    init {
        require(!edits.isEmpty) { "At least one settings edit is required" }
    }

    /**
     * True only when the returned document can belong to this request. The native
     * `update_setting_fields` contract is a strict compare-and-swap on
     * [expectedRevision], so an accepted commit always lands on a later revision;
     * the exact delta is not typed, so require a strict advance. The document must
     * also reflect every field this request asked to change.
     */
    fun acceptsCompletion(snapshot: SettingsRouteSnapshot): Boolean =
        snapshot.revision > expectedRevision && edits.isReflectedIn(snapshot)
}

/** Save request context retained while a [SettingsRouteEffect.Save] is in flight. */
@Immutable
data class SettingsRoutePendingSave(
    val generation: Long,
    val request: SettingsRouteSaveRequest,
) {
    init {
        require(generation >= 0L) { "Pending save generation must be non-negative" }
    }
}

sealed interface SettingsRouteLoad {
    data object Loading : SettingsRouteLoad

    @Immutable
    data class Ready(val snapshot: SettingsRouteSnapshot) : SettingsRouteLoad

    @Immutable
    data class Error(val message: String) : SettingsRouteLoad

    @Immutable
    data class Unavailable(val reason: String) : SettingsRouteLoad
}

internal fun settingsFeedbackText(feedback: SettingsRouteFeedback, chinese: Boolean): String = when (feedback) {
    SettingsRouteFeedback.Idle -> ""
    SettingsRouteFeedback.Saving -> if (chinese) "正在保存设置…" else "Saving settings…"
    is SettingsRouteFeedback.Saved -> if (chinese) "设置已保存（修订版 ${feedback.revision}）" else "Settings saved (revision ${feedback.revision})."
    is SettingsRouteFeedback.Error -> if (chinese) "保存失败：${feedback.message}" else "Save failed: ${feedback.message}"
    is SettingsRouteFeedback.Conflict -> if (chinese) "设置已在其他位置更改，请重新加载后再编辑。" else "Settings changed elsewhere. Reload before saving this draft."
    is SettingsRouteFeedback.Validation -> if (!chinese) feedback.message else when (feedback.message) {
        "Retention days are required." -> "请填写历史记录保留天数。"
        "Retention days must be a non-negative integer." -> "历史记录保留天数必须是非负整数。"
        else -> feedback.message
    }
    SettingsRouteFeedback.NoChanges -> if (chinese) "没有需要保存的更改。" else "No settings changes to save."
    is SettingsRouteFeedback.Uncertain -> if (chinese) "保存结果未确认，请重新加载设置。${feedback.message}" else feedback.message
}

sealed interface SettingsRouteFeedback {
    data object Idle : SettingsRouteFeedback
    data object Saving : SettingsRouteFeedback
    data class Saved(val revision: Long) : SettingsRouteFeedback
    data class Error(val message: String) : SettingsRouteFeedback
    data class Conflict(val expectedRevision: Long, val actualRevision: Long?) : SettingsRouteFeedback
    data class Validation(val message: String) : SettingsRouteFeedback
    data object NoChanges : SettingsRouteFeedback
    data class Uncertain(val message: String) : SettingsRouteFeedback
}

@Immutable
data class SettingsRouteState(
    val load: SettingsRouteLoad = SettingsRouteLoad.Loading,
    val draft: SettingsRouteDraft? = null,
    val feedback: SettingsRouteFeedback = SettingsRouteFeedback.Idle,
    val query: String = "",
    val requestGeneration: Long = 0L,
    val saveGeneration: Long = 0L,
    val pendingSave: SettingsRoutePendingSave? = null,
) {
    init {
        require(query.length <= SETTINGS_ROUTE_MAX_QUERY_LENGTH) { "Settings query is too long" }
        require(requestGeneration >= 0L) { "Settings request generation must be non-negative" }
        require(saveGeneration >= 0L) { "Settings save generation must be non-negative" }
        require(pendingSave == null || pendingSave.generation == saveGeneration) {
            "Pending save must match the save generation"
        }
        require(pendingSave == null || feedback is SettingsRouteFeedback.Saving) {
            "Pending save requires saving feedback"
        }
    }

    val canEdit: Boolean
        get() = load is SettingsRouteLoad.Ready && feedback !is SettingsRouteFeedback.Saving &&
            feedback !is SettingsRouteFeedback.Uncertain

    /** True until a successful authoritative read resolves the last unconfirmed save. */
    val hasUnresolvedSaveFence: Boolean
        get() = pendingSave != null || feedback is SettingsRouteFeedback.Uncertain

    fun saveRequest(): SettingsRouteSaveRequest? {
        val snapshot = (load as? SettingsRouteLoad.Ready)?.snapshot ?: return null
        val currentDraft = draft ?: return null
        if (!canEdit) return null
        val edits = SettingsRouteEdits.between(snapshot, currentDraft) ?: return null
        return edits.takeUnless { it.isEmpty }?.let { SettingsRouteSaveRequest(snapshot.revision, it) }
    }

    companion object {
        fun initial(): SettingsRouteState = SettingsRouteState()
        fun ready(snapshot: SettingsRouteSnapshot): SettingsRouteState = SettingsRouteState(
            load = SettingsRouteLoad.Ready(snapshot),
            draft = SettingsRouteDraft.from(snapshot),
        )
    }
}

sealed interface SettingsRouteIntent {
    data class SearchChanged(val value: String) : SettingsRouteIntent
    data class SetTheme(val theme: SettingsRouteTheme) : SettingsRouteIntent
    data class SetRetentionDaysText(val value: String) : SettingsRouteIntent
    data class SetDebugAudio(val enabled: Boolean) : SettingsRouteIntent
    data object Save : SettingsRouteIntent
    data object RetryLoad : SettingsRouteIntent
    data class LoadSucceeded(val generation: Long, val snapshot: SettingsRouteSnapshot) : SettingsRouteIntent
    data class LoadFailed(val generation: Long, val message: String) : SettingsRouteIntent
    data class SaveSucceeded(val generation: Long, val snapshot: SettingsRouteSnapshot) : SettingsRouteIntent
    data class SaveFailed(val generation: Long, val failure: SettingsRouteSaveFailure) : SettingsRouteIntent
    data class Restore(
        val query: String,
        val draft: SettingsRouteDraft?,
        val snapshot: SettingsRouteSnapshot? = null,
        val pendingSave: SettingsRoutePendingSave? = null,
        val uncertain: Boolean = false,
    ) : SettingsRouteIntent
}

sealed interface SettingsRouteSaveFailure {
    data class Error(val message: String) : SettingsRouteSaveFailure
    data class Conflict(val expectedRevision: Long, val actualRevision: Long?) : SettingsRouteSaveFailure
    data class Uncertain(val message: String) : SettingsRouteSaveFailure
}

sealed interface SettingsRouteEffect {
    data class Load(val generation: Long) : SettingsRouteEffect
    data class Save(val request: SettingsRouteSaveRequest, val generation: Long) : SettingsRouteEffect
}

@Immutable
data class SettingsRouteReduction(
    val state: SettingsRouteState,
    val effect: SettingsRouteEffect? = null,
)

fun reduceSettingsRoute(
    state: SettingsRouteState,
    intent: SettingsRouteIntent,
): SettingsRouteReduction = when (intent) {
    is SettingsRouteIntent.SearchChanged -> SettingsRouteReduction(
        state.copy(query = intent.value.take(SETTINGS_ROUTE_MAX_QUERY_LENGTH)),
    )
    is SettingsRouteIntent.SetTheme -> editSettingsRoute(state) { copy(theme = intent.theme) }
    is SettingsRouteIntent.SetRetentionDaysText -> editSettingsRoute(state) {
        copy(retentionDaysText = intent.value.take(SettingsRouteDraft.MAX_RETENTION_INPUT_LENGTH))
    }
    is SettingsRouteIntent.SetDebugAudio -> editSettingsRoute(state) { copy(debugAudio = intent.enabled) }
    SettingsRouteIntent.Save -> beginSettingsRouteSave(state)
    SettingsRouteIntent.RetryLoad -> {
        val generation = state.requestGeneration + 1L
        val preserveSaveFence = state.hasUnresolvedSaveFence
        SettingsRouteReduction(
            state.copy(
                load = SettingsRouteLoad.Loading,
                feedback = if (preserveSaveFence) state.feedback else SettingsRouteFeedback.Idle,
                requestGeneration = generation,
                pendingSave = if (preserveSaveFence) state.pendingSave else null,
            ),
            SettingsRouteEffect.Load(generation),
        )
    }
    is SettingsRouteIntent.LoadSucceeded -> if (intent.generation != state.requestGeneration) {
        SettingsRouteReduction(state)
    } else {
        SettingsRouteReduction(
            state.copy(
                load = SettingsRouteLoad.Ready(intent.snapshot),
                draft = SettingsRouteDraft.from(intent.snapshot),
                feedback = SettingsRouteFeedback.Idle,
                pendingSave = null,
            ),
        )
    }
    is SettingsRouteIntent.LoadFailed -> if (intent.generation != state.requestGeneration) {
        SettingsRouteReduction(state)
    } else {
        val preserveSaveFence = state.hasUnresolvedSaveFence
        SettingsRouteReduction(
            state.copy(
                load = SettingsRouteLoad.Error(intent.message.take(SETTINGS_ROUTE_MAX_ERROR_LENGTH)),
                feedback = if (preserveSaveFence) state.feedback else SettingsRouteFeedback.Idle,
                pendingSave = if (preserveSaveFence) state.pendingSave else null,
            ),
        )
    }
    is SettingsRouteIntent.SaveSucceeded -> {
        val pending = state.pendingSaveFor(intent.generation)
        if (pending == null || !pending.request.acceptsCompletion(intent.snapshot)) {
            SettingsRouteReduction(state)
        } else {
            SettingsRouteReduction(
                state.copy(
                    load = SettingsRouteLoad.Ready(intent.snapshot),
                    draft = SettingsRouteDraft.from(intent.snapshot),
                    feedback = SettingsRouteFeedback.Saved(intent.snapshot.revision),
                    pendingSave = null,
                ),
            )
        }
    }
    is SettingsRouteIntent.SaveFailed -> if (state.pendingSaveFor(intent.generation) == null) {
        SettingsRouteReduction(state)
    } else {
        SettingsRouteReduction(
            state.copy(feedback = intent.failure.toFeedback(), pendingSave = null),
        )
    }
    is SettingsRouteIntent.Restore -> SettingsRouteReduction(
        state.copy(
            load = intent.snapshot?.let(SettingsRouteLoad::Ready) ?: state.load,
            query = intent.query.take(SETTINGS_ROUTE_MAX_QUERY_LENGTH),
            draft = intent.draft,
            feedback = when {
                intent.pendingSave != null -> SettingsRouteFeedback.Saving
                intent.uncertain -> SettingsRouteFeedback.Uncertain(
                    "The last settings save is unconfirmed. Reload before editing.",
                )
                else -> SettingsRouteFeedback.Idle
            },
            saveGeneration = intent.pendingSave?.generation ?: state.saveGeneration,
            pendingSave = intent.pendingSave,
        ),
    )
}

/**
 * The completion fence: only the save issued for [generation] that is still
 * saving may be completed, and the retained request decides which returned
 * document corresponds to it.
 */
private fun SettingsRouteState.pendingSaveFor(generation: Long): SettingsRoutePendingSave? {
    if (feedback !is SettingsRouteFeedback.Saving) return null
    val pending = pendingSave ?: return null
    if (generation != saveGeneration || generation != pending.generation) return null
    return pending
}

private fun editSettingsRoute(
    state: SettingsRouteState,
    update: SettingsRouteDraft.() -> SettingsRouteDraft,
): SettingsRouteReduction {
    if (!state.canEdit) return SettingsRouteReduction(state)
    val draft = state.draft ?: return SettingsRouteReduction(state)
    return SettingsRouteReduction(state.copy(draft = draft.update(), feedback = SettingsRouteFeedback.Idle))
}

private fun beginSettingsRouteSave(state: SettingsRouteState): SettingsRouteReduction {
    val snapshot = (state.load as? SettingsRouteLoad.Ready)?.snapshot ?: return SettingsRouteReduction(state)
    val draft = state.draft ?: return SettingsRouteReduction(state)
    if (!state.canEdit) return SettingsRouteReduction(state)
    if (draft.baseRevision != snapshot.revision) {
        return SettingsRouteReduction(state.copy(feedback = SettingsRouteFeedback.Conflict(draft.baseRevision, snapshot.revision)))
    }
    draft.validationMessage?.let { return SettingsRouteReduction(state.copy(feedback = SettingsRouteFeedback.Validation(it))) }
    val edits = SettingsRouteEdits.between(snapshot, draft) ?: return SettingsRouteReduction(state)
    if (edits.isEmpty) return SettingsRouteReduction(state.copy(feedback = SettingsRouteFeedback.NoChanges))
    val request = SettingsRouteSaveRequest(snapshot.revision, edits)
    val generation = state.saveGeneration + 1L
    return SettingsRouteReduction(
        state.copy(
            feedback = SettingsRouteFeedback.Saving,
            saveGeneration = generation,
            pendingSave = SettingsRoutePendingSave(generation, request),
        ),
        SettingsRouteEffect.Save(request, generation),
    )
}

private fun SettingsRouteSaveFailure.toFeedback(): SettingsRouteFeedback = when (this) {
    is SettingsRouteSaveFailure.Error -> SettingsRouteFeedback.Error(message.take(SETTINGS_ROUTE_MAX_ERROR_LENGTH))
    is SettingsRouteSaveFailure.Conflict -> SettingsRouteFeedback.Conflict(expectedRevision, actualRevision)
    is SettingsRouteSaveFailure.Uncertain -> SettingsRouteFeedback.Uncertain(message.take(SETTINGS_ROUTE_MAX_ERROR_LENGTH))
}
