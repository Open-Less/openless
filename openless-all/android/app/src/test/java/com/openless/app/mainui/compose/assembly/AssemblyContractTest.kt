package com.openless.app.mainui.compose.assembly

import com.openless.app.mainui.compose.secondary.market.*
import com.openless.app.mainui.compose.secondary.settings.*
import com.openless.app.mainui.compose.secondary.vocabulary.*
import java.nio.file.Files
import java.nio.file.Path
import org.junit.Assert.*
import org.junit.Test

class AssemblyContractTest {
    @Test fun marketDenialsSettleTheMatchingRequest() {
        val first = marketStep(StyleMarketState(query = "q"), StyleMarketIntent.Refresh)
        val retry = marketStep(first, StyleMarketIntent.Retry)
        assertTrue(retry.content is StyleMarketContent.Error)
        assertEquals(2L, retry.requestGeneration)
        assertEquals("q", retry.query)
        val item = StyleMarketItem("fixture", "Fixture", "", 0)
        val ready = retry.copy(content = StyleMarketContent.Ready(StyleMarketPage(1, listOf(item))))
        val detail = marketStep(ready, StyleMarketIntent.OpenDetail(item.id))
        val settled = marketStep(detail, StyleMarketIntent.Install(item.id))
        assertNull(settled.pendingInstallStyleId)
        assertEquals(detail.installGeneration + 1, settled.installGeneration)
        assertEquals(item, settled.detailItem)
        assertNull(marketStep(settled, StyleMarketIntent.CloseDetail).detailItem)
    }

    @Test fun previewDoesNotBecomeSavedAndRestoredEditorIsEmpty() {
        val session = SettingsSession(0, 0, SettingsSurface.Sections)
        fun send(intent: SettingsSecondaryIntent) = session.dispatch(intent) { fail("Unexpected permission request") }
        send(SettingsSecondaryIntent.SetKeyboardHeight(DictusSnapLevel.HIGH))
        assertEquals(DictusSnapLevel.HIGH, session.state.keyboard.height)
        assertNull(session.state.toast)
        send(SettingsSecondaryIntent.ResetKeyboard)
        assertEquals(KeyboardSettingsState.DEFAULT, session.state.keyboard)
        send(SettingsSecondaryIntent.CheckVoiceModel)
        assertFalse(session.state.voice.model.checking)
        assertNull(session.state.toast)
        val restored = SettingsSession(3, 4, SettingsSurface.Picker)
        restored.dispatch(SettingsSecondaryIntent.CancelProviderPicker) { fail() }
        val editor = restored.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration
        assertNull(editor.draft.apiKey)
        assertFalse(restored.state.saving)
        assertEquals(4L, restored.state.nextCredentialValidationRequestId)
        restored.dispatch(SettingsSecondaryIntent.CloseOverlay) { fail() }
        assertFalse(restored.state.isOverlayOpen)
    }

    @Test fun dictionaryEntryAndCancellationAreRealReducerTransitions() {
        val list = VocabularySecondaryState.open(listOf(VocabularyWord("1", "fixture")), 1)
        assertEquals(VocabularyPanel.Add, list.enter(WordEntry.Add).panel)
        val menu = list.enter(WordEntry.Menu)
        val selecting = menu.reduce(menu.input(VocabularyAction.Select)).state
        assertTrue(selecting.selecting)
        assertFalse(selecting.reduce(selecting.input(VocabularyAction.Cancel)).state.selecting)
    }

    @Test fun productionEdgesAndCredentialRejectionStayConnected() {
        val root = generateSequence(Path.of(System.getProperty("user.dir")).toAbsolutePath()) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .first { Files.isDirectory(it) }
        fun source(path: String) = Files.readString(root.resolve("$path.kt"))
        val shell = source("host/ComposeMochiShell")
        listOf("OverviewShortcuts(openSettings)", "HistoryFrame(", "HistorySecondaryScreen(",
            "VocabularyRouteIntent.Add -> openWords", "VocabularyRouteIntent.Menu -> openWords",
            "VocabularyPage(state", "SettingsLinks(openSettings)", "SecondarySettings(section)",
            "FabPortal(", "FabRoute.MARKET -> MarketPage()", "FabRoute.TRANSLATION -> TranslationPage()")
            .forEach { assertTrue(it, shell.contains(it)) }
        val settings = source("assembly/SecondarySettings")
        assertTrue(settings.contains("SettingsSecondaryScreen("))
        assertTrue(settings.contains("SettingsSecondaryIntent.CredentialValidationCompleted("))
        assertTrue(settings.contains("request.requestId, request.draft"))
        assertTrue(settings.contains("SettingsSecondaryCredentialOutcome.Rejected("))
        assertFalse(settings.contains("request.credential"))
        assertTrue(settings.contains("copy(toast = null)"))
        assertTrue(settings.indexOf("session.state.overlay is") < settings.indexOf("session.state.isOverlayOpen"))
        assertTrue(source("assembly/VocabularyPage").contains("VocabularyEvent.Reply(pending, result)"))
        assertTrue(source("assembly/AssemblyFrame").contains("callback.remove()"))
        assertNull(day("2025-02-29"))
        assertNotNull(day("2024-02-29"))
    }
}
