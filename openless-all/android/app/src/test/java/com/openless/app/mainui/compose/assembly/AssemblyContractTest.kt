package com.openless.app.mainui.compose.assembly

import androidx.compose.runtime.saveable.SaverScope
import androidx.compose.ui.focus.FocusProperties
import androidx.compose.ui.focus.FocusRequester
import com.openless.app.mainui.compose.navigation.FabRoute
import com.openless.app.mainui.compose.secondary.market.*
import com.openless.app.mainui.compose.secondary.settings.*
import com.openless.app.mainui.compose.secondary.vocabulary.*
import com.openless.app.mainui.compose.routes.vocab.VocabularyFilter
import com.openless.app.mainui.screens.NativeVocabulary
import java.nio.file.Files
import java.nio.file.Path
import kotlinx.coroutines.CancellationException
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class AssemblyContractTest {
    @Test fun fabTraversalCyclesThroughEveryRouteAndCloseInBothDirections() {
        val targets = List(FabRoute.entries.size + 1) { FocusRequester() }
        targets.indices.forEach { index ->
            val order = object : FocusProperties {
                override var canFocus = false
                override var previous = FocusRequester.Default
                override var next = FocusRequester.Default
                override var up = FocusRequester.Default
                override var down = FocusRequester.Default
                override var left = FocusRequester.Default
                override var right = FocusRequester.Default
            }
            order.fabTraversal(targets, index)
            assertTrue(order.canFocus)
            val backward = targets[(index + targets.size - 1) % targets.size]
            val forward = targets[(index + 1) % targets.size]
            listOf(order.previous, order.up, order.left).forEach { assertSame(backward, it) }
            listOf(order.next, order.down, order.right).forEach { assertSame(forward, it) }
        }
    }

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

    private fun VocabularySecondaryState.actOn(action: VocabularyAction) = reduce(input(action)).state

    private fun VocabularyWriteNotice.recreate(): VocabularyWriteNotice {
        val scope = object : SaverScope {
            override fun canBeSaved(value: Any) = value is Boolean
        }
        val saved: Boolean = with(VocabularyWriteNotice.saver) { checkNotNull(scope.save(this@recreate)) }
        return checkNotNull(VocabularyWriteNotice.saver.restore(saved))
    }

    private fun pendingBatch() = VocabularySecondaryState.open(
        listOf(VocabularyWord("1", "first"), VocabularyWord("2", "second")), 2,
    ).enter(WordEntry.Selection).actOn(VocabularyAction.SelectAll)
        .actOn(VocabularyAction.Delete).actOn(VocabularyAction.Confirm)

    @Test fun partialBatchRestoresOnlyWarningWhetherSavedBeforeOrAfterStop() {
        val notice = VocabularyWriteNotice()
        assertFalse(notice.recreate().interrupted) // Initial read.
        val request = pendingBatch().pending as VocabularyEffect.Delete
        assertEquals(2, request.ids.size)
        notice.begin(request)
        val beforeStop = notice.recreate()
        assertFalse(notice.interrupted) // Saving must not disturb the live batch.
        notice.stop()
        val afterStop = notice.recreate()
        val refreshed = VocabularySecondaryState.open(listOf(VocabularyWord("2", "second")), 1)
        assertNull(refreshed.pending)
        for (restored in listOf(beforeStop, afterStop)) {
            assertTrue(restored.interrupted)
            restored.stop() // No successful read yet.
            assertTrue(restored.recreate().interrupted)
            restored.settle(refreshed)
            assertFalse(restored.recreate().interrupted)
        }
    }

    @Test fun onlyUnknownBatchOutcomeRetainsWarningAfterReply() {
        val pending = pendingBatch()
        val request = pending.pending as VocabularyEffect.Delete
        for (result in listOf(VocabularyResult.Applied, VocabularyResult.RejectedBeforeDispatch, VocabularyResult.Unknown)) {
            val notice = VocabularyWriteNotice()
            notice.begin(request)
            val settled = pending.reduce(VocabularyEvent.Reply(request, result)).state
            assertNull(settled.pending)
            notice.settle(settled)
            assertEquals(result == VocabularyResult.Unknown, notice.recreate().interrupted)
            notice.stop()
            assertEquals(result == VocabularyResult.Unknown, notice.recreate().interrupted)
        }
    }

    @Test fun confirmedBatchConsumesBackUntilSettledAndStaleRepliesCannotCompleteAnotherBatch() {
        val rows = listOf(VocabularyWord("1", "first"), VocabularyWord("2", "second"))
        val confirm = VocabularySecondaryState.open(rows, 2).enter(WordEntry.Selection)
            .actOn(VocabularyAction.SelectAll).actOn(VocabularyAction.Delete)
        var exits = 0
        fun back(state: VocabularySecondaryState) = vocabularyBack(state) { exits++ }
        assertNull(back(confirm))
        assertTrue(confirm.actOn(VocabularyAction.Cancel).selecting)
        val pending = confirm.actOn(VocabularyAction.Confirm)
        val request = pending.pending as VocabularyEffect.Delete
        assertEquals(setOf("1", "2"), request.ids)
        repeat(3) { checkNotNull(back(pending)).invoke() }
        assertEquals(0, exits)
        assertSame(pending, pending.actOn(VocabularyAction.Cancel))
        assertNull(pending.reduce(pending.input(VocabularyAction.Confirm)).effect)
        val partial = pending.reduce(VocabularyEvent.Reply(request, VocabularyResult.Unknown)).state
        assertTrue(partial.uncertain)
        assertNull(partial.pending)
        checkNotNull(back(partial)).invoke()
        assertEquals(1, exits)
        val reloaded = VocabularySecondaryState.open(rows.drop(1), 1).enter(WordEntry.Selection)
        assertNull(reloaded.pending)
        val late = VocabularyEvent.Reply(request, VocabularyResult.Applied)
        assertSame(reloaded, reloaded.reduce(late).state)
        val next = reloaded.actOn(VocabularyAction.SelectAll).actOn(VocabularyAction.Delete)
            .actOn(VocabularyAction.Confirm)
        assertSame(next, next.reduce(late).state)
        val completed = pending.reduce(late).state
        assertTrue(completed.words.isEmpty())
        checkNotNull(back(completed)).invoke()
        assertEquals(2, exits)
    }

    @Test fun vocabularyEdgeAndDispatcherShareTheGuardedPageExit() {
        var page: VocabularySecondaryState? = null
        var exits = 0
        fun binding() = VocabularyPageBack(page, { page }) { exits++ }
        fun assertExit(state: VocabularySecondaryState?) {
            page = state
            val back = binding()
            assertTrue(back.popsPage)
            val before = exits
            checkNotNull(back.onBack).invoke()
            assertEquals(before + 1, exits)
        }

        assertExit(null) // Both loading and a failed dictionary read leave page null.
        val idle = VocabularySecondaryState.open(listOf(VocabularyWord("1", "first")), 1)
        assertExit(idle)
        val armed = checkNotNull(binding().onBack)
        val menu = idle.enter(WordEntry.Menu)
        val selecting = menu.actOn(VocabularyAction.Select)
        val confirm = selecting.actOn(VocabularyAction.SelectAll).actOn(VocabularyAction.Delete)
        for (layer in listOf(menu, idle.enter(WordEntry.Add), selecting, confirm)) {
            page = layer
            val back = binding()
            assertFalse(back.popsPage)
            assertNull(back.onBack)
            armed() // Even before the shell has observed the new target.
        }
        val pending = confirm.actOn(VocabularyAction.Confirm)
        val request = checkNotNull(pending.pending)
        for (writing in listOf(pending, idle.actOn(VocabularyAction.ToggleEnabled("1", false)))) {
            page = writing
            val back = binding()
            assertFalse(back.popsPage)
            checkNotNull(back.onBack).invoke()
            armed()
        }
        page = selecting.actOn(VocabularyAction.Cancel)
        armed() // Returning to an idle gallery must not revive the old gesture.
        assertEquals(2, exits)
        assertExit(page)
        val unknown = pending.reduce(VocabularyEvent.Reply(request, VocabularyResult.Unknown)).state
        assertTrue(unknown.uncertain && unknown.panel == VocabularyPanel.DeleteSelected)
        assertExit(unknown)
        val applied = pending.reduce(VocabularyEvent.Reply(request, VocabularyResult.Applied)).state
        assertExit(applied)
        assertExit(applied.reduce(VocabularyEvent.Settled(checkNotNull(applied.removal))).state)
    }

    @Test fun onlyRejectedDictionaryValuesSuppressReload() {
        fun row(id: String) = JSONObject().put("id", id).put("phrase", "fixture").put("enabled", true)
        fun rejected(value: Any) {
            val error = assertThrows(DictionaryRejected::class.java) { decodeDictionary(value, VocabularyFilter.ALL) }
            assertNull(error.cause)
            assertNull(error.message)
            val failure = dictionaryLoadFailure(error)
            assertFalse(failure.retryable)
            assertTrue(failure.message.contains("Back"))
        }
        val rows = JSONArray()
        repeat(4096) { rows.put(row(it.toString())) }
        assertTrue(decodeDictionary(rows, VocabularyFilter.ALL).atCapacity)
        rejected(rows.put(row("4096")))
        rejected(JSONObject())
        rejected(JSONArray().put("not a row"))
        rejected(JSONArray().put(JSONObject()))
        rejected(JSONArray().put(row("1")).put(row("1")))
        rejected(JSONArray().put(row("x".repeat(257))))
        rejected(JSONArray().put(row("1").put("phrase", "x".repeat(513))))
        rejected(JSONArray().put(row("1").put("note", "x".repeat(4097))))

        assertTrue(dictionaryLoadFailure(java.io.IOException()).retryable)
        assertTrue(dictionaryLoadFailure(IllegalArgumentException()).retryable)
        val cancelled = CancellationException("cancelled")
        assertSame(cancelled, assertThrows(CancellationException::class.java) { dictionaryLoadFailure(cancelled) })
        var closed = false
        checkNotNull(vocabularyBack(null) { closed = true }).invoke()
        assertTrue(closed)
    }

    @Test fun queueBindingFailureAllowsReloadButCannotAcknowledgeWrites() {
        fun delivered(error: Throwable) = vocabularyDelivery(Result.failure<VocabularyResult>(error))
        val missing = delivered(UnsatisfiedLinkError())
        val failure = assertThrows(IllegalStateException::class.java) { missing.getOrThrow() }
        assertTrue(dictionaryLoadFailure(failure).retryable)
        assertEquals(VocabularyResult.Unknown, vocabularyWrite { missing.getOrThrow() })

        val batch = pendingBatch()
        val request = batch.pending as VocabularyEffect.Delete
        assertSame(Unit, vocabularyDelivery(Result.success(Unit)).getOrThrow())
        val partial = vocabularyWrite {
            vocabularyDelivery(Result.success(Unit)).getOrThrow()
            delivered(NoClassDefFoundError()).getOrThrow()
        }
        assertEquals(VocabularyResult.Unknown, partial)
        assertTrue(batch.reduce(VocabularyEvent.Reply(request, partial)).state.uncertain)
        val rejected = DictionaryRejected()
        assertSame(rejected, delivered(rejected).exceptionOrNull())
        val ordinary = java.io.IOException()
        assertSame(ordinary, delivered(ordinary).exceptionOrNull())
        val cancelled = CancellationException("cancelled")
        assertSame(cancelled, assertThrows(CancellationException::class.java) {
            vocabularyWrite { delivered(cancelled).getOrThrow() }
        })
        val fatal = AssertionError()
        assertSame(fatal, assertThrows(AssertionError::class.java) {
            vocabularyWrite { delivered(fatal).getOrThrow() }
        })
        assertThrows(UnsatisfiedLinkError::class.java) { vocabularyWrite { throw UnsatisfiedLinkError() } }
    }

    @Test fun dictionaryAndAddRequireUncoercedFields() {
        val filter = VocabularyFilter.ALL
        fun row() = JSONObject().put("id", "1").put("phrase", "fixture").put("enabled", false)
        fun reject(raw: JSONObject) {
            val error = assertThrows(DictionaryRejected::class.java) { decodeDictionary(JSONArray().put(raw), filter) }
            assertFalse(dictionaryLoadFailure(error).retryable)
            assertEquals(VocabularyResult.Unknown, vocabularyWrite { decodeAddedWord(raw, filter) })
        }
        for (key in listOf("id", "phrase", "enabled")) {
            reject(row().apply { remove(key) })
            reject(row().put(key, JSONObject.NULL))
        }
        reject(row().put("id", 1))
        reject(row().put("phrase", true))
        reject(row().put("enabled", "true"))
        reject(row().put("note", 0))
        reject(row().put("note", JSONArray()))
        reject(row().put("note", "x".repeat(4097)))
        for (raw in listOf(row(), row().put("note", JSONObject.NULL), row().put("note", "manual"))) {
            val word = VocabularyWord("1", "fixture", enabled = false)
            assertEquals(word, decodeDictionary(JSONArray().put(raw), filter).words.single())
            assertEquals(VocabularyResult.Added(word), vocabularyWrite { decodeAddedWord(raw, filter) })
        }
    }

    @Test fun addedRowsUseNativeNoteVisibilityBeforeSelectionAndAfterReload() {
        val manual = NativeVocabulary("1", "first", "manual", true)
        val added = NativeVocabulary("2", "second", "", true)
        for (filter in listOf(VocabularyFilter.MANUAL, VocabularyFilter.AUTOMATIC, VocabularyFilter.ALL)) {
            val initial = VocabularySecondaryState.open(projectWords(listOf(manual), filter), 1)
            val pending = initial.enter(WordEntry.Add).actOn(VocabularyAction.Edit(added.phrase))
                .actOn(VocabularyAction.Submit)
            val word = projectWords(listOf(added), filter).single()
            assertEquals(filter != VocabularyFilter.MANUAL, word.visible)
            val result = pending.reduce(VocabularyEvent.Reply(checkNotNull(pending.pending), VocabularyResult.Added(word))).state
            assertEquals(projectWords(listOf(added, manual), filter), result.words)
            val selection = result.enter(WordEntry.Selection).actOn(VocabularyAction.SelectAll)
            assertEquals(filter != VocabularyFilter.MANUAL, added.id in selection.selected)
            assertEquals(filter != VocabularyFilter.AUTOMATIC, manual.id in selection.selected)
        }
    }

    @Test fun cancelledEditorsRestoreOnlyTheirOriginListsWithoutReplayingBridgePixels() {
        val root = generateSequence(Path.of(System.getProperty("user.dir")).toAbsolutePath()) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .first { Files.isDirectory(it) }
        fun source(path: String) = Files.readString(root.resolve("$path.kt")).replace("\r\n", "\n")
        val shell = source("host/ComposeMochiShell")
        val switch = shell.substringAfter("private fun ComposeMochiShellContent(").substringBefore("private fun PrimaryContent(")
        assertTrue(switch.substringBefore("when {").contains("val wordList = rememberSaveableStateHolder()"))
        val exit = switch.substringAfter("val close = { words = null; refresh() }", "")
        assertTrue(exit.substringAfter("CompositionLocalProvider(LocalPageExit provides close)", "")
            .contains("VocabularyPage(state, entry, refresh, close)"))
        val links = switch.substringAfter("PrimaryBack(state, onIntent)").substringAfter("if (interactive) {").substringBefore("}, wordList)")
        assertTrue(links.contains("openKeyboardSettings(destination)"))
        assertTrue(links.contains("entry == SettingsEntry.Installation && enableKeyboard != null -> enableKeyboard()"))
        assertTrue(links.contains("else -> preferences = entry"))
        assertEquals("Home", SettingsEntry.Keyboard.keyboardDestination?.name)
        for (entry in listOf(SettingsEntry.Schemes, SettingsEntry.Layout, SettingsEntry.Feedback, SettingsEntry.Typing, SettingsEntry.Hardware, SettingsEntry.Computer)) {
            assertEquals(entry.name, entry.keyboardDestination?.name)
            assertTrue(shell.contains("SettingsRowDestination.$entry -> openSettings(SettingsEntry.$entry)"))
        }
        val words = shell.substringAfter("PrimaryRouteId.VOCABULARY -> key(").substringBefore("GlobalDockAndFab(")
        assertTrue(words.contains("val placeholder = state.bridge.vocabularyLoading"))
        assertTrue(words.contains("initialScrollPosition = initial"))
        assertTrue(words.contains("scrollPositionRestoreIntent(state.bridge, position)"))
        val provider = "else wordList.SaveableStateProvider(\"words\")"
        assertTrue(words.contains(provider))
        assertTrue(words.substringAfter("if (placeholder) {").substringBefore(provider).contains("render(ScrollPositionPx(0))"))
        val loaded = words.substringAfter(provider)
        assertTrue(loaded.contains("rememberSaveable(saver = InitialWordScroll)"))
        assertTrue(loaded.contains("scrollPositionForRoute(state.bridge)"))
        assertTrue(loaded.contains("render(initial)"))
        assertTrue(shell.contains("Saver<ScrollPositionPx, Int>(save = { 0 }, restore = { ScrollPositionPx(it) })"))
        val route = source("routes/vocab/VocabularyRoute")
        assertTrue(route.contains("val listState = rememberLazyListState()"))
        assertTrue(route.substringAfter("LazyColumn(").contains("state = listState"))

        val frame = source("assembly/HistoryFrame")
        assertTrue(frame.substringBefore("ChildPage(").contains("val historyList = rememberSaveableStateHolder()"))
        assertTrue(frame.contains("editing -> ({ editing = false })"))
        assertTrue(frame.contains("if (first != start || last != end) historyList.removeState(\"history\")"))
        assertTrue(frame.substringAfter("ShellLevel(open = editing && idle, push = true, source = {").substringAfter("key(start, end) {")
            .contains("historyList.SaveableStateProvider(\"history\") { content(records, send) }"))
        val secondary = switch.substringAfter("ComposeHostFallbackNotice(state, onIntent, Modifier.fillMaxSize()) {", "")
            .substringBefore("return@Box", "")
        assertTrue(secondary.contains("HistoryFrame("))
        assertTrue(secondary.substringAfter("HistoryFrame(").contains("HistorySecondaryScreen("))
        assertFalse(secondary.contains("var words by wordState"))
        assertTrue(source("secondary/history/HistorySecondaryScreen").substringAfter("LazyColumn(").contains("items(visibleRecords"))
    }

    @Test fun onlyTheShellCanCommitAnEdgeReleaseAndListenersLeaveWithTheHost() {
        val root = generateSequence(Path.of(System.getProperty("user.dir")).toAbsolutePath()) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .first { Files.isDirectory(it) }
        fun source(path: String) = Files.readString(root.resolve("$path.kt")).replace("\r\n", "\n")
        val shell = source("host/ComposeMochiShell")
        val stage = source("assembly/ShellNavigation")
        val page = source("assembly/AssemblyFrame")
        assertEquals(1, shell.split("ShellStage {").size - 1)
        assertEquals(1, stage.split("OpenLessEdgeBackController(").size - 1)
        assertFalse(page.contains("pointerInput") || page.contains("addCallback("))
        assertTrue(page.contains("LocalBack(enabled = true, pop = popsPage, action = onBack)"))
        assertTrue(page.contains("OpenLessBackButton") && page.contains("dispatcher.onBackPressed()"))
        val edge = stage.substringAfter("private fun Modifier.edgeReturn(")
        assertTrue(edge.indexOf("change.isConsumed") in 0 until edge.indexOf("controller.end("))
        assertTrue(edge.indexOf("!change.changedToUp()") in 0 until edge.indexOf("controller.end("))
        assertTrue(edge.contains("owner.finish(page, pose.decision == EdgeBackDecision.COMMIT)"))
        val cancel = edge.substringAfter("finally {").substringBefore("/**")
        assertTrue(cancel.contains("owner.finish(page, commit = false)"))
        assertFalse(cancel.contains("controller.end(") || cancel.contains("dispatcher.onBackPressed()"))
        assertTrue(stage.contains("if (pop && active && target === page && !imeVisible())"))
        assertTrue(stage.contains("slide.move(0f, 380)") && stage.contains("slide.move(1f, 320)"))
        assertTrue(stage.contains("slide.move(0f, 280)") && stage.contains(".focusRestorer()"))
        assertTrue(shell.contains("val hierarchy = !detail"))
        assertTrue(shell.contains("WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom)"))
        val chrome = shell.substringAfter("private fun ComposeHostChrome(", "")
        val guard = chrome.indexOf("if (state.connectionNotice == null && state.migrationNotice == null) return")
        assertTrue(guard in 0 until chrome.indexOf("Column("))
        assertTrue(chrome.indexOf("HostRecovery(state, onIntent)") in (guard + 1) until chrome.indexOf("ComposeHostIntent.ReturnToViews"))
        assertTrue(shell.contains("if (!covered) ComposeHostChrome(state, onIntent, secondary = true)"))
        assertTrue(source("assembly/SecondarySettings").contains("open = developer && renderer && !overlay"))
    }

    @Test fun productionEdgesAndCredentialRejectionStayConnected() {
        val root = generateSequence(Path.of(System.getProperty("user.dir")).toAbsolutePath()) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose") }
            .first { Files.isDirectory(it) }
        fun source(path: String) = Files.readString(root.resolve("$path.kt")).replace("\r\n", "\n")
        val shell = source("host/ComposeMochiShell")
        val primary = source("assembly/PrimaryAssembly")
        val portal = primary.substringAfter("internal fun FabPortal(")
        assertTrue(shell.substringAfter("if (state.primaryNavigation.fabMenuOpen)").contains("FabPortal("))
        assertTrue(shell.contains("Box(primaryLayer(state.primaryNavigation.fabMenuOpen))"))
        assertTrue(primary.substringBefore("fun FabPortal(").contains("onPreviewKeyEvent { true }"))
        assertTrue(primary.contains("modifier.focusRequester(targets[index])"))
        assertTrue(primary.contains(".focusProperties { fabTraversal(targets, index) }"))
        val routeFab = portal.substringAfter("FabAction(").substringBefore(") {")
        assertTrue(routeFab.startsWith("label, targets, index,"))
        assertTrue(portal.contains("FabAction(accessibilityLabels.closeFab, targets, targets.lastIndex)"))
        assertTrue(portal.contains("Lifecycle.Event.ON_RESUME) targets.first().requestFocus()"))
        assertTrue(portal.contains("lifecycle.addObserver(observer)"))
        assertTrue(portal.contains("onDispose { lifecycle?.removeObserver(observer) }"))
        val home = shell.substringAfter("PrimaryRouteId.HOME -> key(").substringBefore("PrimaryRouteId.HISTORY -> key(")
        assertTrue(home.contains("HomeRoute("))
        assertTrue(home.contains("scrollPositionRestoreIntent(state.bridge, position)"))
        assertFalse(shell.contains("OverviewShortcuts("))
        assertFalse(source("assembly/SettingsLinks").contains("OverviewShortcuts("))
        listOf("HistoryFrame(", "HistorySecondaryScreen(",
            "VocabularyRouteIntent.Add -> openWords", "VocabularyRouteIntent.Menu -> openWords",
            "VocabularyPage(state", "SettingsLinks(openSettings)", "SecondarySettings(section, { onIntent(ComposeHostIntent.ReturnToViews) })",
            "FabPortal(", "FabRoute.MARKET -> MarketPage()", "FabRoute.TRANSLATION -> TranslationPage()")
            .forEach { assertTrue(it, shell.contains(it)) }
        val settings = source("assembly/SecondarySettings")
        assertTrue(settings.contains("SettingsSecondaryScreen("))
        assertTrue(settings.contains("SettingsSecondaryIntent.CredentialValidationCompleted("))
        assertTrue(settings.contains("request.requestId, request.draft"))
        assertTrue(settings.contains("SettingsSecondaryCredentialOutcome.Rejected("))
        assertFalse(settings.contains("request.credential"))
        assertTrue(settings.contains("copy(toast = null)"))
        val back = settings.substringAfter("ChildPage(").substringAfter("onBack = {").substringBefore("popsPage =")
        val picker = back.indexOf("session.state.overlay is SettingsSecondaryOverlay.ProviderPickerPortal")
        val overlay = back.indexOf("session.state.isOverlayOpen -> send(SettingsSecondaryIntent.CloseOverlay)")
        assertTrue(picker in 0 until overlay && overlay < back.indexOf("else -> close()"))
        assertTrue(back.substringBefore("session.state.isOverlayOpen").contains("send(SettingsSecondaryIntent.CancelProviderPicker)"))
        assertTrue(source("assembly/VocabularyPage").contains("VocabularyEvent.Reply(pending, result)"))
        val page = source("assembly/VocabularyPage")
        val port = source("assembly/VocabularyPort")
        assertTrue(port.contains("gateway.invoke(scope, command, args, decode) { continuation.resumeWith(vocabularyDelivery(it)) }"))
        assertTrue(port.contains("decodeVocabularyRow(array.getJSONObject(it))"))
        val writes = port.substringAfter("return vocabularyWrite {")
        assertTrue(writes.contains("decodeAddedWord(raw, filter)"))
        assertTrue(writes.substringAfter("for (id in request.ids)").contains("invoke(command, JSONObject().put(\"id\", id))"))
        assertTrue(port.substringAfter("invoke(\"list_vocab\", JSONObject()) { raw ->").trimStart()
            .startsWith("decodeDictionary(raw, filter)"))
        val load = page.substringAfter("active.load()").substringBefore("fun accept(")
        assertTrue(load.contains("val reason = dictionaryLoadFailure(error)"))
        assertTrue(load.contains("if (port === active) loadFailure = reason"))
        assertTrue(page.contains("val problem = loadFailure"))
        val reload = page.substringBefore("OpenLessSemanticButton(label = \"Reload\"")
        assertTrue(reload.trimEnd().endsWith("if (current?.uncertain == true || problem?.retryable == true) {"))
        assertEquals(1, page.split("reload++").size - 1)
        assertTrue(page.substringAfter("if (!ready", "").substringBefore("return").contains("ChildPage(onBack = close)"))
        val binding = page.substringAfter("val back = VocabularyPageBack(current, { page }) { if (port === active) close() }", "")
        assertTrue(binding.substringAfter("Box(primaryLayer(masked = modal)) {", "").trimStart()
            .startsWith("ChildPage(onBack = back.onBack, popsPage = back.popsPage) {"))
        assertTrue(page.contains("val modal = current != null && !current.uncertain && current.panel != VocabularyPanel.None"))
        assertTrue(page.contains("Lifecycle.Event.ON_START -> if (port == null)"))
        assertTrue(page.contains("port = VocabularyPort(gateway, commands, lifecycle, filter)"))
        assertTrue(page.contains("Lifecycle.Event.ON_STOP, Lifecycle.Event.ON_DESTROY -> release()"))
        assertTrue(page.substringAfter("onDispose {").substringBefore("}").contains("release()"))
        val release = page.substringAfter("fun release() {").substringBefore("old.close()")
        assertTrue(release.contains("notice.stop()"))
        assertTrue(page.substringBefore("if (!ready").contains("rememberSaveable(saver = VocabularyWriteNotice.saver)"))
        assertTrue(page.substringAfter("page = snapshot.enter(mode)").substringBefore("catch (").contains("notice.settle(snapshot)"))
        assertTrue(page.contains("event is VocabularyEvent.Reply && next.pending == null) notice.settle(next)"))
        assertTrue(release.contains("port = null") && release.contains("page = null"))
        assertTrue(page.substringAfter("active.load()").substringBefore("page = snapshot").contains("port !== active"))
        val dispatch = page.substringAfter("LaunchedEffect(active, pending)").substringBefore("accept(VocabularyEvent.Reply")
        val guard = "port !== active || page?.pending !== pending"
        assertTrue(dispatch.substringAfter(guard).substringBefore("active.perform(pending)").contains("notice.begin(pending)"))
        assertTrue(dispatch.substringBefore("active.perform(pending)").contains(guard))
        assertTrue(dispatch.substringAfter("active.perform(pending)").contains(guard))
        assertEquals(1, page.split("active.perform(pending)").size - 1)
        assertTrue(port.contains("VocabularyResult.Added(projectWords(listOf(row), filter).single())"))
        assertTrue(port.contains("VocabularySecondaryState.open(projectWords(rows, filter)"))
        assertTrue(port.contains("filterVocabularyRows(rows, filter)"))
        assertTrue(port.contains("fun close() = scope.close()"))
        val stage = source("assembly/ShellNavigation")
        assertTrue(stage.contains("host.onBackPressedDispatcher.addCallback(host, owner)"))
        assertTrue(stage.substringAfter("onDispose {\n            owner.invalidate()").contains("owner.remove()"))
        assertTrue(stage.contains("host.lifecycle.removeObserver(observer)"))
        assertNull(day("2025-02-29"))
        assertNotNull(day("2024-02-29"))
    }
}
