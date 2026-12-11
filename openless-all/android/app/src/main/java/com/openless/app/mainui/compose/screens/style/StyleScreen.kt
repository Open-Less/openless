package com.openless.app.mainui.compose.screens.style

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.foundation.OpenLessComponentState
import com.openless.app.mainui.compose.foundation.OpenLessSemanticAction
import com.openless.app.mainui.compose.foundation.OpenLessTheme

object StyleSemantics {
    const val ROOT = "style.screen"
    const val LIST = "style.list"
    const val LOADING = "style.loading"
    const val EMPTY = "style.empty"
    const val ERROR = "style.error"
    const val UNAVAILABLE = "style.unavailable"

    fun route(route: StyleRoute): String = "style.route.${route.name.lowercase()}"
    fun item(index: Int): String = "style.item.$index"
}

@Composable
fun StyleScreen(
    state: StyleUiState,
    onIntent: (StyleIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(tokens.spacing.page)
            .testTag(StyleSemantics.ROOT),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.section),
    ) {
        BasicText(
            text = state.route.title,
            modifier = Modifier.semantics { heading() },
            style = tokens.typography.heading,
        )
        StyleRoutePicker(state.route, onIntent)
        val renderableContent = if (state.route == StyleRoute.MY_STYLES) {
            state.content
        } else {
            StyleContentState.Unavailable(state.route.unavailableReason())
        }
        StyleContent(renderableContent, onIntent)
    }
}

@Composable
private fun StyleRoutePicker(route: StyleRoute, onIntent: (StyleIntent) -> Unit) {
    val tokens = OpenLessTheme.tokens
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        StyleRoute.values().forEach { option ->
            OpenLessSemanticAction(
                label = option.title,
                state = OpenLessComponentState(
                    selected = route == option,
                    contentDescription = "Style route: ${option.title}",
                ),
                onClick = { onIntent(StyleIntent.SelectRoute(option)) },
                modifier = Modifier.testTag(StyleSemantics.route(option)),
            )
        }
    }
}

@Composable
private fun StyleContent(
    content: StyleContentState,
    onIntent: (StyleIntent) -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    when (content) {
        StyleContentState.Loading -> BasicText(
            text = "Loading styles…",
            modifier = Modifier.testTag(StyleSemantics.LOADING),
            style = tokens.typography.secondary,
        )
        is StyleContentState.Empty -> BasicText(
            text = if (content.total == 0) "No styles yet." else "No styles are visible in this page.",
            modifier = Modifier.testTag(StyleSemantics.EMPTY),
            style = tokens.typography.secondary,
        )
        is StyleContentState.Error -> Column(
            modifier = Modifier.testTag(StyleSemantics.ERROR),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
        ) {
            BasicText(text = "Could not load styles: ${content.message}", style = tokens.typography.secondary)
            OpenLessSemanticAction(
                label = "Retry",
                state = OpenLessComponentState(contentDescription = "Retry loading styles"),
                onClick = { onIntent(StyleIntent.Retry) },
            )
        }
        is StyleContentState.Unavailable -> BasicText(
            text = "Unavailable: ${content.reason}",
            modifier = Modifier.testTag(StyleSemantics.UNAVAILABLE),
            style = tokens.typography.secondary,
        )
        is StyleContentState.Ready -> StyleList(content.page)
    }
}

@Composable
private fun StyleList(page: StylePage) {
    val tokens = OpenLessTheme.tokens
    Column(verticalArrangement = Arrangement.spacedBy(tokens.spacing.control)) {
        BasicText(
            text = "Showing ${page.items.size} of ${page.total} styles.",
            style = tokens.typography.secondary,
        )
        LazyColumn(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 360.dp)
                .testTag(StyleSemantics.LIST),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
        ) {
            itemsIndexed(page.items) { index, item ->
                StyleCard(item, Modifier.testTag(StyleSemantics.item(index)))
            }
        }
        if (page.hasMore) {
            Spacer(Modifier.heightIn(min = 1.dp))
            BasicText(
                text = "More styles are not connected; showing the first $MAX_VISIBLE_STYLE_ITEMS items.",
                style = tokens.typography.secondary,
            )
        }
    }
}

@Composable
private fun StyleCard(item: StyleItem, modifier: Modifier = Modifier) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(tokens.colors.surface, tokens.shapes.card)
            .border(1.dp, tokens.colors.outline, tokens.shapes.card)
            .padding(tokens.spacing.card),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.control),
    ) {
        BasicText(text = item.name, style = tokens.typography.body)
        if (item.description.isNotBlank()) {
            BasicText(text = item.description, style = tokens.typography.secondary)
        }
        BasicText(
            text = if (item.enabled) "Enabled" else "Disabled",
            style = tokens.typography.secondary,
        )
    }
}
