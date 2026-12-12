package com.openless.app.mainui.compose.routes.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessSearchField
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme

object SettingsRouteSemantics {
    const val ROOT = "routes.settings.root"
    const val SEARCH = "routes.settings.search"
    const val LOADING = "routes.settings.loading"
    const val ERROR = "routes.settings.error"
    const val UNAVAILABLE = "routes.settings.unavailable"
    const val FEEDBACK = "routes.settings.feedback"
    const val SAVE = "routes.settings.save"
    const val VERSION = "routes.settings.version"
    const val DOCK_CLEARANCE = "routes.settings.dock-clearance"

    fun section(id: String): String = "$ROOT.section.$id"
    fun row(id: String): String = "$ROOT.row.$id"
    fun theme(theme: SettingsRouteTheme): String = "$ROOT.theme.${theme.wireValue}"
}

private data class SettingsRow(
    val id: String,
    val title: String,
    val value: String? = null,
    val keywords: String = "",
)

/** P06 settings root. Platform actions are represented only by typed intents. */
@Composable
fun SettingsRoute(
    state: SettingsRouteState,
    onIntent: (SettingsRouteIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = modifier
            .fillMaxSize()
            .background(tokens.colors.canvas)
            .testTag(SettingsRouteSemantics.ROOT)
            .padding(tokens.spacing.page),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        BasicText(
            text = "Settings",
            modifier = Modifier.semantics { heading() },
            style = tokens.typography.largeTitle,
        )
        OpenLessSearchField(
            query = state.query,
            onQueryChange = { onIntent(SettingsRouteIntent.SearchChanged(it)) },
            placeholder = "Search settings…",
            contentDescription = "Search settings",
            modifier = Modifier.testTag(SettingsRouteSemantics.SEARCH),
        )
        SettingsRouteContent(state, onIntent, Modifier.weight(1f))
        Spacer(
            modifier = Modifier
                .height(tokens.spacing.dockClearance)
                .testTag(SettingsRouteSemantics.DOCK_CLEARANCE),
        )
    }
}

@Composable
private fun SettingsRouteContent(
    state: SettingsRouteState,
    onIntent: (SettingsRouteIntent) -> Unit,
    modifier: Modifier,
) {
    val tokens = OpenLessTheme.tokens
    when (val load = state.load) {
        SettingsRouteLoad.Loading -> BasicText(
            text = "Loading settings…",
            modifier = modifier.testTag(SettingsRouteSemantics.LOADING),
            style = tokens.typography.body,
        )
        is SettingsRouteLoad.Error -> Column(
            modifier = modifier.testTag(SettingsRouteSemantics.ERROR),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
        ) {
            BasicText(text = "Could not load settings: ${load.message}", style = tokens.typography.secondary)
            OpenLessSemanticButton(
                label = "Retry",
                state = OpenLessComponentState(contentDescription = "Retry loading settings"),
                onClick = { onIntent(SettingsRouteIntent.RetryLoad) },
            )
        }
        is SettingsRouteLoad.Unavailable -> BasicText(
            text = "Unavailable: ${load.reason}",
            modifier = modifier.testTag(SettingsRouteSemantics.UNAVAILABLE),
            style = tokens.typography.secondary,
        )
        is SettingsRouteLoad.Ready -> SettingsReadyContent(state, load.snapshot, onIntent, modifier)
    }
}

@Composable
private fun SettingsReadyContent(
    state: SettingsRouteState,
    snapshot: SettingsRouteSnapshot,
    onIntent: (SettingsRouteIntent) -> Unit,
    modifier: Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val draft = state.draft?.takeIf { it.baseRevision == snapshot.revision } ?: SettingsRouteDraft.from(snapshot)
    val query = state.query.trim()
    val matches: (SettingsRow) -> Boolean = { row ->
        query.isBlank() || (row.title + " " + row.keywords + " " + (row.value ?: "")).contains(query, ignoreCase = true)
    }
    val inputRows = listOf(
        SettingsRow("keyboard", "Add OpenLess Keyboard", keywords = "install enable keyboard"),
        SettingsRow("voice", "Voice settings", keywords = "voice microphone speech"),
        SettingsRow("typing", "Typing settings", keywords = "typing dictionary layout"),
    ).filter(matches)
    val generalRows = listOf(
        SettingsRow("appearance", "Language & appearance", snapshot.theme.label, "theme language accent"),
    ).filter(matches)
    val aboutRows = listOf(
        SettingsRow("help", "Help center", keywords = "help documentation"),
        SettingsRow("release-notes", "Release notes", keywords = "release updates"),
        SettingsRow("privacy", "Privacy & data", keywords = "privacy security"),
        SettingsRow("license", "Open source licenses", keywords = "license"),
    ).filter(matches)

    Column(
        modifier = modifier
            .verticalScroll(rememberScrollState())
            .fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.section),
    ) {
        if (inputRows.isNotEmpty()) SettingsSection("input", "Input & voice", inputRows)
        SettingsAppearanceSection(state, draft, onIntent, visible = query.isBlank() || "appearance theme language".contains(query, ignoreCase = true))
        SettingsRetentionSection(
            state = state,
            draft = draft,
            onIntent = onIntent,
            visible = query.isBlank() || "history retention records audio recording".contains(query, ignoreCase = true),
        )
        if (generalRows.any { it.id != "appearance" }) {
            SettingsSection("general", "General", generalRows.filter { it.id != "appearance" })
        }
        if (aboutRows.isNotEmpty()) SettingsSection("about", "Help & about", aboutRows)
        if (inputRows.isEmpty() && generalRows.isEmpty() && aboutRows.isEmpty()) {
            BasicText("No settings match this search.", style = tokens.typography.body)
        }
        if (query.isBlank()) {
            BasicText(
                text = SETTINGS_ROUTE_VERSION,
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag(SettingsRouteSemantics.VERSION)
                    .padding(vertical = tokens.spacing.control),
                style = tokens.typography.caption.copy(color = tokens.colors.contentSecondary),
            )
        }
        SettingsFeedback(state, onIntent)
    }
}

@Composable
private fun SettingsRetentionSection(
    state: SettingsRouteState,
    draft: SettingsRouteDraft,
    onIntent: (SettingsRouteIntent) -> Unit,
    visible: Boolean,
) {
    if (!visible) return
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(SettingsRouteSemantics.section("retention")),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        BasicText(text = "History & audio", style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(tokens.spacing.card),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
            ) {
                BasicText(text = "History retention days", style = tokens.typography.body)
                BasicTextField(
                    value = draft.retentionDaysText,
                    onValueChange = { onIntent(SettingsRouteIntent.SetRetentionDaysText(it)) },
                    enabled = state.canEdit,
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    textStyle = tokens.typography.body,
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(tokens.colors.surfaceMuted, tokens.shapes.control)
                        .border(1.dp, tokens.colors.outline, tokens.shapes.control)
                        .testTag(SettingsRouteSemantics.row("retention-input"))
                        .padding(tokens.spacing.control),
                )
                draft.validationMessage?.let {
                    BasicText(text = it, style = tokens.typography.secondary.copy(color = tokens.colors.error))
                }
                OpenLessSemanticButton(
                    label = if (draft.debugAudio) "Debug audio: On" else "Debug audio: Off",
                    state = OpenLessComponentState(
                        enabled = state.canEdit,
                        selected = draft.debugAudio,
                        contentDescription = "Retain debug audio: ${if (draft.debugAudio) "On" else "Off"}",
                    ),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(SettingsRouteSemantics.row("debug-audio")),
                    onClick = { onIntent(SettingsRouteIntent.SetDebugAudio(!draft.debugAudio)) },
                )
                OpenLessSemanticButton(
                    label = if (state.feedback is SettingsRouteFeedback.Saving) "Saving…" else "Save settings",
                    state = OpenLessComponentState(
                        enabled = state.saveRequest() != null,
                        busy = state.feedback is SettingsRouteFeedback.Saving,
                        contentDescription = "Save settings",
                    ),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(SettingsRouteSemantics.SAVE),
                    onClick = { onIntent(SettingsRouteIntent.Save) },
                )
            }
        }
    }
}

@Composable
private fun SettingsAppearanceSection(
    state: SettingsRouteState,
    draft: SettingsRouteDraft,
    onIntent: (SettingsRouteIntent) -> Unit,
    visible: Boolean,
) {
    if (!visible) return
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(SettingsRouteSemantics.section("appearance")),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        BasicText(text = "Appearance", style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(tokens.spacing.card),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
            ) {
                BasicText(text = "Theme", style = tokens.typography.body)
                Row(horizontalArrangement = Arrangement.spacedBy(tokens.spacing.control)) {
                    SettingsRouteTheme.values().forEach { theme ->
                        OpenLessSemanticButton(
                            label = theme.label,
                            state = OpenLessComponentState(
                                enabled = state.canEdit,
                                selected = draft.theme == theme,
                                contentDescription = "Theme: ${theme.label}",
                            ),
                            modifier = Modifier
                                .weight(1f)
                                .testTag(SettingsRouteSemantics.theme(theme)),
                            onClick = { onIntent(SettingsRouteIntent.SetTheme(theme)) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingsSection(
    id: String,
    title: String,
    rows: List<SettingsRow>,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(SettingsRouteSemantics.section(id)),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        BasicText(text = title, style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
            Column {
                rows.forEachIndexed { index, row ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .testTag(SettingsRouteSemantics.row(row.id))
                            .padding(tokens.spacing.card),
                        horizontalArrangement = Arrangement.spacedBy(tokens.spacing.control),
                    ) {
                        BasicText(row.title, modifier = Modifier.weight(1f), style = tokens.typography.body)
                        row.value?.let { BasicText(it, style = tokens.typography.secondary) }
                    }
                    if (index != rows.lastIndex) {
                        Spacer(
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(1.dp)
                                .background(tokens.colors.divider),
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingsFeedback(state: SettingsRouteState, onIntent: (SettingsRouteIntent) -> Unit) {
    val feedback = state.feedback
    if (feedback is SettingsRouteFeedback.Idle) return
    val tokens = OpenLessTheme.tokens
    val message = when (feedback) {
        SettingsRouteFeedback.Idle -> ""
        SettingsRouteFeedback.Saving -> "Saving settings…"
        is SettingsRouteFeedback.Saved -> "Settings saved (revision ${feedback.revision})."
        is SettingsRouteFeedback.Error -> "Save failed: ${feedback.message}"
        is SettingsRouteFeedback.Conflict -> "Settings changed elsewhere. Reload before saving this draft."
        is SettingsRouteFeedback.Validation -> feedback.message
        SettingsRouteFeedback.NoChanges -> "No settings changes to save."
        is SettingsRouteFeedback.Uncertain -> feedback.message
    }
    Column(
        modifier = Modifier.testTag(SettingsRouteSemantics.FEEDBACK),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        BasicText(
            text = message,
            style = tokens.typography.secondary.copy(
                color = if (feedback is SettingsRouteFeedback.Saved) tokens.colors.contentSecondary else tokens.colors.error,
            ),
        )
        if (feedback is SettingsRouteFeedback.Validation || feedback is SettingsRouteFeedback.Error) {
            OpenLessSemanticButton(
                label = "Dismiss",
                state = OpenLessComponentState(contentDescription = "Dismiss settings feedback"),
                onClick = { onIntent(SettingsRouteIntent.Restore(state.query, state.draft)) },
            )
        }
    }
}
