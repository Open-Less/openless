package com.openless.app.mainui.compose.host

import android.os.Bundle
import com.openless.app.mainui.compose.bridge.Issue14Restoration
import com.openless.app.mainui.compose.history.HistoryRestoration
import com.openless.app.mainui.compose.routes.settings.SettingsRouteDraft
import com.openless.app.mainui.compose.routes.settings.SettingsRouteEdits
import com.openless.app.mainui.compose.routes.settings.SettingsRoutePendingSave
import com.openless.app.mainui.compose.routes.settings.SettingsRouteSaveRequest
import com.openless.app.mainui.compose.routes.settings.SettingsRouteSnapshot
import com.openless.app.mainui.compose.routes.settings.SettingsRouteTheme
import com.openless.app.mainui.compose.secondary.history.HistorySecondaryRestoration

/** Complete Compose presentation snapshot carried by the existing Activity seam. */
data class ComposeHostRestoration(
    val bridge: Issue14Restoration,
    val history: HistoryRestoration = HistoryRestoration("history", 0L, null),
    val historySecondary: HistorySecondaryRestoration? = null,
    val primaryFabMenuOpen: Boolean = false,
    val historySecondaryMenuOpen: Boolean = false,
    val historySecondaryLiftedRecordId: String? = null,
    val historySecondarySelectionMode: Boolean = false,
)

/** Exact conversion to the existing Activity/View restoration representation. */
data class ComposeActivityRestoration(
    val route: String,
    val section: String,
    val scrollPositions: Map<String, Int>,
    val backStack: List<String>,
    val uncertainMutation: Boolean,
    val styleQuery: String = "",
    val styleEditMode: Boolean = false,
    val activeStyleId: String? = null,
    val settingsQuery: String = "",
    val settingsSnapshot: SettingsRouteSnapshot? = null,
    val settingsDraft: SettingsRouteDraft? = null,
    val settingsPendingSave: SettingsRoutePendingSave? = null,
) {
    companion object {
        private val routes = mapOf("overview" to "OVERVIEW", "history" to "HISTORY", "vocabulary" to "VOCABULARY", "settings" to "SETTINGS", "style" to "STYLE")
        private val sections = mapOf("my-styles" to "MY_STYLES", "marketplace" to "MARKETPLACE", "translation" to "TRANSLATION")

        private fun normalize(value: String?): String? = value?.trim()?.lowercase()?.replace('_', '-')

        fun from(value: Issue14Restoration): ComposeActivityRestoration {
            val mappedBackStack = value.backStack.mapNotNull { key ->
                val parts = key.split(':', limit = 2)
                val route = routes[normalize(parts.getOrNull(0))] ?: return@mapNotNull null
                val section = sections[normalize(parts.getOrNull(1))] ?: return@mapNotNull null
                "$route:$section"
            }.takeLast(32)
            return ComposeActivityRestoration(
                route = routes[normalize(value.route)] ?: "OVERVIEW",
                section = sections[normalize(value.section)] ?: "MY_STYLES",
                scrollPositions = value.scrollPositions.mapNotNull { (key, position) ->
                    normalizeActivityScrollKey(key)?.let { it to position.coerceAtLeast(0) }
                }.toMap(),
                backStack = mappedBackStack,
                uncertainMutation = value.uncertainMutation,
            )
        }

        fun toCompose(value: Issue14Restoration): Issue14Restoration {
            val route = normalize(value.route)?.takeIf { it in routes } ?: "overview"
            val section = normalize(value.section)?.takeIf { it in sections } ?: "my-styles"
            val backStack = value.backStack.mapNotNull { key ->
                val parts = key.split(':', limit = 2)
                val mappedRoute = normalize(parts.getOrNull(0))?.takeIf { it in routes } ?: return@mapNotNull null
                val mappedSection = normalize(parts.getOrNull(1))?.takeIf { it in sections } ?: return@mapNotNull null
                "$mappedRoute:$mappedSection"
            }.takeLast(32)
            return value.copy(
                route = route,
                section = section,
                scrollPositions = value.scrollPositions.mapNotNull { (key, position) ->
                    normalizeComposeScrollKey(key)?.let { it to position.coerceAtLeast(0) }
                }.toMap(),
                backStack = backStack,
            )
        }

        fun fromBundle(bundle: Bundle): ComposeActivityRestoration {
            val bridge = from(Issue14Restoration(
                route = bundle.getString("main.destination").orEmpty(),
                section = bundle.getString("main.section").orEmpty(),
                scrollPositions = bundle.getBundle("main.scrolls")?.let { values ->
                    values.keySet().associateWith { values.getInt(it) }
                }.orEmpty(),
                backStack = bundle.getStringArrayList("main.stack").orEmpty(),
                uncertainMutation = bundle.getBoolean("main.uncertainMutation", false),
            ))
            return bridge.copy(
                styleQuery = bundle.getString(KEY_STYLE_QUERY).orEmpty().take(120),
                styleEditMode = bundle.getBoolean(KEY_STYLE_EDIT_MODE, false),
                activeStyleId = bundle.getString(KEY_STYLE_ACTIVE_ID),
                settingsQuery = bundle.getString(KEY_SETTINGS_QUERY).orEmpty().take(120),
                settingsSnapshot = readSettingsSnapshot(bundle),
                settingsDraft = readSettingsDraft(bundle),
                settingsPendingSave = readPendingSave(bundle),
            )
        }

        fun writeTo(value: ComposeActivityRestoration, bundle: Bundle) {
            bundle.putBoolean("main.uncertainMutation", value.uncertainMutation)
            bundle.putString("main.destination", value.route)
            bundle.putString("main.section", value.section)
            bundle.putStringArrayList("main.stack", ArrayList(value.backStack))
            Bundle().also { positions ->
                value.scrollPositions.forEach { (key, position) -> positions.putInt(key, position) }
                bundle.putBundle("main.scrolls", positions)
            }
            bundle.putString(KEY_STYLE_QUERY, value.styleQuery)
            bundle.putBoolean(KEY_STYLE_EDIT_MODE, value.styleEditMode)
            value.activeStyleId?.let { bundle.putString(KEY_STYLE_ACTIVE_ID, it) }
            bundle.putString(KEY_SETTINGS_QUERY, value.settingsQuery)
            value.settingsSnapshot?.let { snapshot ->
                bundle.putString(KEY_SETTINGS_SNAPSHOT_THEME, snapshot.theme.wireValue)
                bundle.putInt(KEY_SETTINGS_SNAPSHOT_RETENTION, snapshot.retentionDays)
                bundle.putBoolean(KEY_SETTINGS_SNAPSHOT_AUDIO, snapshot.debugAudio)
                bundle.putLong(KEY_SETTINGS_SNAPSHOT_REVISION, snapshot.revision)
            }
            value.settingsDraft?.let { draft ->
                bundle.putLong(KEY_SETTINGS_DRAFT_BASE_REVISION, draft.baseRevision)
                bundle.putString(KEY_SETTINGS_DRAFT_THEME, draft.theme.wireValue)
                bundle.putString(KEY_SETTINGS_DRAFT_RETENTION, draft.retentionDaysText)
                bundle.putBoolean(KEY_SETTINGS_DRAFT_AUDIO, draft.debugAudio)
            }
            value.settingsPendingSave?.let { pending ->
                bundle.putLong(KEY_SETTINGS_PENDING_GENERATION, pending.generation)
                bundle.putLong(KEY_SETTINGS_PENDING_REVISION, pending.request.expectedRevision)
                pending.request.edits.theme?.let { bundle.putString(KEY_SETTINGS_PENDING_THEME, it.wireValue) }
                pending.request.edits.retentionDays?.let { bundle.putInt(KEY_SETTINGS_PENDING_RETENTION, it) }
                pending.request.edits.debugAudio?.let { bundle.putBoolean(KEY_SETTINGS_PENDING_AUDIO, it) }
            }
        }

        private const val KEY_STYLE_QUERY = "compose.style.query"
        private const val KEY_STYLE_EDIT_MODE = "compose.style.editMode"
        private const val KEY_STYLE_ACTIVE_ID = "compose.style.activeStyleId"
        private const val KEY_SETTINGS_QUERY = "compose.settings.query"
        private const val KEY_SETTINGS_SNAPSHOT_THEME = "compose.settings.snapshot.theme"
        private const val KEY_SETTINGS_SNAPSHOT_RETENTION = "compose.settings.snapshot.retention"
        private const val KEY_SETTINGS_SNAPSHOT_AUDIO = "compose.settings.snapshot.audio"
        private const val KEY_SETTINGS_SNAPSHOT_REVISION = "compose.settings.snapshot.revision"
        private const val KEY_SETTINGS_DRAFT_BASE_REVISION = "compose.settings.draft.baseRevision"
        private const val KEY_SETTINGS_DRAFT_THEME = "compose.settings.draft.theme"
        private const val KEY_SETTINGS_DRAFT_RETENTION = "compose.settings.draft.retention"
        private const val KEY_SETTINGS_DRAFT_AUDIO = "compose.settings.draft.audio"
        private const val KEY_SETTINGS_PENDING_GENERATION = "compose.settings.pending.generation"
        private const val KEY_SETTINGS_PENDING_REVISION = "compose.settings.pending.revision"
        private const val KEY_SETTINGS_PENDING_THEME = "compose.settings.pending.theme"
        private const val KEY_SETTINGS_PENDING_RETENTION = "compose.settings.pending.retention"
        private const val KEY_SETTINGS_PENDING_AUDIO = "compose.settings.pending.audio"

        private fun readTheme(bundle: Bundle, key: String): SettingsRouteTheme? =
            bundle.getString(key)?.let(SettingsRouteTheme::fromWire)

        private fun readSettingsSnapshot(bundle: Bundle): SettingsRouteSnapshot? {
            if (!bundle.containsKey(KEY_SETTINGS_SNAPSHOT_REVISION)) return null
            val theme = readTheme(bundle, KEY_SETTINGS_SNAPSHOT_THEME) ?: return null
            return runCatching {
                SettingsRouteSnapshot(
                    theme = theme,
                    retentionDays = bundle.getInt(KEY_SETTINGS_SNAPSHOT_RETENTION),
                    debugAudio = bundle.getBoolean(KEY_SETTINGS_SNAPSHOT_AUDIO),
                    revision = bundle.getLong(KEY_SETTINGS_SNAPSHOT_REVISION),
                )
            }.getOrNull()
        }

        private fun readSettingsDraft(bundle: Bundle): SettingsRouteDraft? {
            if (!bundle.containsKey(KEY_SETTINGS_DRAFT_BASE_REVISION)) return null
            val theme = readTheme(bundle, KEY_SETTINGS_DRAFT_THEME) ?: return null
            return runCatching {
                SettingsRouteDraft(
                    baseRevision = bundle.getLong(KEY_SETTINGS_DRAFT_BASE_REVISION),
                    theme = theme,
                    retentionDaysText = bundle.getString(KEY_SETTINGS_DRAFT_RETENTION).orEmpty(),
                    debugAudio = bundle.getBoolean(KEY_SETTINGS_DRAFT_AUDIO),
                )
            }.getOrNull()
        }

        private fun readPendingSave(bundle: Bundle): SettingsRoutePendingSave? {
            if (!bundle.containsKey(KEY_SETTINGS_PENDING_GENERATION)) return null
            val edits = SettingsRouteEdits(
                theme = readTheme(bundle, KEY_SETTINGS_PENDING_THEME),
                retentionDays = if (bundle.containsKey(KEY_SETTINGS_PENDING_RETENTION)) {
                    bundle.getInt(KEY_SETTINGS_PENDING_RETENTION)
                } else null,
                debugAudio = if (bundle.containsKey(KEY_SETTINGS_PENDING_AUDIO)) {
                    bundle.getBoolean(KEY_SETTINGS_PENDING_AUDIO)
                } else null,
            )
            if (edits.isEmpty) return null
            return runCatching {
                SettingsRoutePendingSave(
                    generation = bundle.getLong(KEY_SETTINGS_PENDING_GENERATION),
                    request = SettingsRouteSaveRequest(
                        expectedRevision = bundle.getLong(KEY_SETTINGS_PENDING_REVISION),
                        edits = edits,
                    ),
                )
            }.getOrNull()
        }

        private fun normalizeActivityScrollKey(key: String): String? {
            val parts = key.split(':', limit = 2)
            val route = routes[normalize(parts.getOrNull(0))] ?: return null
            val section = sections[normalize(parts.getOrNull(1))] ?: return null
            return "$route:$section"
        }

        private fun normalizeComposeScrollKey(key: String): String? {
            val parts = key.split(':', limit = 2)
            val route = normalize(parts.getOrNull(0))?.takeIf { it in routes } ?: return null
            val section = normalize(parts.getOrNull(1))?.takeIf { it in sections } ?: return null
            return "$route:$section"
        }
    }
}