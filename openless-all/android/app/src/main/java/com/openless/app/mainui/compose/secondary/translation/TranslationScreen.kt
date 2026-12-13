package com.openless.app.mainui.compose.secondary.translation

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag

import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.openless.app.mainui.compose.designsystem.OpenLessComponentState
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessSearchField
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme

object TranslationSemantics {
    const val ROOT = "openless.translation.secondary"
    const val TITLE = "$ROOT.title"
    const val LIST = "$ROOT.list"
    const val SEARCH = "$ROOT.search"
    const val OUTPUT = "$ROOT.output"
    const val OUTPUT_MENU = "$ROOT.output.menu"
    const val EMPTY = "$ROOT.empty"
    const val ADD = "$ROOT.add"
    const val DELETE_ACTION_REQUIRES_OPEN_ROW = "$ROOT.delete.requires_open_row"
    fun language(id: String): String = "$ROOT.language.$id"
    fun delete(id: String): String = "${language(id)}.delete"
}

@Composable
fun TranslationScreen(
    state: TranslationState,
    onIntent: (TranslationIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Box(
        modifier = modifier
            .fillMaxSize()
            .background(tokens.colors.canvas)
            .testTag(TranslationSemantics.ROOT),
    ) {
        Column(
            modifier = Modifier.fillMaxSize().padding(horizontal = tokens.spacing.page),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            BasicText(
                "Translation",
                modifier = Modifier
                    .padding(top = tokens.spacing.page)
                    .testTag(TranslationSemantics.TITLE)
                    .semantics { heading() },
                style = tokens.typography.largeTitle,
            )
            TranslationOutputSelector(
                state = state,
                onIntent = onIntent,
            )
            if (state.emptyGuidanceVisible) {
                TranslationEmpty(onAdd = { onIntent(TranslationIntent.RequestAddLanguage) })
            } else {
                LazyColumn(
                    modifier = Modifier.weight(1f).fillMaxWidth().testTag(TranslationSemantics.LIST),
                    verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
                    contentPadding = PaddingValues(bottom = (TranslationRouteContract.SEARCH_CLEARANCE_DP + 24).dp),
                ) {
                    items(state.visibleLanguages, key = { it.id }) { language ->
                        TranslationLanguageRow(
                            language = language,
                            swipe = state.swipe,
                            busy = state.pendingDeleteLanguageId == language.id,
                            onIntent = onIntent,
                        )
                    }
                    if (state.visibleLanguages.isEmpty()) item {
                        BasicText("No target languages match this search.", style = tokens.typography.body)
                    }
                }
            }
            Spacer(Modifier.height(TranslationRouteContract.SEARCH_CLEARANCE_DP.dp))
        }
        OpenLessGlassSurface(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .padding(horizontal = tokens.spacing.page, vertical = 12.dp)
                .zIndex(2f)
                .testTag(TranslationSemantics.SEARCH),
            contentDescription = "Target language search",
        ) {
            OpenLessSearchField(
                query = state.query,
                onQueryChange = { onIntent(TranslationIntent.SearchChanged(it)) },
                placeholder = "Search target languages…",
                contentDescription = "Search target languages",
            )
        }
        if (state.menuOpen) {
            TranslationOutputMenu(
                options = state.menuOptions,
                selectedId = state.defaultOutputLanguageId,
                onSelect = { onIntent(TranslationIntent.SelectDefaultOutput(it)) },
            )
        }
    }
}

@Composable
private fun TranslationOutputSelector(
    state: TranslationState,
    onIntent: (TranslationIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val selected = state.languages.firstOrNull { it.id == state.defaultOutputLanguageId }
    OpenLessGlassSurface(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(TranslationSemantics.OUTPUT)
            .semantics {
                contentDescription = "Default output language"
                stateDescription = selected?.name ?: "Add a target language first"
            }
            .padding(tokens.spacing.card),
        contentDescription = "Default output language",
    ) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Column {
                BasicText("Default output language", style = tokens.typography.headline)
                BasicText(selected?.name ?: "Add a target language first", style = tokens.typography.subhead)
            }
            OpenLessSemanticButton(
                label = "Choose",
                state = OpenLessComponentState(contentDescription = "Choose default output language"),
                onClick = { onIntent(TranslationIntent.ToggleOutputMenu) },
            )
        }
    }
}

@Composable
private fun BoxScope.TranslationOutputMenu(
    options: List<TranslationLanguage>,
    selectedId: String?,
    onSelect: (String) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    OpenLessGlassSurface(
        modifier = Modifier
            .align(Alignment.TopEnd)
            .padding(top = 132.dp, end = tokens.spacing.page)
            .zIndex(5f)
            .testTag(TranslationSemantics.OUTPUT_MENU),
        contentDescription = "Default output language menu",
    ) {
        Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            options.forEach { language ->
                OpenLessSemanticButton(
                    label = language.name,
                    state = OpenLessComponentState(
                        selected = language.id == selectedId,
                        contentDescription = "Select ${language.name} as default output language",
                    ),
                    onClick = { onSelect(language.id) },
                )
            }
            if (options.isEmpty()) BasicText("Add a target language first.", style = tokens.typography.subhead)
        }
    }
}

@Composable
private fun TranslationLanguageRow(
    language: TranslationLanguage,
    swipe: TranslationSwipeState,
    busy: Boolean,
    onIntent: (TranslationIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    val active = when (swipe) {
        is TranslationSwipeState.Dragging -> swipe.languageId == language.id
        is TranslationSwipeState.Open -> swipe.languageId == language.id
        TranslationSwipeState.Idle -> false
    }
    val deleteActionOpen = swipe is TranslationSwipeState.Open && swipe.languageId == language.id
    val offset = when (swipe) {
        is TranslationSwipeState.Dragging -> if (swipe.languageId == language.id) swipe.offsetPx else 0f
        is TranslationSwipeState.Open -> if (swipe.languageId == language.id) -TRANSLATION_SWIPE_DELETE_THRESHOLD_PX else 0f
        TranslationSwipeState.Idle -> 0f
    }
    val animatedOffset = animateFloatAsState(offset, tween(if (active) tokens.motion.controlMillis else 0), label = "translation-swipe-${language.id}").value
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .background(tokens.colors.error, RoundedCornerShape(12.dp)),
    ) {
        OpenLessSemanticButton(
            label = "Delete",
            state = OpenLessComponentState(
                enabled = deleteActionOpen && !busy,
                busy = busy,
                contentDescription = "Delete ${language.name}",
            ),
            modifier = Modifier.align(Alignment.CenterEnd).testTag(TranslationSemantics.delete(language.id)),
            onClick = { onIntent(TranslationIntent.DeleteLanguage(language.id)) },
        )
        OpenLessGlassSurface(
            modifier = Modifier
                .fillMaxWidth()
                .graphicsLayer { translationX = animatedOffset }
                .pointerInput(language.id) {
                    detectHorizontalDragGestures(
                        onDragStart = { onIntent(TranslationIntent.StartSwipe(language.id)) },
                        onDragCancel = { onIntent(TranslationIntent.CancelSwipe(language.id)) },
                        onDragEnd = { onIntent(TranslationIntent.CommitSwipe(language.id)) },
                        onHorizontalDrag = { _, dragAmount ->
                            onIntent(TranslationIntent.UpdateSwipe(language.id, dragAmount))
                        },
                    )
                }
                .testTag(TranslationSemantics.language(language.id))
                .semantics {
                    contentDescription = "${language.name} ${language.nativeName}".trim()
                    stateDescription = if (active) "Delete actions revealed" else "Target language"
                }
                .padding(tokens.spacing.card),
            contentDescription = language.name,
        ) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Column {
                    BasicText(language.name, style = tokens.typography.headline)
                    if (language.nativeName.isNotBlank()) BasicText(language.nativeName, style = tokens.typography.subhead)
                }
                BasicText("↔", style = tokens.typography.headline)
            }
        }
    }
}

@Composable
private fun TranslationEmpty(onAdd: () -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(TranslationSemantics.EMPTY),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        BasicText("Add a target language to start translating.", style = tokens.typography.body)
        OpenLessSemanticButton(
            label = "Add target language",
            state = OpenLessComponentState(contentDescription = "Add target language"),
            modifier = Modifier.testTag(TranslationSemantics.ADD),
            onClick = onAdd,
        )
    }
}
