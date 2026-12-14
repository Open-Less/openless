package com.openless.app.mainui.compose.secondary.settings

import androidx.compose.runtime.Immutable
import java.text.Normalizer

const val SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS = 200
const val SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS = 80
const val SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS = 256
const val SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS = 240
private const val SETTINGS_SECONDARY_REDACTED_CREDENTIAL = "<redacted-credential>"
internal const val SETTINGS_SECONDARY_PROVIDER_REMOVED_TOAST = "Provider removed"
const val SETTINGS_SECONDARY_PORTAL_Z_INDEX = 68f
const val SETTINGS_SECONDARY_PICKER_Z_INDEX = 66f

/** Product-owned voice engine choices; wire names stay behind the feature port. */
enum class VoiceEngine(val stableId: String, val label: String) {
    SYSTEM("system", "System voice"),
    DICTUS("dictus", "DictusEngine"),
    WHISPER("whisper", "Whisper"),
}

enum class CaptureMethod(val stableId: String, val label: String) {
    HOLD_TO_SPEAK("hold-to-speak", "Hold to speak"),
    TAP_TO_TOGGLE("tap-to-toggle", "Tap to toggle"),
    AUTOMATIC("automatic", "Automatic"),
}

@Immutable
data class VoiceModelStatus(
    val checked: Boolean = false,
    val checking: Boolean = false,
    val available: Boolean = false,
    val message: String? = null,
) {
    init {
        message?.let {
            require(it.codePointCount(0, it.length) <= SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS) {
                "Voice model status message exceeds the presentation bound"
            }
        }
    }
}

// A settled error has feedback but no authoritative availability result. Both fields persist.
internal val VoiceModelStatus.retryableFailure: Boolean
    get() = !checking && !checked && !available && message != null

@Immutable
data class VoiceSettingsState(
    val engine: VoiceEngine = VoiceEngine.SYSTEM,
    val model: VoiceModelStatus = VoiceModelStatus(),
    val captureMethod: CaptureMethod = CaptureMethod.HOLD_TO_SPEAK,
)

internal const val VOICE_BUTTON_POSITION_LABEL = "Voice button position"

enum class DictusVoiceButtonPosition(val stableId: String, val label: String) {
    LEFT("left", "Left"),
    RIGHT("right", "Right"),
}

enum class DictusSnapLevel(val stableId: String, val label: String, val percent: Int) {
    LOW("low", "Low", 25),
    MEDIUM_LOW("medium-low", "Medium", 40),
    MEDIUM_HIGH("medium-high", "High", 55),
    HIGH("high", "Maximum", 70);

    internal val previewHeightDp: Int get() = 92 + (percent - LOW.percent)
}

@Immutable
data class KeyboardSettingsState(
    val height: DictusSnapLevel = DictusSnapLevel.MEDIUM_LOW,
    val voiceButtonPosition: DictusVoiceButtonPosition = DictusVoiceButtonPosition.RIGHT,
    val vibration: DictusSnapLevel = DictusSnapLevel.MEDIUM_LOW,
    val volume: DictusSnapLevel = DictusSnapLevel.MEDIUM_LOW,
) {
    companion object {
        val DEFAULT = KeyboardSettingsState()
    }
}

enum class PipelineMode(val stableId: String, val label: String) {
    TRADITIONAL("traditional", "Traditional"),
    MULTIMODAL("multimodal", "Multimodal"),
}

enum class ProviderKind(val stableId: String, val label: String) {
    ASR("asr", "Voice recognition"),
    LLM("llm", "Language model"),
    OMNI("omni", "Multimodal"),
}

@Immutable
data class ProviderUi(
    val id: String,
    val name: String,
    val kind: ProviderKind,
    val enabled: Boolean = true,
    val configured: Boolean = false,
) {
    init {
        require(id.length <= 2 * SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS) {
            "Provider identity exceeds the presentation bound"
        }
        require(name.length <= 2 * SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS) {
            "Provider name exceeds the presentation bound"
        }
        require(id.isNotBlank()) { "Provider identity must not be blank" }
        require(id.codePointCount(0, id.length) <= SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS) {
            "Provider identity exceeds the presentation bound"
        }
        require(name.isNotBlank()) { "Provider name must not be blank" }
        require(name.codePointCount(0, name.length) <= SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS) {
            "Provider name exceeds the presentation bound"
        }
    }
}

/** Secret input is intentionally non-data and redacts itself in diagnostics. */
class ProviderApiKey private constructor(private val value: String) {
    fun isAcceptable(): Boolean = value.codePointCount(0, value.length) >= MIN_LENGTH && value.none(Char::isWhitespace)

    fun length(): Int = value.codePointCount(0, value.length)

    fun maskedInput(): String = "•".repeat(length())

    internal fun revealForCredentialAdapter(): String = value

    // Both operands are bounded before folding (input, admitted identity or diagnostic).
    // Compare only: decompose before full case expansion and restore canonical mark
    // order afterwards. A locale-inserted dot need not be the first mark on its base.
    private fun folded(text: String): String {
        val decomposed = Normalizer.normalize(text, Normalizer.Form.NFD)
        return Normalizer.normalize(decomposed.lowercase().uppercase(), Normalizer.Form.NFD)
    }

    // NFD can move a mark across a character that expands into a new base.
    // Keep both orders for each operand, without changing the adapter input.
    private fun expandedFirst(text: String): String = folded(text.uppercase())

    private fun comparisonForms(text: String): Set<String> = setOf(folded(text), expandedFirst(text))

    private fun isMark(point: Int): Boolean = when (Character.getType(point)) {
        Character.NON_SPACING_MARK.toInt(),
        Character.COMBINING_SPACING_MARK.toInt(),
        Character.ENCLOSING_MARK.toInt() -> true
        else -> false
    }

    // Ask the platform case mapping which bases can lose a dot. Only one dot
    // per such base is optional, even when other marks reorder ahead of it.
    private fun optionalDots(mapped: String): Set<Int> {
        if ('\u0307' !in mapped) return emptySet()
        val offsets = mutableSetOf<Int>()
        var base = -1
        var index = 0
        while (index < mapped.length) {
            val point = mapped.codePointAt(index)
            if (!isMark(point)) {
                base = point
            } else if (point == DOT && base >= 0) {
                val lower = String(Character.toChars(base)).lowercase()
                if ((lower + '\u0307').uppercase(DOT_LOCALE) == lower.uppercase(DOT_LOCALE)) {
                    offsets.add(index)
                }
                base = -1
            }
            index += Character.charCount(point)
        }
        return offsets
    }

    private fun withoutDots(mapped: String): String {
        val optional = optionalDots(mapped)
        return if (optional.isEmpty()) mapped else mapped.filterIndexed { index, _ -> index !in optional }
    }

    private fun dotlessTarget(target: String): String? {
        // Short projections are veto-only: do not infer original mask offsets.
        val evidence = target.filterNot { it.code == DOT }
        if (evidence.codePointCount(0, evidence.length) < MIN_LENGTH / 2) return null
        return withoutDots(target)
    }

    // Reordering preserves this additive filter. Only an isolated fold proves a match.
    private fun weight(mapped: String): Long = mapped.sumOf { if (it == '\u0307') 0L else it.code + 1L }

    private fun echoSpans(text: String, targets: Set<String>): List<IntRange>? {
        val spans = mutableSetOf<IntRange>()
        for (target in targets) {
            spans.addAll(matchingSpans(text, target, ::folded) ?: return null)
            spans.addAll(matchingSpans(text, target, ::expandedFirst) ?: return null)
        }
        return spans.sortedBy { it.first }
    }

    private fun matchingSpans(text: String, target: String, fold: (String) -> String): List<IntRange>? {
        val expected = dotlessTarget(target)
        val wanted = weight(target)
        val weights = LongArray(text.length)
        var index = 0
        while (index < text.length) {
            val next = text.offsetByCodePoints(index, 1)
            weights[index] = if (text[index] < '\u0080') {
                text[index].uppercaseChar().code + 1L
            } else {
                weight(fold(text.substring(index, next)))
            }
            index = next
        }

        val matches = mutableListOf<IntRange>()
        var start = 0
        var end = 0
        var sum = 0L
        // Cap total refolded UTF-16 units, including collisions and long dot runs.
        // An exhausted budget means ambiguous feedback, never a clean response.
        var budget = 8 * text.length
        scan@ while (start < text.length) {
            while (end < text.length && sum + weights[end] <= wanted) {
                sum += weights[end]
                end = text.offsetByCodePoints(end, 1)
            }
            var candidate = end
            while (sum == wanted && candidate > start) {
                budget -= candidate - start
                if (budget < 0) return null
                val mapped = fold(text.substring(start, candidate))
                if (mapped == target || (expected != null && withoutDots(mapped) == expected)) {
                    matches.add(start until candidate)
                    start = candidate
                    // Only zero-weight dots can follow a shorter matching candidate.
                    sum = 0L
                    continue@scan
                }
                candidate = text.offsetByCodePoints(candidate, -1)
                if (weights[candidate] != 0L) break
            }
            if (start < end) sum -= weights[start]
            start = text.offsetByCodePoints(start, 1)
            if (end < start) end = start
        }
        return matches
    }

    internal fun isEchoedIn(text: String): Boolean {
        if (text.contains(value, ignoreCase = true)) return true
        val targets = comparisonForms(value)
        return containsForm(text, targets) || echoSpans(text, targets)?.isEmpty() != true
    }

    // Independently expanded clusters can place marks on either side of a new base.
    // Compare bases only AFTER folding so marks that expand into letters survive.
    // This projection cannot identify safe mask offsets; use it only to veto publication
    // or residual feedback after the original-span masks have been applied.
    private fun bases(mapped: String): String = buildString {
        var index = 0
        while (index < mapped.length) {
            val point = mapped.codePointAt(index)
            val next = index + Character.charCount(point)
            if (!isMark(point)) append(mapped, index, next)
            index = next
        }
    }

    private fun containsForm(text: String, targets: Set<String>): Boolean {
        val fields = comparisonForms(text)
        if (fields.any { field -> targets.any { target -> field.contains(target) } }) return true
        val projectedFields = fields.map(::withoutDots)
        val projectedTargets = targets.mapNotNull(::dotlessTarget)
        if (projectedTargets.any { key -> projectedFields.any { it.contains(key) } }) return true
        for (target in targets) {
            val needle = bases(target)
            for (field in fields) {
                if (needle == target && '\u0307' !in field) continue
                if (hasMarkedSpan(field, target, needle)) return true
            }
        }
        return false
    }

    // Scan bounded folds at code-point boundaries, including inside mark runs.
    // Independent expansions can shift marks between bases, but cannot change
    // the ordered bases or the multiplicity of each non-locale mark in the span.
    private fun hasMarkedSpan(field: String, target: String, needle: String): Boolean {
        val required = mutableMapOf<Int, Int>()
        var markCount = 0
        var dots = 0
        var index = 0
        while (index < target.length) {
            val point = target.codePointAt(index)
            if (point == DOT) {
                dots++
            } else if (isMark(point)) {
                required[point] = (required[point] ?: 0) + 1
                markCount++
            }
            index += Character.charCount(point)
        }
        val minimumDots = dots - optionalDots(target).size
        val optional = optionalDots(field)
        val leadingMarks = isMark(target.codePointAt(0))
        val seen = mutableMapOf<Int, Int>()
        var start = 0
        while (start < field.length) {
            var cursor = start
            val first = field.codePointAt(start)
            start += Character.charCount(first)
            if (isMark(first) != leadingMarks) continue
            seen.clear()
            var matched = 0
            var remaining = markCount
            var foundDots = 0
            var optionalCount = 0
            while (cursor < field.length) {
                val point = field.codePointAt(cursor)
                // NFD can move a neighbouring mark into an outer run. It may
                // be surplus there, never between the candidate's bases.
                val outerRun = matched == needle.length || (matched == 0 && leadingMarks)
                if (point == DOT) {
                    foundDots++
                    if (matched > 0 && cursor in optional) optionalCount++
                    if (foundDots - optionalCount > dots && !outerRun) break
                } else if (isMark(point)) {
                    val count = (seen[point] ?: 0) + 1
                    if (count <= (required[point] ?: 0)) {
                        seen[point] = count
                        remaining--
                    } else if (!outerRun) {
                        break
                    }
                } else {
                    if (matched == needle.length || needle.codePointAt(matched) != point) break
                    matched += Character.charCount(point)
                }
                if (matched == needle.length && remaining == 0 && foundDots >= minimumDots) return true
                cursor += Character.charCount(point)
            }
        }
        return false
    }

    internal fun redactFrom(message: String): String {
        if (value.isEmpty()) return message
        val targets = comparisonForms(value)
        val spans = echoSpans(message, targets) ?: return VALIDATION_FALLBACK
        var copied = 0
        val result = buildString {
            for (span in spans) {
                if (span.first < copied) return VALIDATION_FALLBACK
                append(message, copied, span.first)
                append(SETTINGS_SECONDARY_REDACTED_CREDENTIAL)
                copied = span.last + 1
            }
            append(message, copied, message.length)
        }
        // A match inside an expansion or mark sequence has no safe original span.
        if (containsForm(result, targets)) return VALIDATION_FALLBACK
        val redacted = result.replace(value, SETTINGS_SECONDARY_REDACTED_CREDENTIAL, ignoreCase = true)
        return if (isEchoedIn(redacted)) VALIDATION_FALLBACK else redacted
    }

    override fun toString(): String = SETTINGS_SECONDARY_REDACTED_CREDENTIAL

    companion object {
        private const val DOT = 0x0307
        private val DOT_LOCALE = java.util.Locale.forLanguageTag("lt")
        private const val MIN_LENGTH = 8
        fun fromInput(value: String): ProviderApiKey = ProviderApiKey(value.takeCodePoints(MAX_LENGTH))
        const val MAX_LENGTH: Int = 512
    }
}

// Only the exact edit acknowledged by this draft may enable the mounted editor.
internal fun ProviderDraft.hasCurrentEdit(edit: ProviderApiKey?): Boolean =
    edit != null && edit === apiKey && edit.length() > 0

@Immutable
data class ProviderDraft(
    val existingProviderId: String?,
    val name: String,
    val kind: ProviderKind,
    val apiKey: ProviderApiKey? = null,
    val validationMessage: String? = null,
) {
    init {
        require(name.codePointCount(0, name.length) <= SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS) {
            "Provider draft name exceeds the presentation bound"
        }
        validationMessage?.let {
            require(it.codePointCount(0, it.length) <= SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS) {
                "Provider validation message exceeds the presentation bound"
            }
        }
    }
}

@Immutable
data class SettingsSecondaryProviderDraftIdentity(
    val existingProviderId: String?,
    val name: String,
    val kind: ProviderKind,
)

@Immutable
data class SettingsSecondaryModelCheckRequest(
    val requestId: Long,
    val engine: VoiceEngine,
)

@Immutable
data class SettingsSecondaryCredentialValidationRequest(
    val requestId: Long,
    val draft: SettingsSecondaryProviderDraftIdentity,
    val credential: ProviderApiKey,
    val deleteGeneration: Long,
)

sealed interface SettingsSecondaryOverlay {
    data object None : SettingsSecondaryOverlay
    data object CaptureMethodPortal : SettingsSecondaryOverlay
    data class ProviderPickerPortal(val draft: ProviderDraft) : SettingsSecondaryOverlay
    data class ProviderConfiguration(val draft: ProviderDraft) : SettingsSecondaryOverlay
}

private fun snapshotProviders(source: List<ProviderUi>): List<ProviderUi> {
    val snapshot = ArrayList(source)
    require(snapshot.map { it.id }.distinct().size == snapshot.size) {
        "Provider identities must be unique"
    }
    return java.util.Collections.unmodifiableList(snapshot)
}

/**
 * Persisted settings snapshot. Restore it through [restoreSettingsSecondary] so the monotonic
 * request counters survive and a pre-restore asynchronous completion cannot match a new request.
 */
@Immutable
class SettingsSecondaryPersistedState(
    val voice: VoiceSettingsState,
    val keyboard: KeyboardSettingsState,
    val pipeline: PipelineMode,
    providers: List<ProviderUi>,
    val nextModelCheckRequestId: Long = 0,
    val nextCredentialValidationRequestId: Long = 0,
) {
    val providers: List<ProviderUi> = snapshotProviders(providers)

    fun copy(
        voice: VoiceSettingsState = this.voice,
        keyboard: KeyboardSettingsState = this.keyboard,
        pipeline: PipelineMode = this.pipeline,
        providers: List<ProviderUi> = this.providers,
        nextModelCheckRequestId: Long = this.nextModelCheckRequestId,
        nextCredentialValidationRequestId: Long = this.nextCredentialValidationRequestId,
    ): SettingsSecondaryPersistedState = SettingsSecondaryPersistedState(
        voice = voice,
        keyboard = keyboard,
        pipeline = pipeline,
        providers = providers,
        nextModelCheckRequestId = nextModelCheckRequestId,
        nextCredentialValidationRequestId = nextCredentialValidationRequestId,
    )

    override fun equals(other: Any?): Boolean = other is SettingsSecondaryPersistedState &&
        voice == other.voice &&
        keyboard == other.keyboard &&
        pipeline == other.pipeline &&
        providers == other.providers &&
        nextModelCheckRequestId == other.nextModelCheckRequestId &&
        nextCredentialValidationRequestId == other.nextCredentialValidationRequestId

    override fun hashCode(): Int = java.util.Objects.hash(
        voice,
        keyboard,
        pipeline,
        providers,
        nextModelCheckRequestId,
        nextCredentialValidationRequestId,
    )
}

// Distinguish an omitted copy argument from an explicit notification with identical text.
private val KEEP_TOAST = String(charArrayOf())

@Immutable
class SettingsSecondaryUiState private constructor(
    val voice: VoiceSettingsState = VoiceSettingsState(),
    val keyboard: KeyboardSettingsState = KeyboardSettingsState.DEFAULT,
    val pipeline: PipelineMode = PipelineMode.TRADITIONAL,
    providers: List<ProviderUi> = emptyList(),
    val overlay: SettingsSecondaryOverlay = SettingsSecondaryOverlay.None,
    val toast: String? = null,
    val saving: Boolean = false,
    val lastDeletedProvider: ProviderUi? = null,
    val lastDeletedProviderIndex: Int? = null,
    val deleteGeneration: Long = 0,
    val pendingCredentialValidation: SettingsSecondaryCredentialValidationRequest? = null,
    val nextCredentialValidationRequestId: Long = 0,
    val pendingModelCheckRequestId: Long? = null,
    val nextModelCheckRequestId: Long = 0,
    val pendingModelCheckEngine: VoiceEngine? = null,
    val pendingModelCheckDeleteGeneration: Long? = null,
    internal val modelToast: Boolean,
) {
    // Keep the original no-argument JVM constructor as well as named Kotlin construction.
    constructor() : this(voice = VoiceSettingsState())

    constructor(
        voice: VoiceSettingsState = VoiceSettingsState(),
        keyboard: KeyboardSettingsState = KeyboardSettingsState.DEFAULT,
        pipeline: PipelineMode = PipelineMode.TRADITIONAL,
        providers: List<ProviderUi> = emptyList(),
        overlay: SettingsSecondaryOverlay = SettingsSecondaryOverlay.None,
        toast: String? = null,
        saving: Boolean = false,
        lastDeletedProvider: ProviderUi? = null,
        lastDeletedProviderIndex: Int? = null,
        deleteGeneration: Long = 0,
        pendingCredentialValidation: SettingsSecondaryCredentialValidationRequest? = null,
        nextCredentialValidationRequestId: Long = 0,
        pendingModelCheckRequestId: Long? = null,
        nextModelCheckRequestId: Long = 0,
        pendingModelCheckEngine: VoiceEngine? = null,
        pendingModelCheckDeleteGeneration: Long? = null,
    ) : this(
        voice = voice,
        keyboard = keyboard,
        pipeline = pipeline,
        providers = providers,
        overlay = overlay,
        toast = toast,
        saving = saving,
        lastDeletedProvider = lastDeletedProvider,
        lastDeletedProviderIndex = lastDeletedProviderIndex,
        deleteGeneration = deleteGeneration,
        pendingCredentialValidation = pendingCredentialValidation,
        nextCredentialValidationRequestId = nextCredentialValidationRequestId,
        pendingModelCheckRequestId = pendingModelCheckRequestId,
        nextModelCheckRequestId = nextModelCheckRequestId,
        pendingModelCheckEngine = pendingModelCheckEngine,
        pendingModelCheckDeleteGeneration = pendingModelCheckDeleteGeneration,
        modelToast = false,
    )

    internal fun withModelToast(message: String): SettingsSecondaryUiState = SettingsSecondaryUiState(
        voice = voice,
        keyboard = keyboard,
        pipeline = pipeline,
        providers = providers,
        overlay = overlay,
        toast = message,
        saving = saving,
        lastDeletedProvider = lastDeletedProvider,
        lastDeletedProviderIndex = lastDeletedProviderIndex,
        deleteGeneration = deleteGeneration,
        pendingCredentialValidation = pendingCredentialValidation,
        nextCredentialValidationRequestId = nextCredentialValidationRequestId,
        pendingModelCheckRequestId = pendingModelCheckRequestId,
        nextModelCheckRequestId = nextModelCheckRequestId,
        pendingModelCheckEngine = pendingModelCheckEngine,
        pendingModelCheckDeleteGeneration = pendingModelCheckDeleteGeneration,
        modelToast = true,
    )

    val providers: List<ProviderUi> = snapshotProviders(providers)

    fun copy(
        voice: VoiceSettingsState = this.voice,
        keyboard: KeyboardSettingsState = this.keyboard,
        pipeline: PipelineMode = this.pipeline,
        providers: List<ProviderUi> = this.providers,
        overlay: SettingsSecondaryOverlay = this.overlay,
        toast: String? = KEEP_TOAST,
        saving: Boolean = this.saving,
        lastDeletedProvider: ProviderUi? = this.lastDeletedProvider,
        lastDeletedProviderIndex: Int? = this.lastDeletedProviderIndex,
        deleteGeneration: Long = this.deleteGeneration,
        pendingCredentialValidation: SettingsSecondaryCredentialValidationRequest? = this.pendingCredentialValidation,
        nextCredentialValidationRequestId: Long = this.nextCredentialValidationRequestId,
        pendingModelCheckRequestId: Long? = this.pendingModelCheckRequestId,
        nextModelCheckRequestId: Long = this.nextModelCheckRequestId,
        pendingModelCheckEngine: VoiceEngine? = this.pendingModelCheckEngine,
        pendingModelCheckDeleteGeneration: Long? = this.pendingModelCheckDeleteGeneration,
    ): SettingsSecondaryUiState = SettingsSecondaryUiState(
        voice = voice,
        keyboard = keyboard,
        pipeline = pipeline,
        providers = providers,
        overlay = overlay,
        toast = if (toast === KEEP_TOAST) this.toast else toast,
        saving = saving,
        lastDeletedProvider = lastDeletedProvider,
        lastDeletedProviderIndex = lastDeletedProviderIndex,
        deleteGeneration = deleteGeneration,
        pendingCredentialValidation = pendingCredentialValidation,
        nextCredentialValidationRequestId = nextCredentialValidationRequestId,
        pendingModelCheckRequestId = pendingModelCheckRequestId,
        nextModelCheckRequestId = nextModelCheckRequestId,
        pendingModelCheckEngine = pendingModelCheckEngine,
        pendingModelCheckDeleteGeneration = pendingModelCheckDeleteGeneration,
        modelToast = toast === KEEP_TOAST && this.modelToast,
    )

    override fun equals(other: Any?): Boolean = other is SettingsSecondaryUiState &&
        voice == other.voice &&
        keyboard == other.keyboard &&
        pipeline == other.pipeline &&
        providers == other.providers &&
        overlay == other.overlay &&
        toast == other.toast &&
        modelToast == other.modelToast &&
        saving == other.saving &&
        lastDeletedProvider == other.lastDeletedProvider &&
        lastDeletedProviderIndex == other.lastDeletedProviderIndex &&
        deleteGeneration == other.deleteGeneration &&
        pendingCredentialValidation == other.pendingCredentialValidation &&
        nextCredentialValidationRequestId == other.nextCredentialValidationRequestId &&
        pendingModelCheckRequestId == other.pendingModelCheckRequestId &&
        nextModelCheckRequestId == other.nextModelCheckRequestId &&
        pendingModelCheckEngine == other.pendingModelCheckEngine &&
        pendingModelCheckDeleteGeneration == other.pendingModelCheckDeleteGeneration

    override fun hashCode(): Int = java.util.Objects.hash(
        voice,
        keyboard,
        pipeline,
        providers,
        overlay,
        toast,
        modelToast,
        saving,
        lastDeletedProvider,
        lastDeletedProviderIndex,
        deleteGeneration,
        pendingCredentialValidation,
        nextCredentialValidationRequestId,
        pendingModelCheckRequestId,
        nextModelCheckRequestId,
        pendingModelCheckEngine,
        pendingModelCheckDeleteGeneration,
    )

    init {
        toast?.let {
            require(it.codePointCount(0, it.length) <= SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS) {
                "Settings toast exceeds the presentation bound"
            }
        }
        require(!saving || pendingCredentialValidation != null) {
            "Saving requires a pending credential validation completion"
        }
    }

    val isOverlayOpen: Boolean get() = overlay !is SettingsSecondaryOverlay.None

    fun persisted(): SettingsSecondaryPersistedState = SettingsSecondaryPersistedState(
        // Model-check completion is fenced by in-memory request state; persisting an in-flight
        // checking flag would strand the restored screen in a busy state that cannot settle.
        voice = voice.copy(model = voice.model.copy(checking = false)),
        keyboard = keyboard,
        pipeline = pipeline,
        providers = providers,
        nextModelCheckRequestId = nextModelCheckRequestId,
        nextCredentialValidationRequestId = nextCredentialValidationRequestId,
    )
}

/**
 * Rehydrates a UI state from persisted settings while carrying forward the monotonic request
 * counters, so a completion from an earlier in-flight request cannot collide with a newly issued
 * request identity after restoration.
 */
fun restoreSettingsSecondary(persisted: SettingsSecondaryPersistedState): SettingsSecondaryUiState =
    SettingsSecondaryUiState(
        // Persisted snapshots sanitize the in-flight flag; clear it defensively for externally
        // supplied or legacy snapshots so restoration cannot strand the screen in a busy state.
        voice = persisted.voice.copy(model = persisted.voice.model.copy(checking = false)),
        keyboard = persisted.keyboard,
        pipeline = persisted.pipeline,
        providers = persisted.providers,
        nextModelCheckRequestId = persisted.nextModelCheckRequestId,
        nextCredentialValidationRequestId = persisted.nextCredentialValidationRequestId,
    )

sealed interface SettingsSecondaryPlatformIntent {
    data object RequestMicrophonePermission : SettingsSecondaryPlatformIntent

    data class ValidateProviderCredential(
        val requestId: Long,
        val draft: SettingsSecondaryProviderDraftIdentity,
        val credential: ProviderApiKey,
    ) : SettingsSecondaryPlatformIntent
}

sealed interface SettingsSecondaryEffect {
    data class AutoSave(val snapshot: SettingsSecondaryPersistedState) : SettingsSecondaryEffect
    data class CheckVoiceModel(
        val request: SettingsSecondaryModelCheckRequest,
        val autoSave: AutoSave,
    ) : SettingsSecondaryEffect
    data class DeleteProvider(val snapshot: SettingsSecondaryPersistedState) : SettingsSecondaryEffect
    /**
     * Undo carries the exact restored provider plus the resulting authoritative snapshot so the
     * persistence consumer can re-apply the restoration; a payload-less effect only redraws the row.
     */
    data class RestoreProvider(
        val provider: ProviderUi,
        val snapshot: SettingsSecondaryPersistedState,
    ) : SettingsSecondaryEffect
    data class Platform(
        val intent: SettingsSecondaryPlatformIntent,
        val autoSave: AutoSave? = null,
    ) : SettingsSecondaryEffect
}

sealed interface SettingsSecondaryModelCheckOutcome {
    data class Completed(val available: Boolean, val message: String? = null) : SettingsSecondaryModelCheckOutcome
    data class Failed(val message: String) : SettingsSecondaryModelCheckOutcome
}

sealed interface SettingsSecondaryCredentialOutcome {
    data class Accepted(val providerId: String?) : SettingsSecondaryCredentialOutcome
    data class Rejected(val message: String) : SettingsSecondaryCredentialOutcome
}

sealed interface SettingsSecondaryIntent {
    data class SelectVoiceEngine(val engine: VoiceEngine) : SettingsSecondaryIntent
    data object CheckVoiceModel : SettingsSecondaryIntent
    data object RequestMicrophonePermission : SettingsSecondaryIntent
    data object OpenCaptureMethodPortal : SettingsSecondaryIntent
    data class SelectCaptureMethod(val method: CaptureMethod) : SettingsSecondaryIntent

    data class SetKeyboardHeight(val level: DictusSnapLevel) : SettingsSecondaryIntent
    data class SetVoiceButtonPosition(val position: DictusVoiceButtonPosition) : SettingsSecondaryIntent
    data class SetVibration(val level: DictusSnapLevel) : SettingsSecondaryIntent
    data class SetVolume(val level: DictusSnapLevel) : SettingsSecondaryIntent
    data object ResetKeyboard : SettingsSecondaryIntent

    data class SelectPipeline(val pipeline: PipelineMode) : SettingsSecondaryIntent
    data class ToggleProvider(val providerId: String) : SettingsSecondaryIntent
    data class DeleteProvider(val providerId: String) : SettingsSecondaryIntent
    data object UndoDeleteProvider : SettingsSecondaryIntent
    data class OpenProviderConfiguration(val providerId: String?) : SettingsSecondaryIntent
    data object OpenProviderPicker : SettingsSecondaryIntent
    data class SelectProviderKind(val kind: ProviderKind) : SettingsSecondaryIntent
    data object CancelProviderPicker : SettingsSecondaryIntent
    data object CloseOverlay : SettingsSecondaryIntent
    data class SetProviderName(val name: String) : SettingsSecondaryIntent
    data class SetProviderApiKey(val value: ProviderApiKey) : SettingsSecondaryIntent
    data object ValidateProvider : SettingsSecondaryIntent

    data class ModelCheckCompleted(
        val requestId: Long,
        val engine: VoiceEngine,
        val outcome: SettingsSecondaryModelCheckOutcome,
    ) : SettingsSecondaryIntent
    data class CredentialValidationCompleted(
        val requestId: Long,
        val draft: SettingsSecondaryProviderDraftIdentity,
        val outcome: SettingsSecondaryCredentialOutcome,
    ) : SettingsSecondaryIntent
    data object DismissToast : SettingsSecondaryIntent
}

@Immutable
data class SettingsSecondaryReduction(
    val state: SettingsSecondaryUiState,
    val effect: SettingsSecondaryEffect? = null,
)

// Only the foreground portal, the toast above it and asynchronous replies can act while masked.
private fun SettingsSecondaryOverlay.admits(intent: SettingsSecondaryIntent): Boolean = when (intent) {
    is SettingsSecondaryIntent.ModelCheckCompleted,
    is SettingsSecondaryIntent.CredentialValidationCompleted,
    SettingsSecondaryIntent.CloseOverlay,
    SettingsSecondaryIntent.DismissToast,
    SettingsSecondaryIntent.UndoDeleteProvider -> true
    else -> when (this) {
        SettingsSecondaryOverlay.None -> true
        SettingsSecondaryOverlay.CaptureMethodPortal -> intent is SettingsSecondaryIntent.SelectCaptureMethod
        is SettingsSecondaryOverlay.ProviderPickerPortal ->
            intent is SettingsSecondaryIntent.SelectProviderKind || intent == SettingsSecondaryIntent.CancelProviderPicker
        is SettingsSecondaryOverlay.ProviderConfiguration ->
            intent is SettingsSecondaryIntent.SetProviderName || intent is SettingsSecondaryIntent.SetProviderApiKey ||
                intent == SettingsSecondaryIntent.OpenProviderPicker || intent == SettingsSecondaryIntent.ValidateProvider
    }
}

fun reduceSettingsSecondary(
    state: SettingsSecondaryUiState,
    intent: SettingsSecondaryIntent,
): SettingsSecondaryReduction = if (state.overlay.admits(intent)) {
    reduceAdmittedIntent(state, intent)
} else {
    SettingsSecondaryReduction(state)
}

private fun reduceAdmittedIntent(
    state: SettingsSecondaryUiState,
    intent: SettingsSecondaryIntent,
): SettingsSecondaryReduction = when (intent) {
    is SettingsSecondaryIntent.SelectVoiceEngine -> {
        val engineChanged = state.voice.engine != intent.engine
        val current = if (engineChanged && state.modelToast) state.copy(toast = null) else state
        state.changeAndSave(
            current.copy(
                voice = state.voice.copy(
                    engine = intent.engine,
                    model = if (engineChanged) VoiceModelStatus() else state.voice.model,
                ),
                pendingModelCheckRequestId = if (engineChanged) null else state.pendingModelCheckRequestId,
                pendingModelCheckEngine = if (engineChanged) null else state.pendingModelCheckEngine,
                pendingModelCheckDeleteGeneration = if (engineChanged) null else state.pendingModelCheckDeleteGeneration,
            ),
        )
    }
    SettingsSecondaryIntent.CheckVoiceModel -> {
        if (state.voice.model.checking) {
            SettingsSecondaryReduction(state)
        } else {
            val requestId = state.nextModelCheckRequestId + 1
            val request = SettingsSecondaryModelCheckRequest(requestId, state.voice.engine)
            val next = state.copy(
                voice = state.voice.copy(model = state.voice.model.copy(checking = true),),
                toast = null,
                pendingModelCheckRequestId = requestId,
                nextModelCheckRequestId = requestId,
                pendingModelCheckEngine = request.engine,
                pendingModelCheckDeleteGeneration = state.deleteGeneration,
            )
            SettingsSecondaryReduction(
                next,
                SettingsSecondaryEffect.CheckVoiceModel(
                    request = request,
                    autoSave = SettingsSecondaryEffect.AutoSave(next.persisted()),
                ),
            )
        }
    }
    SettingsSecondaryIntent.RequestMicrophonePermission -> SettingsSecondaryReduction(
        state,
        SettingsSecondaryEffect.Platform(SettingsSecondaryPlatformIntent.RequestMicrophonePermission),
    )
    SettingsSecondaryIntent.OpenCaptureMethodPortal -> SettingsSecondaryReduction(
        state.copy(overlay = SettingsSecondaryOverlay.CaptureMethodPortal),
    )
    is SettingsSecondaryIntent.SelectCaptureMethod -> state.changeAndSave(
        state.copy(
            voice = state.voice.copy(captureMethod = intent.method),
            overlay = SettingsSecondaryOverlay.None,
        ),
    )

    is SettingsSecondaryIntent.SetKeyboardHeight -> state.changeAndSave(
        state.copy(keyboard = state.keyboard.copy(height = intent.level)),
    )
    is SettingsSecondaryIntent.SetVoiceButtonPosition -> state.changeAndSave(
        state.copy(keyboard = state.keyboard.copy(voiceButtonPosition = intent.position)),
    )
    is SettingsSecondaryIntent.SetVibration -> state.changeAndSave(
        state.copy(keyboard = state.keyboard.copy(vibration = intent.level)),
    )
    is SettingsSecondaryIntent.SetVolume -> state.changeAndSave(
        state.copy(keyboard = state.keyboard.copy(volume = intent.level)),
    )
    SettingsSecondaryIntent.ResetKeyboard -> state.changeAndSave(
        state.copy(keyboard = KeyboardSettingsState.DEFAULT),
    )

    is SettingsSecondaryIntent.SelectPipeline -> state.changeAndSave(
        state.copy(pipeline = intent.pipeline),
    )
    is SettingsSecondaryIntent.ToggleProvider -> {
        val updated = state.providers.map { provider ->
            if (provider.id == intent.providerId) provider.copy(enabled = !provider.enabled) else provider
        }
        if (updated == state.providers) SettingsSecondaryReduction(state)
        else state.changeAndSave(state.copy(providers = updated))
    }
    is SettingsSecondaryIntent.DeleteProvider -> {
        if (
            state.pendingCredentialValidation != null ||
            state.overlay is SettingsSecondaryOverlay.ProviderConfiguration ||
            state.overlay is SettingsSecondaryOverlay.ProviderPickerPortal
        ) {
            SettingsSecondaryReduction(state)
        } else {
        val deleted = state.providers.firstOrNull { it.id == intent.providerId }
        if (deleted == null) {
            SettingsSecondaryReduction(state)
        } else {
            val deleteGeneration = state.deleteGeneration + 1
            SettingsSecondaryReduction(
                state = state.copy(
                    providers = state.providers.filterNot { it.id == intent.providerId },
                    lastDeletedProvider = deleted,
                    lastDeletedProviderIndex = state.providers.indexOfFirst { it.id == intent.providerId },
                    deleteGeneration = deleteGeneration,
                    toast = SETTINGS_SECONDARY_PROVIDER_REMOVED_TOAST,
                    saving = state.pendingCredentialValidation != null,
                ),
                effect = SettingsSecondaryEffect.DeleteProvider(state.copy(
                    providers = state.providers.filterNot { it.id == intent.providerId },
                ).persisted()),
            )
        }
        }
    }
    SettingsSecondaryIntent.UndoDeleteProvider -> state.lastDeletedProvider?.let { deleted ->
        if (state.toast != SETTINGS_SECONDARY_PROVIDER_REMOVED_TOAST) {
            SettingsSecondaryReduction(state)
        } else {
            val restoreIndex = (state.lastDeletedProviderIndex ?: state.providers.size)
                .coerceIn(0, state.providers.size)
            val restoredProviders = state.providers.toMutableList().apply {
                if (none { it.id == deleted.id }) add(restoreIndex, deleted)
            }
            val restoredState = state.copy(
                providers = restoredProviders,
                lastDeletedProvider = null,
                lastDeletedProviderIndex = null,
                toast = "Provider restored",
            )
            state.changeAndSave(
                restoredState,
                effect = SettingsSecondaryEffect.RestoreProvider(
                    provider = deleted,
                    snapshot = restoredState.persisted(),
                ),
            )
        }
    } ?: SettingsSecondaryReduction(state)
    is SettingsSecondaryIntent.OpenProviderConfiguration -> {
        val provider = state.providers.firstOrNull { it.id == intent.providerId }
        val draft = ProviderDraft(
            existingProviderId = provider?.id,
            name = provider?.name.orEmpty(),
            kind = provider?.kind ?: ProviderKind.ASR,
        )
        SettingsSecondaryReduction(
            state.copy(
                overlay = SettingsSecondaryOverlay.ProviderConfiguration(draft),
                pendingCredentialValidation = null,
                saving = false,
            ),
        )
    }
    SettingsSecondaryIntent.OpenProviderPicker -> {
        val draft = (state.overlay as? SettingsSecondaryOverlay.ProviderConfiguration)?.draft
        if (draft == null) SettingsSecondaryReduction(state)
        else SettingsSecondaryReduction(
            state.copy(
                // The sheet's local secret field is disposed while the picker is shown. Clear the
                // draft secret as well so it cannot be validated after the visible input is gone.
                // Credentials must be entered again when returning to the configuration sheet.
                overlay = SettingsSecondaryOverlay.ProviderPickerPortal(draft.copy(apiKey = null)),
                pendingCredentialValidation = null,
                saving = false,
            ),
        )
    }
    is SettingsSecondaryIntent.SelectProviderKind -> {
        val picker = state.overlay as? SettingsSecondaryOverlay.ProviderPickerPortal
        if (picker == null) SettingsSecondaryReduction(state)
        else SettingsSecondaryReduction(
            state.copy(
                overlay = SettingsSecondaryOverlay.ProviderConfiguration(
                    picker.draft.copy(kind = intent.kind),
                ),
                pendingCredentialValidation = null,
                saving = false,
            ),
        )
    }
    SettingsSecondaryIntent.CancelProviderPicker -> {
        val picker = state.overlay as? SettingsSecondaryOverlay.ProviderPickerPortal
        if (picker == null) SettingsSecondaryReduction(state)
        else SettingsSecondaryReduction(
            state.copy(
                overlay = SettingsSecondaryOverlay.ProviderConfiguration(picker.draft),
                pendingCredentialValidation = null,
                saving = false,
            ),
        )
    }
    SettingsSecondaryIntent.CloseOverlay -> SettingsSecondaryReduction(
        state.copy(overlay = SettingsSecondaryOverlay.None, pendingCredentialValidation = null, saving = false),
    )
    is SettingsSecondaryIntent.SetProviderName -> state.updateProviderDraft { copy(name = boundedProviderName(intent.name), validationMessage = null) }
    is SettingsSecondaryIntent.SetProviderApiKey -> state.updateProviderDraft {
        copy(apiKey = intent.value, validationMessage = null)
    }
    SettingsSecondaryIntent.ValidateProvider -> validateProvider(state)

    is SettingsSecondaryIntent.ModelCheckCompleted -> {
        if (
            state.pendingModelCheckRequestId != intent.requestId ||
            state.pendingModelCheckEngine != intent.engine ||
            state.voice.engine != intent.engine
        ) {
            SettingsSecondaryReduction(state)
        } else {
            val preserveNewerProviderRemoval = state.pendingModelCheckDeleteGeneration?.let { requestDeleteGeneration ->
                state.deleteGeneration > requestDeleteGeneration &&
                    state.toast == SETTINGS_SECONDARY_PROVIDER_REMOVED_TOAST &&
                    state.lastDeletedProvider != null
            } == true
            when (val outcome = intent.outcome) {
                is SettingsSecondaryModelCheckOutcome.Completed -> {
                    val message = boundedCompletedModelCheckMessage(outcome.message)
                    val next = state.copy(
                        voice = state.voice.copy(
                            model = VoiceModelStatus(
                                checked = true,
                                checking = false,
                                available = outcome.available,
                                message = message,
                            ),
                        ),
                        pendingModelCheckRequestId = null,
                        pendingModelCheckEngine = null,
                        pendingModelCheckDeleteGeneration = null,
                        lastDeletedProvider = if (preserveNewerProviderRemoval) state.lastDeletedProvider else null,
                        lastDeletedProviderIndex = if (preserveNewerProviderRemoval) state.lastDeletedProviderIndex else null,
                    )
                    val feedback = message ?: if (outcome.available) "Model is ready" else "Model is unavailable"
                    val result = if (preserveNewerProviderRemoval) next else next.withModelToast(feedback)
                    SettingsSecondaryReduction(result, SettingsSecondaryEffect.AutoSave(result.persisted()))
                }
                is SettingsSecondaryModelCheckOutcome.Failed -> {
                    val message = boundedModelCheckMessage(outcome.message, state.voice.engine)
                    val next = state.copy(
                        voice = state.voice.copy(
                            model = VoiceModelStatus(checked = false, checking = false, message = message),
                        ),
                        pendingModelCheckRequestId = null,
                        pendingModelCheckEngine = null,
                        pendingModelCheckDeleteGeneration = null,
                        lastDeletedProvider = if (preserveNewerProviderRemoval) state.lastDeletedProvider else null,
                        lastDeletedProviderIndex = if (preserveNewerProviderRemoval) state.lastDeletedProviderIndex else null,
                    )
                    val result = if (preserveNewerProviderRemoval) next else next.withModelToast(message)
                    SettingsSecondaryReduction(result, SettingsSecondaryEffect.AutoSave(result.persisted()))
                }
            }
        }
    }
    is SettingsSecondaryIntent.CredentialValidationCompleted -> applyCredentialOutcome(
        state,
        intent.requestId,
        intent.draft,
        intent.outcome,
    )
    SettingsSecondaryIntent.DismissToast -> SettingsSecondaryReduction(
        state.clearUndoTarget().copy(toast = null),
    )
}

private fun validateProvider(state: SettingsSecondaryUiState): SettingsSecondaryReduction {
    if (state.pendingCredentialValidation != null) return SettingsSecondaryReduction(state)
    val overlay = state.overlay as? SettingsSecondaryOverlay.ProviderConfiguration
        ?: return SettingsSecondaryReduction(state)
    val draft = overlay.draft
    val message = when {
        draft.name.isBlank() -> "Provider name is required."
        draft.apiKey == null || !draft.apiKey.isAcceptable() -> "Enter a valid API key."
        else -> null
    }
    if (message != null) {
        return SettingsSecondaryReduction(
            state.copy(overlay = SettingsSecondaryOverlay.ProviderConfiguration(draft.copy(validationMessage = message))),
        )
    }
    val credential = checkNotNull(draft.apiKey)
    val request = SettingsSecondaryCredentialValidationRequest(
        requestId = state.nextCredentialValidationRequestId + 1,
        draft = SettingsSecondaryProviderDraftIdentity(
            existingProviderId = draft.existingProviderId,
            name = draft.name,
            kind = draft.kind,
        ),
        credential = credential,
        deleteGeneration = state.deleteGeneration,
    )
    val next = state.copy(
        saving = true,
        pendingCredentialValidation = request,
        nextCredentialValidationRequestId = request.requestId,
    )
    return SettingsSecondaryReduction(
        next,
        SettingsSecondaryEffect.Platform(
            intent = SettingsSecondaryPlatformIntent.ValidateProviderCredential(
                requestId = request.requestId,
                draft = request.draft,
                credential = credential,
            ),
            autoSave = SettingsSecondaryEffect.AutoSave(next.persisted()),
        ),
    )
}

private fun applyCredentialOutcome(
    state: SettingsSecondaryUiState,
    requestId: Long,
    draftIdentity: SettingsSecondaryProviderDraftIdentity,
    outcome: SettingsSecondaryCredentialOutcome,
): SettingsSecondaryReduction {
    val pending = state.pendingCredentialValidation
    if (pending == null || pending.requestId != requestId || pending.draft != draftIdentity) {
        return SettingsSecondaryReduction(state)
    }
    val settledState = state.copy(pendingCredentialValidation = null, saving = false)
    if (pending.deleteGeneration != state.deleteGeneration) {
        return SettingsSecondaryReduction(settledState)
    }
    return when (outcome) {
    is SettingsSecondaryCredentialOutcome.Rejected -> {
        val message = boundedValidationMessage(outcome.message, pending.credential)
        val rejected = SettingsSecondaryReduction(
            settledState.copy(
                saving = false,
                overlay = (state.overlay as? SettingsSecondaryOverlay.ProviderConfiguration)?.let {
                    SettingsSecondaryOverlay.ProviderConfiguration(
                        it.draft.copy(validationMessage = message),
                    )
                } ?: state.overlay,
                toast = message,
            ),
        )
        SettingsSecondaryReduction(rejected.state.clearUndoTarget(), rejected.effect)
    }
    is SettingsSecondaryCredentialOutcome.Accepted -> {
        val overlay = state.overlay as? SettingsSecondaryOverlay.ProviderConfiguration
            ?: return SettingsSecondaryReduction(settledState.copy(saving = false))
        val draft = overlay.draft
        val editTarget = draft.existingProviderId
        // A native identity is untrusted: blank, padded, control-bearing, or oversized results
        // fail closed instead of reaching ProviderUi or its provider semantics tags.
        val returned = admitProviderId(outcome.providerId)
        if (outcome.providerId != null && returned == null) {
            return rejectProviderIdentity(settledState, draft, "Provider identity was rejected.")
        }
        val id: String? = when {
            editTarget == null -> returned ?: admitProviderId(stableProviderId(draft))
            returned == null -> admitProviderId(editTarget)
            returned == editTarget -> returned
            // Editing must never re-target a different provider row.
            else -> return rejectProviderIdentity(
                settledState,
                draft,
                "Provider identity does not match the provider being edited.",
            )
        }
        // Check the final identity, including generated and retained IDs, before any publication.
        if (id == null || pending.credential.isEchoedIn(id) || pending.credential.isEchoedIn(draft.name)) {
            return rejectProviderIdentity(settledState, draft, "Provider identity was rejected.")
        }
        val existing = settledState.providers.firstOrNull { it.id == id }
        if (editTarget == null && existing != null) {
            // Adding must never overwrite or merge an unrelated existing provider.
            return rejectProviderIdentity(
                settledState,
                draft,
                "A provider with this identity already exists.",
            )
        }
        val provider = ProviderUi(
            id = id,
            name = draft.name.trim(),
            kind = draft.kind,
            enabled = existing?.enabled ?: true,
            configured = true,
        )
        val providers = if (existing == null) {
            settledState.providers + provider
        } else {
            settledState.providers.map { if (it.id == id) provider else it }
        }
        val next = settledState.copy(
            providers = providers,
            overlay = SettingsSecondaryOverlay.None,
            saving = false,
            toast = "Provider saved",
            lastDeletedProvider = null,
            lastDeletedProviderIndex = null,
        )
        SettingsSecondaryReduction(next, SettingsSecondaryEffect.AutoSave(next.persisted()))
    }
    }
}

/** Fail-closed provider identity rejection: keep the sheet open and clear the busy state. */
private fun rejectProviderIdentity(
    state: SettingsSecondaryUiState,
    draft: ProviderDraft,
    message: String,
): SettingsSecondaryReduction = SettingsSecondaryReduction(
    state.clearUndoTarget().copy(
        saving = false,
        overlay = SettingsSecondaryOverlay.ProviderConfiguration(draft.copy(validationMessage = message)),
        toast = message,
    ),
)

private fun stableProviderId(draft: ProviderDraft): String =
    "${draft.kind.stableId}:${draft.name.trim().lowercase().replace(Regex("\\s+"), "-")}"
        .takeCodePoints(SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS)

/** Admits a provider identity from the native seam only when it is bounded and printable. */
internal fun admitProviderId(value: String?): String? {
    val id = value ?: return null
    if (id.length > 2 * SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS) return null
    if (id.codePointCount(0, id.length) > SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS) return null
    if (id.isBlank() || id != id.trim()) return null
    if (id.any { it.isISOControl() }) return null
    return id
}

private fun SettingsSecondaryUiState.clearUndoTarget(): SettingsSecondaryUiState =
    copy(lastDeletedProvider = null, lastDeletedProviderIndex = null)

private fun boundedCompletedModelCheckMessage(value: String?): String? =
    value?.takeCodePoints(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS)?.takeUnless { it.isBlank() }

private fun boundedModelCheckMessage(value: String, engine: VoiceEngine): String {
    val fallback = when (engine) {
        VoiceEngine.SYSTEM -> "System voice model check failed."
        VoiceEngine.DICTUS -> "DictusEngine model check failed."
        VoiceEngine.WHISPER -> "Whisper model check failed."
    }
    return boundedCompletedModelCheckMessage(value) ?: fallback
}

private fun SettingsSecondaryUiState.updateProviderDraft(
    update: ProviderDraft.() -> ProviderDraft,
): SettingsSecondaryReduction {
    val overlay = overlay as? SettingsSecondaryOverlay.ProviderConfiguration ?: return SettingsSecondaryReduction(this)
    return SettingsSecondaryReduction(
        copy(
            overlay = SettingsSecondaryOverlay.ProviderConfiguration(update(overlay.draft)),
            pendingCredentialValidation = null,
            saving = false,
        ),
    )
}

private fun SettingsSecondaryUiState.changeAndSave(
    next: SettingsSecondaryUiState,
    effect: SettingsSecondaryEffect = SettingsSecondaryEffect.AutoSave(next.persisted()),
): SettingsSecondaryReduction = SettingsSecondaryReduction(
    // `saving` is reserved for the credential validation, the only operation with a typed
    // completion intent; latching it for fire-and-forget effects leaves a loading state that no
    // intent can clear.
    next.copy(saving = next.pendingCredentialValidation != null),
    effect,
)

/** The search field renders and the section filter reads the same bounded query prefix. */
internal fun settingsSecondaryBoundedQuery(rawQuery: String): String =
    rawQuery.takeCodePoints(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS)

/** Case folding can expand, so the filter query is bounded again after normalizing. */
internal fun settingsSecondaryNormalizedQuery(rawQuery: String): String =
    settingsSecondaryBoundedQuery(rawQuery)
        .trim()
        .lowercase()
        .takeCodePoints(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS)

/** Provider matching always uses the same bounded, normalized value as the search query. */
internal fun settingsSecondaryProviderMatches(
    providerName: String,
    normalizedQuery: String,
): Boolean = normalizedQuery.isBlank() || settingsSecondaryNormalizedQuery(providerName).contains(normalizedQuery)

/**
 * Section visibility for the incremental search field: a partial query matches a keyword
 * (`voi` shows Voice), a complete keyword still matches inside a longer query, and every
 * whitespace-separated token can also match its own keyword (`voice engine`).
 */
internal fun settingsSecondarySectionMatches(
    normalizedQuery: String,
    keywords: List<String>,
): Boolean {
    if (normalizedQuery.isBlank()) return true
    val query = normalizedQuery.trim()
    if (keywords.any { it.contains(query) || query.contains(it) }) return true
    val tokens = query.split(Regex("\\s+")).filter { it.isNotEmpty() }
    return tokens.isNotEmpty() && tokens.all { token -> keywords.any { it.contains(token) } }
}

private fun boundedProviderName(value: String): String =
    value.takeCodePoints(SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS)

private val SETTINGS_SECONDARY_AUTHORIZATION_PATTERN = Regex(
    "(?i)\\bauthorization\\b[\"']?\\s*[:=]\\s*[^\\r\\n]+",
)
// Match the whole label: underscores in access_token and client_secret are word characters.
private val SETTINGS_SECONDARY_CREDENTIAL_LABEL_PATTERN = Regex(
    """(?i)\b([a-z0-9_]*(?:api[ _-]?key|credential|password|passwd|secret|token)s?)\b["']?(?:\s*[:=]\s*|\s+)""" +
        """(?:"[^"\x0D\n]*"|'[^'\x0D\n]*'|\S+)""",
)
private val SETTINGS_SECONDARY_BEARER_PATTERN = Regex("(?i)\\b(bearer|basic)\\s+[A-Za-z0-9._~+/-]+=*")
private val SETTINGS_SECONDARY_CREDENTIAL_TOKEN_PATTERN = Regex(
    "\\b(?:sk|pk|rk|ak|api)[_-][A-Za-z0-9._-]{8,}\\b|\\b(?:gh[pousr]_[A-Za-z0-9]+|xox[baprs]-[A-Za-z0-9-]+|AIza[0-9A-Za-z_-]{8,})\\b",
)
private val SETTINGS_SECONDARY_LONG_OPAQUE_TOKEN_PATTERN = Regex("(?<![A-Za-z0-9])[A-Za-z0-9._~+/-]{16,}(?![A-Za-z0-9])")

// A descriptor can consume the next label as its value. Never display arbitrary leftover
// text for labeled errors: only known labels, redaction markers and safe retry copy survive.
private const val VALIDATION_FALLBACK = "Provider error: <redacted-credential>. Check credentials and retry."
private val CREDENTIAL_HINT = Regex(
    """(?i)\b[a-z0-9_]*(?:api[ _-]?key|credential|password|passwd|secret|token|authorization|bearer|basic)s?\b""",
)
private val SAFE_LABELED_FEEDBACK = Regex(
    """(?:Provider error )?(?:(?:access_token|refresh_token|client_secret|api_key|token|authorization): """ +
        """<redacted-credential>(?: |$))+(?:\([45][0-9]{2}\): retry later)?""",
)

// A colon is also ordinary punctuation in retry instructions and clock times. Admit only
// a complete network diagnostic with a closed vocabulary and bounded delay or clock.
private val SAFE_NETWORK_RETRY = Regex(
    """(?i)network (?:error|timeout|unavailable|failure): (?:please )?(?:retry|try again) """ +
        """(?:later|(?:in|after) (?:[0-9]{1,8} ?(?:ms|milliseconds?)|""" +
        """[0-9]{1,3} ?(?:s|sec|seconds?|min|minutes?|hours?))|""" +
        """at (?:[01]?[0-9]|2[0-3]):[0-5][0-9](?::[0-5][0-9])?(?: UTC)?)\.?""",
)

private fun boundedValidationMessage(
    value: String,
    credential: ProviderApiKey? = null,
): String {
    // Do not truncate through a credential before redaction, or scan an unbounded response.
    if (value.length > 2048) return VALIDATION_FALLBACK
    val redacted = credential?.redactFrom(value) ?: value
    val context = redacted.replace(SETTINGS_SECONDARY_REDACTED_CREDENTIAL, " ")
    val hints = CREDENTIAL_HINT.findAll(context)
    // A whitespace-only descriptor can swallow a following assignment as its value.
    for (hint in hints) {
        val separator = context.getOrNull(hint.range.last + 1)
        if (separator != ':' && separator != '=') return VALIDATION_FALLBACK
    }
    // A compact delay with the spelled-out unit can itself look like a long opaque token.
    val closedRetry = hints.none() && SAFE_NETWORK_RETRY.matches(redacted)
    val withoutSecrets = redacted
        .replace(SETTINGS_SECONDARY_AUTHORIZATION_PATTERN, "authorization: $SETTINGS_SECONDARY_REDACTED_CREDENTIAL")
        .replace(SETTINGS_SECONDARY_BEARER_PATTERN) { match ->
            val scheme = match.groupValues[1]
            "$scheme $SETTINGS_SECONDARY_REDACTED_CREDENTIAL"
        }
        .replace(SETTINGS_SECONDARY_CREDENTIAL_LABEL_PATTERN) { match ->
            "${match.groupValues[1]}: $SETTINGS_SECONDARY_REDACTED_CREDENTIAL"
        }
        .replace(SETTINGS_SECONDARY_CREDENTIAL_TOKEN_PATTERN, SETTINGS_SECONDARY_REDACTED_CREDENTIAL)
        .replace(SETTINGS_SECONDARY_LONG_OPAQUE_TOKEN_PATTERN) { match ->
            val token = match.value
            if (
                closedRetry || token == "redacted-credential" ||
                token.none { it.isDigit() || it.isUpperCase() || it in "._~+/-" }
            ) {
                token
            } else {
                SETTINGS_SECONDARY_REDACTED_CREDENTIAL
            }
        }
    // Unknown assignment names are untrusted too. Only closed, already-redacted forms
    // may retain separators; never let an empty hint scan admit an arbitrary assignment.
    val assignment = context.any { it in ":=：＝" }
    val safeRetry = withoutSecrets == "Adapter rejected key $SETTINGS_SECONDARY_REDACTED_CREDENTIAL (401): retry later"
    val safeNetworkRetry = closedRetry && withoutSecrets == redacted
    if ((assignment || hints.any()) && !safeRetry && !safeNetworkRetry && !SAFE_LABELED_FEEDBACK.matches(withoutSecrets)) {
        return VALIDATION_FALLBACK
    }
    if (credential?.isEchoedIn(withoutSecrets) == true) return VALIDATION_FALLBACK
    return withoutSecrets.ifBlank { "Provider validation failed." }
        .takeCodePoints(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS)
}

internal fun String.takeCodePoints(maxCodePoints: Int): String {
    if (length <= maxCodePoints) return this
    var end = 0
    repeat(maxCodePoints) {
        if (end == length) return this
        end += Character.charCount(codePointAt(end))
    }
    return substring(0, end)
}
