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
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessLargeTitlePage
import com.openless.app.mainui.compose.designsystem.OpenLessNavigationRow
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

internal fun settingsFeedbackOffersReload(feedback: SettingsRouteFeedback): Boolean =
    feedback is SettingsRouteFeedback.Conflict || feedback is SettingsRouteFeedback.Uncertain

/** P06 settings root. Platform actions are represented only by typed intents. */
@Composable
fun SettingsRoute(
    state: SettingsRouteState,
    onIntent: (SettingsRouteIntent) -> Unit,
    modifier: Modifier = Modifier,
    reserveDockClearance: Boolean = true,
    onDestination: ((SettingsRowDestination) -> Unit)? = null,
) {
    val tokens = OpenLessTheme.tokens
    val chinese = LocalConfiguration.current.locales[0]?.language == "zh"
    OpenLessLargeTitlePage(
        title = (if (chinese) "设置" else "Settings"),
        modifier = modifier.fillMaxSize().testTag(SettingsRouteSemantics.ROOT),
    ) {
        OpenLessSearchField(
            query = state.query,
            onQueryChange = { onIntent(SettingsRouteIntent.SearchChanged(it)) },
            placeholder = (if (chinese) "搜索设置…" else "Search settings…"),
            contentDescription = (if (chinese) "搜索设置" else "Search settings"),
            modifier = Modifier.testTag(SettingsRouteSemantics.SEARCH),
        )
        // Measure the full body inside the scaffold's scroll column, not the viewport remainder.
        SettingsRouteContent(state, onIntent, onDestination, Modifier)
        if (reserveDockClearance) Spacer(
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
    onDestination: ((SettingsRowDestination) -> Unit)?,
    modifier: Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val chinese = LocalConfiguration.current.locales[0]?.language == "zh"
    when (val load = state.load) {
        SettingsRouteLoad.Loading -> BasicText(
            text = if (chinese) "正在加载设置…" else "Loading settings…",
            modifier = modifier.testTag(SettingsRouteSemantics.LOADING),
            style = tokens.typography.body,
        )
        is SettingsRouteLoad.Error -> Column(
            modifier = modifier.testTag(SettingsRouteSemantics.ERROR),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            BasicText(text = if (chinese) "设置加载失败：${load.message}" else "Could not load settings: ${load.message}", style = tokens.typography.footnote)
            OpenLessSemanticButton(
                label = if (chinese) "重试" else "Retry",
                state = OpenLessComponentState(contentDescription = if (chinese) "重新加载设置" else "Retry loading settings"),
                onClick = { onIntent(SettingsRouteIntent.RetryLoad) },
            )
        }
        is SettingsRouteLoad.Unavailable -> BasicText(
            text = if (chinese) "设置暂不可用：${load.reason}" else "Unavailable: ${load.reason}",
            modifier = modifier.testTag(SettingsRouteSemantics.UNAVAILABLE),
            style = tokens.typography.footnote,
        )
        is SettingsRouteLoad.Ready -> SettingsReadyContent(state, load.snapshot, onIntent, onDestination, modifier)
    }
}

@Composable
private fun SettingsReadyContent(
    state: SettingsRouteState,
    snapshot: SettingsRouteSnapshot,
    onIntent: (SettingsRouteIntent) -> Unit,
    onDestination: ((SettingsRowDestination) -> Unit)?,
    modifier: Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val draft = state.draft?.takeIf { it.baseRevision == snapshot.revision } ?: SettingsRouteDraft.from(snapshot)
    val query = state.query.trim()
    val chinese = LocalConfiguration.current.locales[0]?.language == "zh"
    val matchedSections = settingsRouteSearchSections(snapshot, query, draft, chinese)

    Column(
        modifier = modifier
            .fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.section),
    ) {
        if (matchedSections.showTrial) OpenLessNavigationRow(
            title = if (chinese) "空白试打" else "Blank typing test",
            description = if (chinese) "临时输入，不保存、不发送" else "Temporary text, not saved or sent",
            modifier = Modifier.fillMaxWidth().testTag(SettingsRouteSemantics.row("trial")),
            subtitle = if (chinese) "立即试打" else "Try now",
            onClick = onDestination?.let { open -> { open(SettingsRowDestination.Typing) } },
        )
        if (query.isBlank()) BasicText(
            text = if (chinese) "键盘状态请在系统设置中查看" else "Check keyboard availability in system settings",
            modifier = Modifier.fillMaxWidth().padding(vertical = tokens.spacing.card),
            style = tokens.typography.footnote.copy(color = tokens.colors.contentSecondary),
        )
        if (matchedSections.input.isNotEmpty()) SettingsSection(
            "input", if (chinese) "输入习惯与键盘功能" else "Typing & keyboard", matchedSections.input, onDestination,
        )
        if (matchedSections.speech.isNotEmpty()) SettingsSection(
            "speech", if (chinese) "语音、润色与翻译" else "Speech, polishing and translation", matchedSections.speech, onDestination,
        )
        if (matchedSections.devices.isNotEmpty()) SettingsSection(
            "devices", if (chinese) "设备与远程" else "Devices & remote", matchedSections.devices, onDestination,
        )
        SettingsAppearanceSection(state, draft, onIntent, visible = matchedSections.appearance.isNotEmpty())
        if (matchedSections.showSave) {
            if (matchedSections.retention.isEmpty() && draft.validationMessage != null) {
                BasicText(
                    if (chinese) "请清除搜索，在「历史与音频」中修正保留天数后再保存。"
                    else "Clear the search and correct retention days under History & audio before saving.",
                    style = tokens.typography.footnote.copy(color = tokens.colors.error),
                )
            }
            OpenLessSemanticButton(
                label = if (state.feedback is SettingsRouteFeedback.Saving) (if (chinese) "正在保存…" else "Saving…") else (if (chinese) "保存设置" else "Save settings"),
                state = OpenLessComponentState(
                    enabled = state.saveRequest() != null,
                    busy = state.feedback is SettingsRouteFeedback.Saving,
                    contentDescription = (if (chinese) "保存设置" else "Save settings"),
                ),
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag(SettingsRouteSemantics.SAVE),
                onClick = { onIntent(SettingsRouteIntent.Save) },
            )
        }
        if (matchedSections.about.isNotEmpty()) SettingsSection("about", if (chinese) "隐私与帮助" else "Privacy & help", matchedSections.about, onDestination)
        // Diagnostics-adjacent retention/debug controls stay last (low frequency).
        SettingsRetentionSection(state, draft, onIntent, visible = matchedSections.retention.isNotEmpty())
        if (!matchedSections.hasVisibleSections) {
            BasicText(if (chinese) "未找到匹配的设置" else "No settings match this search.", style = tokens.typography.body)
        }
        if (query.isBlank()) {
            BasicText(
                text = SETTINGS_ROUTE_VERSION,
                modifier = Modifier
                    .fillMaxWidth()
                    .testTag(SettingsRouteSemantics.VERSION)
                    .padding(vertical = tokens.spacing.card),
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
    val chinese = LocalConfiguration.current.locales[0]?.language == "zh"
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(SettingsRouteSemantics.section("retention")),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        BasicText(text = (if (chinese) "历史与音频" else "History & audio"), style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(tokens.spacing.card),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
            ) {
                BasicText(text = (if (chinese) "历史记录保留天数" else "History retention days"), style = tokens.typography.body)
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
                        .padding(tokens.spacing.card),
                )
                draft.validationMessage?.let {
                    BasicText(text = settingsFeedbackText(SettingsRouteFeedback.Validation(it), chinese), style = tokens.typography.footnote.copy(color = tokens.colors.error))
                }
                OpenLessSemanticButton(
                    label = if (chinese) (if (draft.debugAudio) "调试音频：开" else "调试音频：关") else if (draft.debugAudio) "Debug audio: On" else "Debug audio: Off",
                    state = OpenLessComponentState(
                        enabled = state.canEdit,
                        selected = draft.debugAudio,
                        contentDescription = if (chinese) "保留调试音频：${if (draft.debugAudio) "开" else "关"}" else "Retain debug audio: ${if (draft.debugAudio) "On" else "Off"}",
                    ),
                    modifier = Modifier
                        .fillMaxWidth()
                        .testTag(SettingsRouteSemantics.row("debug-audio")),
                    onClick = { onIntent(SettingsRouteIntent.SetDebugAudio(!draft.debugAudio)) },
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
    val chinese = LocalConfiguration.current.locales[0]?.language == "zh"
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(SettingsRouteSemantics.section("appearance")),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        BasicText(text = (if (chinese) "外观" else "Appearance"), style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.padding(tokens.spacing.card),
                verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
            ) {
                BasicText(text = (if (chinese) "主题" else "Theme"), style = tokens.typography.body)
                Row(horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card)) {
                    SettingsRouteTheme.values().forEach { theme ->
                        OpenLessSemanticButton(
                            label = theme.displayName(chinese),
                            state = OpenLessComponentState(
                                enabled = state.canEdit,
                                selected = draft.theme == theme,
                                contentDescription = if (chinese) "主题：${theme.displayName(true)}" else "Theme: ${theme.label}",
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
    rows: List<SettingsRouteSearchRow>,
    onDestination: ((SettingsRowDestination) -> Unit)?,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(SettingsRouteSemantics.section(id)),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        BasicText(text = title, style = tokens.typography.subhead)
        OpenLessGlassSurface(modifier = Modifier.fillMaxWidth()) {
            Column {
                rows.forEachIndexed { index, row ->
                    key(row.id) {
                        OpenLessNavigationRow(
                            title = row.title,
                            description = row.value?.let { "${row.title}，当前$it" } ?: row.title,
                            modifier = Modifier.fillMaxWidth().testTag(SettingsRouteSemantics.row(row.id)),
                            subtitle = row.value,
                            onClick = onDestination?.let { open -> { open(row.destination) } },
                        )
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
    val offersReload = settingsFeedbackOffersReload(feedback)
    val tokens = OpenLessTheme.tokens
    val chinese = LocalConfiguration.current.locales[0]?.language == "zh"
    val message = settingsFeedbackText(feedback, chinese)
    Column(
        modifier = Modifier.testTag(SettingsRouteSemantics.FEEDBACK),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        BasicText(
            text = message,
            style = tokens.typography.footnote.copy(
                color = if (feedback is SettingsRouteFeedback.Saved) tokens.colors.contentSecondary else tokens.colors.error,
            ),
        )
        if (offersReload ||
            feedback is SettingsRouteFeedback.Validation ||
            feedback is SettingsRouteFeedback.Error
        ) {
            OpenLessSemanticButton(
                label = if (offersReload) (if (chinese) "重新加载设置" else "Reload settings") else (if (chinese) "关闭" else "Dismiss"),
                state = OpenLessComponentState(
                    contentDescription = if (offersReload) {
                        if (chinese) "重新加载设置后再编辑" else "Reload settings before editing"
                    } else if (chinese) "关闭设置提示" else "Dismiss settings feedback",
                ),
                onClick = {
                    if (offersReload) {
                        onIntent(SettingsRouteIntent.RetryLoad)
                    } else {
                        onIntent(SettingsRouteIntent.Restore(state.query, state.draft))
                    }
                },
            )
        }
    }
}
