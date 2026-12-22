package com.openless.app.mainui.compose.designsystem

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MochiSourceAdapterContractTest {
    private val root = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
        .first { it.resolve("app/build.gradle.kts").isFile }
    private val compose = root.resolve("app/src/main/java/com/openless/app/mainui/compose")
    private val design = compose.resolve("designsystem")
    private val api = design.resolve("OpenLessDesignSystem.kt").readText()
    private val controls = design.resolve("mochi/MochiControls.kt").readText()
    private val adapter = root.resolve("mochi-adapter/src/main/java/com/openless/app/mainui/compose/designsystem/mochi")
    private val actionsSource = adapter.resolve("ActionControls.kt").readText()
    private val text = design.resolve("mochi/MochiMeasuredText.kt").readText()

    private fun String.requireParts(vararg parts: String) {
        parts.forEach { assertTrue("Missing: $it", contains(it)) }
    }

    @Test
    fun productionControlsUseMeasuredLabelsWithoutReplacingCustomSlotsOrEditor() {
        compose.resolve("host/ComposeMochiShell.kt").readText().requireParts("SettingsRoute(", "GlobalDockAndFab(")
        compose.resolve("routes/settings/SettingsRoute.kt").readText().requireParts(
            "OpenLessSearchField(", "OpenLessSemanticButton(", "Save settings", "busy = state.feedback",
        )
        compose.resolve("components/dock/GlobalDock.kt").readText().requireParts("GlobalNavigationFab(")
        compose.resolve("components/fab/GlobalNavigationFab.kt").readText()
            .requireParts("OpenLessFloatingActionButton(")
        compose.resolve("assembly/PrimaryAssembly.kt").readText().requireParts(
            "OpenLessSemanticButton(", "OpenLessGlassSurface(", "FabRoute.CURRENT_PAGE",
            "accessibilityLabels.fabMenu", "accessibilityLabels.closeFab",
        )
        val button = api.substringAfter("fun OpenLessSemanticButton(").substringBefore("fun OpenLessSearchField(")
        button.requireParts("RowScope.()", "MochiButtonContent(label, state, content)", "tokens.spacing.touchTarget",
            "MochiTextAction(", "modifier.actionTarget(", "enabled = state.interactive", "onClick = onClick",
            "state.contentDescription", "MochiIconAction(", "if (state.busy && content == null)", "MochiProgress(")
        assertFalse(button.contains(".mochiAction("))
        val target = api.substringAfter("fun Modifier.actionTarget(").substringBefore("fun OpenLessSemanticButton(")
        target.requireParts("state.focused", "state.error", "state.stateDescription", "selected = state.selected",
            "mergeDescendants = true", "ProgressBarRangeInfo.Indeterminate", ".focusable(enabled = enabled)",
            "if (!enabled || !focused)", "KeyEventType.KeyUp && armed == event.key", "if (!focused) armed = null")
        assertFalse(target.contains(".clickable(") || target.contains(".pointerInput(") || target.contains(".mochiAction("))
        api.requireParts("OpenLessComponentState.interactive: Boolean get() = enabled && !busy",
            "state.selected || state.accent", "state.selected -> colors.onAccentContainer",
            "state.accent -> colors.accent", "disabledInk = colors.disabledContent")
        actionsSource.requireParts("MochiButton(", "MochiIconButton(", "MochiProgressRing(", "yieldToScroll = true")
        for (name in listOf("MochiTextAction", "MochiIconAction")) {
            val implementation = actionsSource.substringAfter("fun $name(").substringBefore("\n}")
            implementation.requireParts("enabled = enabled", "content = content", "yieldToScroll = true",
                "remember { ReleaseGate() }", "modifier.then(ObserveRelease(gate))", "MochiHapticSpec.Off",
                "onClick = {", "if (enabled && gate.allowed)", "feedback.tap()")
            assertEquals(1, implementation.split("onClick =").size - 1)
            assertEquals(1, implementation.split("onClick()").size - 1)
            assertFalse(implementation.contains("onClick = onClick"))
        }
        assertFalse(actionsSource.contains(".clickable(") || actionsSource.contains(".pointerInput("))
        val observer = actionsSource.substringAfter("private class ReleaseObserver").substringBefore("@Composable")
        observer.requireParts("PointerEventPass.Initial", "it.id == owner", "!yielded && change.changedToUp()",
            "PointerEventPass.Final", "if (!change.pressed) reset()", "change.previousPressed && change.isConsumed",
            "onCancelPointerInput() = reset()", "owner = null", "gate.allowed = true")
        assertFalse(actionsSource.contains(".consume(") || actionsSource.contains(".semantics {") ||
            actionsSource.contains("detectTapGestures") || observer.contains("onClick"))
        target.requireParts("remember(enabled)", "event.nativeKeyEvent.repeatCount == 0",
            "if (!event.nativeKeyEvent.isCanceled) onClick()")
        val release = target.substringAfter("KeyEventType.KeyUp && armed == event.key")
        assertTrue(release.indexOf("armed = null") in 0 until release.indexOf("onClick()"))
        val label = controls.substringAfter("fun MochiButtonContent(").substringBefore("fun MochiSearchDecoration(")
        label.substringBefore("MochiMeasuredText(").requireParts("if (content != null)", "Row(content = content)", "return")
        label.requireParts("MochiMeasuredText(", "text = label", "tokens.colors.disabledContent",
            "state.selected -> tokens.colors.onAccentContainer", "LocalDensity.current.fontScale <= 1f")
        val editor = api.substringAfter("fun OpenLessSearchField(").substringBefore("fun OpenLessFloatingActionButton(")
        editor.requireParts("BasicTextField(", "value = query", "enabled = enabled", "onValueChange = onQueryChange",
            "modifier = modifier", "tokens.spacing.searchBar", "this.contentDescription = contentDescription",
            "MochiSearchDecoration(query, placeholder, field)")
        val hint = controls.substringAfter("fun MochiSearchDecoration(")
        hint.requireParts("Alignment.CenterStart", "if (query.isEmpty())", "MochiMeasuredText(", "text = placeholder",
            "clearAndSetSemantics", "field()")
        assertEquals(1, hint.split("field()").size - 1)
        text.requireParts("BasicText(", "autoSize = autoSize", "MochiScaleAutoSize(minFontSize",
            "performLayout(constraints, text, maxFontSize)", "minResult.hasAutoSizeOverflow",
            "while (low <= high)", "isLineEllipsized(line)", "TextOverflow.Ellipsis", "0.80f")
    }

    @Test
    fun actionsShareOneGuardedClickAndRespectMotionAndSemantics() {
        val actions = api.substringAfter("fun OpenLessSemanticButton(").substringBefore("fun OpenLessGlassSurface(")
        assertFalse(actions.contains(".clickable("))
        actions.substringAfter("fun OpenLessFloatingActionButton(").requireParts(
            "BoxScope.()", "content = content", "tokens.spacing.fab", ".mochiAction(state, CircleShape, onClick)",
            "this.contentDescription = contentDescription",
        )
        assertEquals(1, controls.split(".clickable(").size - 1)
        controls.requireParts("state.enabled && !state.busy", "enabled = enabled", "if (enabled) onClick()",
            "interactionSource = interactions", "interactions.collectIsPressedAsState()", "pressed.value",
            "!tokens.motion.reduced", "!tokens.colors.isFlat", "Role.Button", "selected = state.selected",
            "if (!enabled) disabled()", "ProgressBarRangeInfo.Indeterminate")
        assertFalse(controls.contains("rememberInfiniteTransition"))
    }

    @Test
    fun vocabularyAddUsesVisualAccentWithoutSelectionSemantics() {
        val route = compose.resolve("routes/vocab/VocabularyRoute.kt").readText()
        val topButton = route.substringAfter("private fun VocabularyTopButton(")
            .substringBefore("private fun vocabularyError(")
        val addButton = route.substringAfter("label = \"+\"")
            .substringBefore("Spacer(modifier")
        addButton.requireParts("accent = true")
        topButton.requireParts("accent: Boolean = false", "accent = accent", "contentDescription = description")
        assertFalse(topButton.contains("selected = accent"))
        api.requireParts(
            "val accent: Boolean = false",
            "state.selected || state.accent",
            "state.accent -> colors.accent",
            "selected = state.selected",
        )
        controls.requireParts("state.selected -> tokens.colors.onAccentContainer", "state.accent -> tokens.colors.accent")
    }

    @Test
    fun shellReadsMotionBeforeItsOwnThemeAndPassesTheResultToBothCanvasLayers() {
        fun String.function(name: String) = replace("\r\n", "\n")
            .substringAfter("fun $name(", "").substringBefore("\n}")
        val shell = compose.resolve("host/ComposeMochiShell.kt").readText().function("ComposeMochiShell")
        shell.requireParts("OpenLessCanvas(\n        appearance = shellAppearance(state.settings, lightCanvas),")
        val beforeCanvas = shell.substringBefore("OpenLessCanvas(")
        assertFalse(beforeCanvas.contains("OpenLessTheme(") || beforeCanvas.contains("CompositionLocalProvider("))

        val appearance = compose.resolve("assembly/PrimaryAssembly.kt").readText().function("shellAppearance")
        appearance.requireParts("val inherited = OpenLessTheme.tokens", "val systemReduced = currentReducedMotion()",
            "return OpenLessAppearance(", "accessibility = shellAccessibility(inherited, systemReduced),")
        assertFalse(appearance.contains("ValueAnimator") || appearance.contains("remember") ||
            appearance.contains("CompositionLocalProvider(") || appearance.contains("OpenLessTheme("))

        val bridge = adapter.resolve("OpenLessMochi.kt").readText()
        bridge.requireParts("import ui.feice.mochi.anim.mochiReduceMotion",
            "fun currentMochiReduceMotion(): Boolean = mochiReduceMotion()")
        api.requireParts("import com.openless.app.mainui.compose.designsystem.mochi.currentMochiReduceMotion",
            "fun currentReducedMotion(): Boolean = currentMochiReduceMotion()")
        val canvas = design.resolve("OpenLessCanvas.kt").readText().function("OpenLessCanvas")
        canvas.requireParts("val tokens = remember(appearance, available) {",
            "OpenLessMochiAdapter.tokens(appearance, backdropAvailable = available)",
            "val body = remember(appearance) { OpenLessMochiAdapter.tokens(appearance) }",
            "OpenLessTheme(tokens)", "LocalOpenLessTokens provides body")
        api.substringAfter("object OpenLessTheme {", "").function("invoke")
            .requireParts("MochiRoot(", "reducedMotion = tokens.motion.reduced,")
        val provider = bridge.function("MochiRoot")
        provider.requireParts("CompositionLocalProvider(", "LocalMochiReduceMotion provides if (reducedMotion) true else null,")
        assertFalse(provider.contains("mochiReduceMotion()") || provider.contains("currentMochiReduceMotion()"))
    }

    @Test
    fun keyboardSlotObservesMotionAboveItsOwnThemeWithoutRekeyingInput() {
        val source = root.resolve("app/src/main/java/com/openless/app/ComposeImeControls.kt")
            .readText().replace("\r\n", "\n")
        source.requireParts("import com.openless.app.mainui.compose.designsystem.currentReducedMotion",
            "KeyboardSlot(context, palette.surface == ImePalette.resolve(true).surface)")
        assertFalse(source.contains("ValueAnimator") || source.contains("designsystem.mochi.") ||
            source.contains("ui.feice.mochi."))

        val slot = source.substringAfter("private class KeyboardSlot(", "").substringBefore("\n}", "")
        val attach = slot.substringAfter("override fun onAttachedToWindow() {", "").substringBefore("\n    }", "")
        val view = attach.substringAfter("val view = ComposeView(context).apply {", "")
            .substringBefore("\n        }", "")
        attach.requireParts("addView(view, LayoutParams(")
        val content = view.substringAfter("\n            setContent {\n", "").substringBefore("\n            }", "")
        // A nested read would see the slot's own true override and miss recovery from zero.
        assertEquals(
            """
            val ticket = generation
            val reduced = currentReducedMotion()
            val tokens = androidx.compose.runtime.remember(reduced) {
                OpenLessMochiAdapter.tokens(OpenLessAppearance(
                    dark = dark,
                    accessibility = OpenLessAccessibilityPreferences(reduceMotion = reduced, flatDark = dark),
                ), backdropAvailable = false)
            }
            OpenLessTheme(tokens) {
                key(ticket) {
                    this@KeyboardSlot.content?.let { model ->
                        OpenLessImeControls(model) {
                            owner === attachment && generation == ticket && isShown && windowVisibility == VISIBLE
                        }
                    }
                }
            }
            """.trimIndent(),
            content.trimIndent(),
        )
    }

    @Test
    fun persistentSceneRecordsOnlyTheBackgroundAndPageBeforeFloatingChrome() {
        val shell = compose.resolve("host/ComposeMochiShell.kt").readText()
        val rootCall = shell.substringAfter("fun ComposeMochiShell(").substringBefore("fun ComposeHostFallbackNotice(")
        rootCall.requireParts("OpenLessCanvas(", "shellAppearance(state.settings, lightCanvas)",
            "LocalView.current.isHardwareAccelerated", "receded = detail", "HistoryDetailPhase.Closed",
            "floating = { if (primary) FloatingChrome(state, onIntent) }", "key(state.bridge.route", "safeDrawingPadding()")
        assertTrue(rootCall.indexOf("OpenLessCanvas(") < rootCall.indexOf("key(state.bridge.route"))
        assertTrue(rootCall.indexOf("key(state.bridge.route") < rootCall.indexOf("safeDrawingPadding()"))
        assertFalse(rootCall.contains("fabMenuOpen") || rootCall.contains("graphicsLayer") || rootCall.contains("220.dp"))
        shell.substringAfter("private fun FloatingChrome(").requireParts("GlobalDockAndFab(", "FabPortal(")
        compose.resolve("components/dock/GlobalDock.kt").readText().requireParts("OpenLessPrimaryDock(",
            "GlobalDockContract.label", "GlobalDockSemantics.item", "if (action.enabled) onClick")
        design.resolve("OpenLessPrimaryDock.kt").readText().requireParts("MochiDockBar(",
            "height = PrimaryDockLayout.height", "sampled = tokens.glass.enabled", "itemWidth = maxWidth / labels.size")
        val bar = adapter.resolve("DockBar.kt").readText()
        bar.requireParts("MochiTabBar(", "MochiTabItem(label = label)", "MochiLucideIcon(",
            "items = items", "selectedIndex = selectedIndex ?: 0", "onSelect = select", "enabled = enabled",
            "indicator = if (selectedIndex == null) Color.Transparent else selection", "showLabels = true",
            "windowInsets = WindowInsets(0, 0, 0, 0)", "sampled && hasBackdropSource()", "MochiTheme.materials.bar",
            "enabled && release.allowed", "change.id == release.owner && change.changedToUp()",
            "PointerEventPass.Initial", "PointerEventPass.Final", "onCancelPointerInput()")
        assertFalse(bar.contains("rememberMochiTabScaffoldState") || bar.contains(".clickable("))
        shell.substringAfter("private fun FloatingChrome(").requireParts("start = PrimaryDockLayout.side",
            "end = PrimaryDockLayout.side", "bottom = PrimaryDockLayout.bottom")
        compose.resolve("assembly/PrimaryAssembly.kt").readText().requireParts("OpenLessGlassSurface(",
            "OpenLessFloatingRole.MENU", "inherited.motion.reducedTransparency", "lightCanvas = lightCanvas")
        val canvas = design.resolve("OpenLessCanvas.kt").readText()
        canvas.requireParts("OpenLessTheme(tokens)", "MochiBackdropLayers(", "CanvasBackground(tokens, receded || portal.recessed)",
            "val portal = remember { OpenLessPortalHost() }", "LocalOpenLessPortal provides portal",
            "floating = { portal.Render(floating = floating) }",
            "LocalCanvasBody provides true", "LocalOpenLessTokens provides body", "floating = floating",
            "Brush.radialGradient(", "drawRect(Color.Black, alpha = mask)", "motion.backdropMillis",
            "motion.skyExitMillis", "motion.skyMillis", "if (motion.reduced) blackTarget", "if (motion.reduced) skyTarget")
        rootCall.requireParts("rememberPageEntry(state, WordEntry.entries)", "rememberPageEntry(state, SettingsEntry.entries)",
            "listOf(state.bridge.route, state.bridge.section, (state.historySecondary != null).toString())",
            "ArrayList(owner + it.name)", "fields.dropLast(1) != owner", "rememberSaveable(owner, saver = saver)",
            "OpenLessPageLayer(transparent = !wordPage)", "PrimaryRouteId.HISTORY")
        assertFalse(rootCall.contains("!wordPage && !detail"))
        canvas.requireParts("canvas = tokens.colors.canvas.copy(alpha = 0f)", "if (receded) 1f else 0f")
        shell.requireParts("val detailMounted = state.history.detail != HistoryDetailPhase.Closed",
            "detailMounted -> primaryLayer(masked = true).alpha(0f)", "!detailMounted && !secondaryDetailOpen",
            "if (detailMounted) {", "else -> Modifier.fillMaxSize()")
        assertTrue(shell.indexOf("HistorySecondaryScreen(") in 0 until shell.indexOf("if (detailMounted) {"))
        compose.resolve("history/HistoryScreen.kt").readText().requireParts(".background(tokens.colors.canvas)",
            "blocked = state.detail != HistoryDetailPhase.Closed", ".matchParentSize()", "HistoryIntent.CloseDetail",
            ".background(tokens.colors.surface, tokens.shapes.card)", ".verticalScroll(rememberScrollState())")
        assertFalse(canvas.contains("safeDrawingPadding") || canvas.contains("panelMillis"))
        val layers = adapter.resolve("BackdropLayers.kt").readText().replace("\r\n", "\n")
        layers.requireParts("MochiGraphics.blur", "MochiGraphicsLevel.High", "rememberMochiBackdrop(background = canvas)",
            "mochiBackdropSource(backdrop)", "LocalMochiBackdrop provides null, content = source",
            "LocalMochiBackdrop provides backdrop, content = floating", "MochiGlassSurface(",
            "backdrop = LocalMochiBackdrop.current")
        assertEquals(1, layers.split(".mochiBackdropSource(").size - 1)
        assertTrue(layers.contains("content = source)\n        }\n        CompositionLocalProvider(LocalMochiBackdrop provides backdrop"))
        api.requireParts("!body && tokens.glass.enabled && hasBackdropSource()", "MochiFloatingMaterial(",
            "background(tokens.colors.surface, shape)")
        adapter.resolve("OpenLessMochi.kt").readText().requireParts("MochiTheme(", "mochiGlassMaterials(",
            "MochiGlassStyle.Frosted", "MochiNoGlassShadow", "LocalMochiReduceMotion", "scrollEdge = null")
    }

    @Test
    fun vocabularyUsesRealOverlayControlsOutsideTheRecordedPage() {
        fun File.source() = readText().replace("\r\n", "\n")
        val fork = adapter.resolve("OverlayControls.kt").source()
        fork.requireParts("MochiSheet(\n        state = state", "MochiDropdown(\n        expanded = expanded",
            "MochiToastHost(state = host, modifier = modifier)", "durationMillis = 2200L, onClick = null",
            "if (choices.any { !it.enabled })", "enabled = enabled && item.enabled", "MochiConfirmationDialogBox(")
        val disabled = fork.substringAfter("MochiConfirmationDialogBox(").substringBefore(") { button() }")
        assertFalse(disabled.contains("menuWidth")) // Only the normal dropdown accepts this argument.
        assertFalse(fork.contains(".itemEnabled ="))
        val controls = design.resolve("OpenLessOverlayControls.kt").source()
        controls.requireParts("OverlayDropdown(", "OverlaySheet(", "OverlayToast(", "index !in available",
            "!chosen && open != expanded", "if (currentEvent === event) expire()", "56.dp - 8.dp")
        val portal = design.resolve("OpenLessPortal.kt").source()
        portal.requireParts("owners.lastOrNull()", "onDispose { host?.detach(slot) }", "host.isTop(slot)")
        OpenLessOverlay.entries.forEach { assertEquals(it == OpenLessOverlay.Configuration, it.recessesPage) }
        assertEquals(2200L, noticeLifetime(false))
        assertEquals(4500L, noticeLifetime(true))
        val vocabulary = compose.resolve("secondary/vocabulary")
        vocabulary.resolve("VocabularyGallery.kt").source().requireParts("OpenLessOverlayPage(",
            "floating = { VocabularyOverlays(", "list.layoutInfo.visibleItemsInfo", "Modifier.deletionTrack(")
        vocabulary.resolve("VocabularyOverlays.kt").source().requireParts("OpenLessCornerMenu(", "OpenLessSheet(",
            "OpenLessActionSheet(", "OpenLessTopNotice(", "onUndo = if (state.canUndo)")
        vocabulary.resolve("VocabularyOverlays.kt").source().requireParts(
            "val syncLabel = if (syncAvailable) \"Sync to keyboard\" else \"Sync to keyboard (unavailable)\"",
            "MenuAction(syncLabel, syncAvailable && !state.locked)",
            "1 -> if (syncAvailable) send(VocabularyAction.Sync)",
        )
        val port = compose.resolve("assembly/VocabularyPort.kt").source()
        port.requireParts("supportsUndo = false", "is VocabularyEffect.Delete -> \"remove_vocab\"",
            "is VocabularyEffect.Share, is VocabularyEffect.Sync, is VocabularyEffect.Undo ->\n                return VocabularyResult.RejectedBeforeDispatch")
    }

    @Test
    fun pinnedSubsetStaysInternalAndCarriesDistributionNotices() {
        val resources = root.resolve("app/src/main/resources/META-INF/openless-mochi")
        resources.resolve("LICENSE.txt").readText().requireParts("Apache License", "END OF TERMS AND CONDITIONS")
        val notice = resources.resolve("NOTICE.txt").readText()
        val ledger = root.resolve("docs/mochi/SOURCE_ADAPTER.md").readText()
        listOf(OpenLessMochiAdapter.PINNED_SOURCE_REVISION,
            "25ee6810336be2bab00d489fed078b41e8ddfd10  mochi-compose/src/main/java/ui/feice/mochi/basic/Text.kt",
            "b26c3566be26acdefbd373984537e714bd6406fd  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiButtonDefaults.kt",
            "53c23f39dfd3b566daac66ea495e75564477bea8  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiButton.kt",
            "74701a0cfea4dab805f97abeda0948f212c86882  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiSearchBar.kt",
            "51ac41bf754c73f231b1fc337034f72af1c691aa  mochi-compose/src/main/java/ui/feice/mochi/basic/MochiFloatingActionButton.kt",
        ).forEach { entry ->
            notice.requireParts(entry)
            ledger.requireParts(entry)
        }
        listOf(text, controls, notice).forEach {
            it.requireParts("Copyright 2026, mochi-compose contributors", "SPDX-License-Identifier: Apache-2.0",
                "Modified by OpenLess")
        }
        for (source in listOf(text, controls)) {
            assertFalse(source.lineSequence().any { it.startsWith("fun ") || it.startsWith("public ") })
            assertFalse(source.lineSequence().filter { it.startsWith("import ") }.any {
                !it.startsWith("import androidx.compose.") && !it.startsWith("import kotlin.math.") &&
                    !it.startsWith("import com.openless.app.mainui.compose.designsystem.")
            })
        }
        compose.walkTopDown().onEnter { it != design }.filter { it.extension == "kt" }.forEach {
            assertFalse(it.path, it.readText().contains("designsystem.mochi."))
        }
    }

    @Test
    fun vocabularyVisibleControlsCrossTheOpenLessBoundaryIntoThePinnedFork() {
        val route = compose.resolve("routes/vocab/VocabularyRoute.kt").readText()
        route.requireParts("OpenLessSegmentedControl(", "OpenLessListRow(", "OpenLessSwitch(")
        api.requireParts("OpenLessListRow", "OpenLessSegmentedControl", "OpenLessSwitch")
        actionsSource.requireParts(
            "MochiSegmentedControl(", "MochiListRow(", "MochiSwitch(",
            "fun OpenLessSegmentedControl(", "fun OpenLessListRow(", "fun OpenLessSwitch(",
        )
        assertEquals("ab16d1a2b8e2c348c0196e7762ce9e39e2694ad3", OpenLessMochiAdapter.PINNED_SOURCE_REVISION)
    }
}
