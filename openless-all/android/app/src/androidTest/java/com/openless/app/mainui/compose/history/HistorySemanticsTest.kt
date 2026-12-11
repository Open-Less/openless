package com.openless.app.mainui.compose.history

import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertDoesNotExist
import androidx.compose.ui.test.assertExists
import androidx.compose.ui.test.assertHasClickAction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import com.openless.app.mainui.compose.foundation.OpenLessTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test

class HistorySemanticsTest {
    @get:Rule
    val composeTestRule = createComposeRule()

    private val record = HistoryRecordUi(
        id = "record-1",
        createdAt = "2026-12-11T00:00:00Z",
        raw = "Original text",
        finalText = "Final text",
        hasAudio = null,
    )

    @Test
    fun loadedHistoryExposesStableRootRecordIdAudioTagAndTypedSelection() {
        val intents = mutableListOf<HistoryIntent>()
        composeTestRule.setContent {
            OpenLessTheme {
                HistoryScreen(
                    state = HistoryUiState(
                        listPhase = HistoryListPhase.Ready,
                        items = listOf(record),
                        total = 1,
                        loaded = 1,
                        nextOffset = 1,
                    ),
                    onIntent = intents::add,
                )
            }
        }

        onNodeWithTag(HistorySemantics.ROOT).assertExists()
        onNodeWithTag(HistorySemantics.record("record-1"))
            .assertExists()
            .assertHasClickAction()
            .assertIsEnabled()
            .performClick()
        onNodeWithTag(HistorySemantics.recordAudioStatus("record-1"), useUnmergedTree = true)
            .assertExists()
            .assertContentDescriptionEquals("Audio status unknown")
        assertEquals(listOf(HistoryIntent.SelectRecord("record-1")), intents)
    }

    @Test
    fun detailExposesFullTextAudioActionsCopyAndCloseBackSemantics() {
        val intents = mutableListOf<HistoryIntent>()
        composeTestRule.setContent {
            OpenLessTheme {
                HistoryScreen(
                    state = HistoryUiState(
                        listPhase = HistoryListPhase.Ready,
                        items = listOf(record),
                        total = 1,
                        loaded = 1,
                        nextOffset = 1,
                        selectedDetailId = record.id,
                        detail = HistoryDetailPhase.Ready(
                            HistoryDetailUi(
                                id = record.id,
                                createdAt = record.createdAt,
                                raw = record.raw,
                                finalText = record.finalText,
                                hasAudio = record.hasAudio,
                            ),
                        ),
                    ),
                    onIntent = intents::add,
                )
            }
        }

        onNodeWithTag(HistorySemantics.DETAIL).assertExists()
        onNodeWithTag(HistorySemantics.DETAIL_RESULT).assertExists()
        onNodeWithTag(HistorySemantics.DETAIL_ORIGINAL).assertExists()
        onNodeWithTag(HistorySemantics.DETAIL_AUDIO_STATUS)
            .assertExists()
            .assertContentDescriptionEquals("Audio status unknown")
        onNodeWithTag(HistorySemantics.DETAIL_AUDIO_PLAYBACK).assertIsNotEnabled()
        onNodeWithTag(HistorySemantics.DETAIL_AUDIO_EXPORT).assertIsNotEnabled()
        onNodeWithTag(HistorySemantics.DETAIL_AUDIO_REPROCESS).assertIsNotEnabled()
        onNodeWithTag(HistorySemantics.DETAIL_COPY)
            .assertIsEnabled()
            .performClick()
        onNodeWithTag(HistorySemantics.DETAIL_BACK).performClick()
        onNodeWithTag(HistorySemantics.DETAIL_CLOSE).performClick()

        assertEquals(
            listOf(HistoryIntent.CopyDetail, HistoryIntent.Back, HistoryIntent.CloseDetail),
            intents,
        )
    }

    @Test
    fun detailSheetKeepsTheListMountedAndScrimDismissesIt() {
        val intents = mutableListOf<HistoryIntent>()
        composeTestRule.setContent {
            OpenLessTheme {
                HistoryScreen(
                    state = HistoryUiState(
                        listPhase = HistoryListPhase.Ready,
                        items = listOf(record),
                        total = 1,
                        loaded = 1,
                        nextOffset = 1,
                        selectedDetailId = record.id,
                        detail = HistoryDetailPhase.Loading(record.id),
                    ),
                    onIntent = intents::add,
                )
            }
        }

        onNodeWithTag(HistorySemantics.DETAIL_SHEET).assertExists()
        // Still composed so its page state survives, but no longer exposed to
        // accessibility: the merged tree must not contain activatable background rows.
        onNodeWithTag(HistorySemantics.record(record.id), useUnmergedTree = true).assertExists()
        onNodeWithTag(HistorySemantics.record(record.id), useUnmergedTree = true).assertIsNotEnabled()
        onNodeWithTag(HistorySemantics.DETAIL_SCRIM)
            .assertHasClickAction()
            .performClick()
        assertEquals(listOf(HistoryIntent.CloseDetail), intents)
    }

    @Test
    fun openDetailSheetDisablesBackgroundLoadMore() {
        composeTestRule.setContent {
            OpenLessTheme {
                HistoryScreen(
                    state = HistoryUiState(
                        listPhase = HistoryListPhase.Ready,
                        items = listOf(record),
                        total = 3,
                        loaded = 1,
                        nextOffset = 1,
                        hasMore = true,
                        selectedDetailId = record.id,
                        detail = HistoryDetailPhase.Loading(record.id),
                    ),
                    onIntent = {},
                )
            }
        }
        onNodeWithTag(HistorySemantics.LOAD_MORE, useUnmergedTree = true)
            .assertExists()
            .assertIsNotEnabled()
    }

    @Test
    fun nonRetryableErrorHidesTheRetryAction() {
        composeTestRule.setContent {
            OpenLessTheme {
                HistoryScreen(
                    state = HistoryUiState(
                        listPhase = HistoryListPhase.Error(
                            0,
                            "History retained page bound exceeded",
                            retryable = false,
                        ),
                        items = listOf(record),
                        total = 3,
                        loaded = 1,
                        nextOffset = 1,
                    ),
                    onIntent = {},
                )
            }
        }
        onNodeWithTag(HistorySemantics.RETRY).assertDoesNotExist()
    }

    @Test
    fun emptyResultKeepsCopyTagButDisablesItAndErrorsExposeRetryTag() {
        val empty = HistoryRecordUi("empty", "now", "", "", false)
        composeTestRule.setContent {
            OpenLessTheme {
                HistoryScreen(
                    state = HistoryUiState(
                        listPhase = HistoryListPhase.Error(0, "read failed"),
                        items = emptyList(),
                    ),
                    onIntent = {},
                )
            }
        }
        onNodeWithTag(HistorySemantics.RETRY).assertExists().assertIsEnabled()

        composeTestRule.setContent {
            OpenLessTheme {
                HistoryScreen(
                    state = HistoryUiState(
                        listPhase = HistoryListPhase.Ready,
                        items = listOf(empty),
                        total = 1,
                        loaded = 1,
                        nextOffset = 1,
                        selectedDetailId = empty.id,
                        detail = HistoryDetailPhase.Ready(
                            HistoryDetailUi(empty.id, empty.createdAt, empty.raw, empty.finalText, empty.hasAudio),
                        ),
                    ),
                    onIntent = {},
                )
            }
        }
        onNodeWithTag(HistorySemantics.DETAIL_COPY).assertIsNotEnabled()
    }

    @Test
    fun readyPageWithMoreRowsExposesLoadMoreTag() {
        composeTestRule.setContent {
            OpenLessTheme {
                HistoryScreen(
                    state = HistoryUiState(
                        listPhase = HistoryListPhase.Ready,
                        items = listOf(record),
                        total = 3,
                        loaded = 1,
                        nextOffset = 1,
                        hasMore = true,
                    ),
                    onIntent = {},
                )
            }
        }
        onNodeWithTag(HistorySemantics.LOAD_MORE).assertExists().assertIsEnabled()
    }
}
