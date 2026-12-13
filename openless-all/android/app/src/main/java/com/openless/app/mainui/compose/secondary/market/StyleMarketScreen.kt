package com.openless.app.mainui.compose.secondary.market

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.awaitPointerEvent
import androidx.compose.ui.input.pointer.awaitPointerEventScope
import androidx.compose.ui.input.pointer.consume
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

object StyleMarketSemantics {
    const val ROOT = "openless.market.secondary"
    const val TITLE = "$ROOT.title"
    const val LIST = "$ROOT.list"
    const val SEARCH = "$ROOT.search"
    const val REFRESH = "$ROOT.refresh"
    const val EMPTY = "$ROOT.empty"
    const val ERROR = "$ROOT.error"
    const val DETAIL = "$ROOT.detail"
    const val DETAIL_CLOSE = "$DETAIL.close"
    const val DETAIL_INSTALL = "$DETAIL.install"
    const val DETAIL_MODAL_BARRIER = "$DETAIL.modal_barrier"
    const val DETAIL_MODAL_BARRIER_Z_INDEX = 3f
    fun card(id: String): String = "$ROOT.card.$id"
    fun install(id: String): String = "$ROOT.card.$id.install"
}

@Composable
fun StyleMarketScreen(
    state: StyleMarketState,
    onIntent: (StyleMarketIntent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val tokens = OpenLessTheme.tokens
    val motionMillis = tokens.motion.screenMillis
    val visibleItems = state.visibleItems
    Box(
        modifier = modifier
            .fillMaxSize()
            .background(tokens.colors.canvas)
            .testTag(StyleMarketSemantics.ROOT),
    ) {
        Column(
            modifier = Modifier.fillMaxSize().padding(horizontal = tokens.spacing.page),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(top = tokens.spacing.page),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BasicText(
                    "Style market",
                    modifier = Modifier.testTag(StyleMarketSemantics.TITLE).semantics { heading() },
                    style = tokens.typography.largeTitle,
                )
                OpenLessSemanticButton(
                    label = "Refresh",
                    state = OpenLessComponentState(contentDescription = "Refresh style market"),
                    modifier = Modifier.testTag(StyleMarketSemantics.REFRESH),
                    onClick = { onIntent(StyleMarketIntent.Refresh) },
                )
            }
            when (val content = state.content) {
                StyleMarketContent.Loading -> MarketLoading(motionMillis)
                is StyleMarketContent.Error -> MarketError(content.message) {
                    onIntent(StyleMarketIntent.Retry)
                }
                is StyleMarketContent.Empty -> MarketEmpty()
                is StyleMarketContent.Ready -> {
                    LazyColumn(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth()
                            .testTag(StyleMarketSemantics.LIST),
                        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
                        contentPadding = PaddingValues(bottom = (StyleMarketRouteContract.SEARCH_CLEARANCE_DP + 24).dp),
                    ) {
                        items(visibleItems, key = { it.id }) { item ->
                            StyleMarketCard(
                                item = item,
                                busy = state.pendingInstallStyleId == item.id,
                                onOpen = { onIntent(StyleMarketIntent.OpenDetail(item.id)) },
                                onInstall = { onIntent(StyleMarketIntent.Install(item.id)) },
                            )
                        }
                        if (visibleItems.isEmpty()) item { MarketFilteredEmpty() }
                    }
                }
            }
            Spacer(Modifier.height(StyleMarketRouteContract.SEARCH_CLEARANCE_DP.dp))
        }
        OpenLessGlassSurface(
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .padding(horizontal = tokens.spacing.page, vertical = 12.dp)
                .zIndex(2f)
                .testTag(StyleMarketSemantics.SEARCH),
            contentDescription = "Style market search",
        ) {
            OpenLessSearchField(
                query = state.query,
                onQueryChange = { onIntent(StyleMarketIntent.SearchChanged(it)) },
                placeholder = "Search style market…",
                contentDescription = "Search style market",
            )
        }
        if (state.detailItem != null) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(tokens.colors.canvas.copy(alpha = 0.32f))
                    .zIndex(StyleMarketSemantics.DETAIL_MODAL_BARRIER_Z_INDEX)
                    .testTag(StyleMarketSemantics.DETAIL_MODAL_BARRIER)
                    .pointerInput(Unit) {
                        awaitPointerEventScope {
                            while (true) {
                                val event = awaitPointerEvent()
                                event.changes.forEach { change -> change.consume() }
                            }
                        }
                    },
            )
        }
        AnimatedVisibility(
            visible = state.detailItem != null,
            enter = fadeIn(tween(motionMillis)),
            exit = fadeOut(tween(motionMillis)),
            modifier = Modifier.align(Alignment.Center).zIndex(4f),
        ) {
            state.detailItem?.let { item ->
                StyleMarketDetail(
                    item = item,
                    busy = state.pendingInstallStyleId == item.id,
                    onClose = { onIntent(StyleMarketIntent.CloseDetail) },
                    onInstall = { onIntent(StyleMarketIntent.Install(item.id)) },
                )
            }
        }
    }
}

@Composable
private fun StyleMarketCard(
    item: StyleMarketItem,
    busy: Boolean,
    onOpen: () -> Unit,
    onInstall: () -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    OpenLessGlassSurface(
        modifier = Modifier
            .fillMaxWidth()
            .testTag(StyleMarketSemantics.card(item.id))
            .semantics {
                contentDescription = "${item.name}, ${item.description}"
                stateDescription = if (item.installed) "Installed" else "Not installed"
            }
            .padding(tokens.spacing.card),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(tokens.spacing.card),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                BasicText(item.name, style = tokens.typography.headline)
                BasicText(item.description, style = tokens.typography.subhead)
                BasicText("${item.downloads} downloads", style = tokens.typography.caption)
            }
            OpenLessSemanticButton(
                label = "Details",
                state = OpenLessComponentState(contentDescription = "Open ${item.name} details"),
                onClick = onOpen,
            )
            OpenLessSemanticButton(
                label = if (item.installed) "Installed" else "Install",
                state = OpenLessComponentState(
                    enabled = !item.installed,
                    busy = busy,
                    contentDescription = if (item.installed) "${item.name} installed" else "Install ${item.name}",
                ),
                modifier = Modifier.testTag(StyleMarketSemantics.install(item.id)),
                onClick = onInstall,
            )
        }
    }
}

@Composable
private fun StyleMarketDetail(
    item: StyleMarketItem,
    busy: Boolean,
    onClose: () -> Unit,
    onInstall: () -> Unit,
) {
    val tokens = OpenLessTheme.tokens
    OpenLessGlassSurface(
        modifier = Modifier
            .fillMaxWidth()
            .padding(tokens.spacing.page)
            .testTag(StyleMarketSemantics.DETAIL),
        contentDescription = "${item.name} details",
    ) {
        Column(
            modifier = Modifier.padding(tokens.spacing.card),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                BasicText(item.name, style = tokens.typography.title)
                OpenLessSemanticButton(
                    label = "Close",
                    state = OpenLessComponentState(contentDescription = "Close style details"),
                    modifier = Modifier.testTag(StyleMarketSemantics.DETAIL_CLOSE),
                    onClick = onClose,
                )
            }
            BasicText(item.description, style = tokens.typography.body)
            OpenLessSemanticButton(
                label = if (item.installed) "Installed" else "Install",
                state = OpenLessComponentState(
                    enabled = !item.installed,
                    busy = busy,
                    contentDescription = "Install ${item.name}",
                ),
                modifier = Modifier.testTag(StyleMarketSemantics.DETAIL_INSTALL),
                onClick = onInstall,
            )
        }
    }
}

@Composable
private fun MarketLoading(motionMillis: Int) {
    val tokens = OpenLessTheme.tokens
    val alpha = animateFloatAsState(1f, tween(motionMillis), label = "market-loading").value
    BasicText(
        "Loading styles…",
        modifier = Modifier
            .graphicsLayer { this.alpha = alpha }
            .testTag(StyleMarketSemantics.LIST)
            .semantics { contentDescription = "Loading style market" },
        style = tokens.typography.body,
    )
}

@Composable
private fun MarketEmpty() {
    val tokens = OpenLessTheme.tokens
    BasicText(
        "No styles available. Try again later.",
        modifier = Modifier.fillMaxWidth().testTag(StyleMarketSemantics.EMPTY),
        style = tokens.typography.body,
    )
}

@Composable
private fun MarketFilteredEmpty() {
    val tokens = OpenLessTheme.tokens
    BasicText("No styles match this search.", style = tokens.typography.body)
}

@Composable
private fun MarketError(message: String, onRetry: () -> Unit) {
    val tokens = OpenLessTheme.tokens
    Column(
        modifier = Modifier.fillMaxWidth().testTag(StyleMarketSemantics.ERROR),
        verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
    ) {
        BasicText(message.ifBlank { "Style market unavailable." }, style = tokens.typography.body)
        OpenLessSemanticButton(
            label = "Retry",
            state = OpenLessComponentState(contentDescription = "Retry loading style market"),
            onClick = onRetry,
        )
    }
}
