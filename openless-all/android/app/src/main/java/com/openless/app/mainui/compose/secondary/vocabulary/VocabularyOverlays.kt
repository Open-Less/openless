package com.openless.app.mainui.compose.secondary.vocabulary

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.AbsoluteAlignment
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.*

@Composable
internal fun WordButton(
    label: String, enabled: Boolean, click: () -> Unit, glyph: String? = null,
    danger: Boolean = false, modifier: Modifier = Modifier, icon: (@Composable (Color) -> Unit)? = null,
) {
    val t = OpenLessTheme.tokens
    val ink = when {
        !enabled -> t.colors.disabledContent
        danger -> t.colors.error
        else -> t.colors.contentPrimary
    }
    Box(modifier.size(t.spacing.touchTarget).clickable(enabled, role = Role.Button, onClick = click)
        .semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        Box(Modifier.size(if (icon == null) WordGeometry.circle else t.spacing.touchTarget)
            .background(if (enabled) t.colors.surfaceElevated else t.colors.disabledContainer, t.shapes.pill),
            contentAlignment = Alignment.Center) {
            if (icon != null) icon(ink) else BasicText(glyph.orEmpty(), Modifier.clearAndSetSemantics {},
                style = t.typography.title.copy(color = ink))
        }
    }
}

internal val VocabularyPanel.overlay: OpenLessOverlay get() = when (this) {
    VocabularyPanel.None -> OpenLessOverlay.None
    VocabularyPanel.Menu -> OpenLessOverlay.Menu
    VocabularyPanel.Add -> OpenLessOverlay.LightInput
    VocabularyPanel.Clear, VocabularyPanel.DeleteSelected -> OpenLessOverlay.Destructive
}

@Composable
internal fun VocabularyOverlays(
    state: VocabularySecondaryState, anchor: IntOffset?, send: (VocabularyAction) -> Unit,
    onEvent: (VocabularyEvent) -> Unit,
) {
    val panel = state.panel
    val menu = panel == VocabularyPanel.Menu
    val cancel = { send(VocabularyAction.Cancel) }
    // Keep the actual button mounted through the fork's Cover morph. Its measured slot is paint-free.
    if (!state.selecting && anchor != null) {
        val available = state.words.isNotEmpty() && !state.locked
        Box(Modifier.fillMaxSize(), contentAlignment = AbsoluteAlignment.TopLeft) {
            OpenLessCornerMenu(
                anchor, "Vocabulary menu", expanded = menu,
                enabled = !state.locked && (menu || panel == VocabularyPanel.None),
                actions = listOf(
                    MenuAction("Select words", state.visible.isNotEmpty() && !state.locked),
                    MenuAction(if (state.pending == null) "Sync to keyboard" else "Syncing…", available),
                    MenuAction("Clear dictionary", available, destructive = true),
                    MenuAction("Cancel", !state.locked),
                ),
                onExpandedChange = { if (it) send(VocabularyAction.Menu) else cancel() },
                onChoice = { index ->
                    when (index) {
                        0 -> send(VocabularyAction.Select)
                        1 -> send(VocabularyAction.Sync)
                        2 -> send(VocabularyAction.Clear)
                        3 -> cancel()
                    }
                },
            )
        }
    }
    OpenLessSheet(panel.overlay, busy = state.locked, onDismiss = cancel) { interactive ->
        AddSheet(state, interactive, send)
    }
    val prompt = if (panel.overlay == OpenLessOverlay.Destructive) {
        val clear = panel == VocabularyPanel.Clear
        val count = if (clear) state.words.size else state.selected.size
        DestructivePrompt(
            if (clear) "Clear entire dictionary?" else "Delete selection?",
            if (state.pending == null) "Delete ($count)" else "Deleting…", "Cancel", state.locked,
        )
    } else null
    OpenLessActionSheet(prompt, onConfirm = { send(VocabularyAction.Confirm) }, onCancel = cancel)
    val toast = state.toast
    OpenLessTopNotice(
        event = toast, message = toast?.notice?.label.orEmpty(), modifier = Modifier.testTag("vocabulary.toast"),
        onUndo = if (state.canUndo) ({ send(VocabularyAction.Undo) }) else null,
        onExpired = { if (toast != null) onEvent(VocabularyEvent.Expire(toast)) },
    )
}

@Composable
private fun AddSheet(state: VocabularySecondaryState, enabled: Boolean, send: (VocabularyAction) -> Unit) {
    val t = OpenLessTheme.tokens
    val focus = remember { FocusRequester() }
    // Exit retains this composition. A new Add scope can also arrive within one frame.
    LaunchedEffect(enabled, state.scope) { if (enabled) focus.requestFocus() }
    Column(Modifier.fillMaxWidth().semantics { paneTitle = "Add word" }
        .verticalScroll(rememberScrollState()).padding(horizontal = WordGeometry.sheetSide)
        .padding(top = t.spacing.card, bottom = WordGeometry.sheetBottom),
        verticalArrangement = Arrangement.spacedBy(t.spacing.card)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
            WordButton("Close", enabled, { send(VocabularyAction.Cancel) }, glyph = "×")
            BasicText("Add word", style = t.typography.headline)
            WordButton(if (state.pending == null) "Confirm" else "Saving", enabled && state.canSubmit,
                { send(VocabularyAction.Submit) }, glyph = if (state.pending == null) "✓" else "…")
        }
        Row(Modifier.fillMaxWidth().heightIn(min = WordGeometry.inputHeight).background(t.colors.surfaceElevated, t.shapes.pill)
            .padding(horizontal = WordGeometry.sheetSide), verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(WordGeometry.gap)) {
            BasicTextField(state.draft, { send(VocabularyAction.Edit(it)) },
                Modifier.weight(1f).focusRequester(focus).testTag("vocabulary.input").semantics {
                    contentDescription = "New word, up to 20 characters"
                    if (state.duplicate) error(VocabularyNotice.Duplicate.label)
                }, enabled = enabled, singleLine = true, textStyle = t.typography.body,
                decorationBox = { inner ->
                    Box {
                        if (state.draft.isEmpty()) BasicText("Chinese or English", style = t.typography.caption)
                        inner()
                    }
                })
            BasicText("${state.draft.length}/$WordLimit", style = t.typography.caption)
        }
        BasicText(when {
            state.duplicate -> VocabularyNotice.Duplicate.label
            state.atCapacity -> "Dictionary is full"
            else -> ""
        }, Modifier.heightIn(min = 16.dp), style = t.typography.footnote.copy(color = t.colors.error))
    }
}
