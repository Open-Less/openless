package com.openless.app.mainui.compose.routes.settings

import java.nio.file.Files
import java.nio.file.Path
import kotlin.io.path.readText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsRouteContractTest {
    @Test
    fun nestedKeyboardControlsResolveToTheirOwnPageAcrossLocales() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val cases = mapOf(
            SettingsRowDestination.Typing to listOf("英文单词提示", "双击空格", "中数自动空格", "自动大写", "SMS code", "自动排版", "word suggestions"),
            SettingsRowDestination.Hardware to listOf("数字小键盘选词", "语音快捷键", "Ctrl + 空格", "ctrl+space", "Tap Shift", "number pad"),
            SettingsRowDestination.Feedback to listOf("手写", "滑行输入", "glide typing", "handwriting"),
            SettingsRowDestination.Schemes to listOf("fuzzy pinyin", "wubi", "本地词库"),
            SettingsRowDestination.Layout to listOf("单手模式", "number row", "one-handed mode"),
        )
        for (chinese in listOf(true, false)) for ((destination, queries) in cases) for (query in queries) {
            val matches = settingsRouteSearchSections(snapshot, " $query ", chinese = chinese)
            val all = matches.input + matches.speech + matches.devices
            assertEquals(query, listOf(destination), all.map { it.destination })
            assertFalse(query, matches.showTrial)
        }
    }

    @Test
    fun feedbackKeepsRevisionAndExplainsInvalidDaysInBothLocales() {
        val saved = SettingsRouteFeedback.Saved(42)
        assertEquals("设置已保存（修订版 42）", settingsFeedbackText(saved, true))
        assertEquals("Settings saved (revision 42).", settingsFeedbackText(saved, false))
        val draft = SettingsRouteDraft.from(SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L))
        for (value in listOf("", "-1", "2147483648")) {
            val error = requireNotNull(draft.copy(retentionDaysText = value).validationMessage)
            val feedback = SettingsRouteFeedback.Validation(error)
            assertTrue(settingsFeedbackText(feedback, true).contains("保留天数"))
            assertEquals(error, settingsFeedbackText(feedback, false))
        }
        assertTrue(settingsFeedbackText(SettingsRouteFeedback.Conflict(4, 5), true).contains("重新加载"))
    }

    @Test
    fun saveRequestIsTypedAndRejectsInvalidRetentionInput() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = SettingsRouteState.ready(snapshot)
        val invalid = reduceSettingsRoute(edited, SettingsRouteIntent.SetRetentionDaysText("-1"))
        assertEquals(null, invalid.state.saveRequest())
        assertTrue(invalid.state.feedback is SettingsRouteFeedback.Idle)

        val valid = reduceSettingsRoute(
            edited,
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val effect = reduceSettingsRoute(valid.state, SettingsRouteIntent.Save).effect
        assertTrue(effect is SettingsRouteEffect.Save)
        assertEquals(4L, (effect as SettingsRouteEffect.Save).request.expectedRevision)
    }

    @Test
    fun saveCompletionInstallsTheAuthoritativeDraftAndExposesTypedFeedback() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saving = reduceSettingsRoute(edited.state, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save
        assertEquals(effect.request, saving.state.pendingSave?.request)
        assertEquals(effect.generation, saving.state.pendingSave?.generation)

        // The requested theme is reflected; untouched fields stay authoritative.
        val authoritative = SettingsRouteSnapshot(SettingsRouteTheme.DARK, 45, true, 5L)

        val completed = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(effect.generation, authoritative),
        ).state

        assertEquals(SettingsRouteLoad.Ready(authoritative), completed.load)
        assertEquals(SettingsRouteDraft.from(authoritative), completed.draft)
        assertEquals(SettingsRouteFeedback.Saved(5L), completed.feedback)
        assertEquals(null, completed.pendingSave)
        assertEquals(0L, completed.requestGeneration)
        assertEquals(null, completed.saveRequest())
    }

    @Test
    fun sameRevisionOrRegressingCompletionIsIgnoredWithoutConsumingThePendingSave() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saving = reduceSettingsRoute(edited.state, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save

        val sameRevision = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(
                effect.generation,
                SettingsRouteSnapshot(SettingsRouteTheme.DARK, 30, false, 4L),
            ),
        )
        assertEquals(saving.state, sameRevision.state)
        assertEquals(null, sameRevision.effect)

        val regressed = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(
                effect.generation,
                SettingsRouteSnapshot(SettingsRouteTheme.DARK, 30, false, 3L),
            ),
        )
        assertEquals(saving.state, regressed.state)

        // Rejected completions keep the fence intact, so the real completion still lands.
        val authoritative = SettingsRouteSnapshot(SettingsRouteTheme.DARK, 30, false, 5L)
        val completed = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(effect.generation, authoritative),
        ).state
        assertEquals(SettingsRouteLoad.Ready(authoritative), completed.load)
        assertEquals(SettingsRouteFeedback.Saved(5L), completed.feedback)
        assertEquals(null, completed.pendingSave)
    }

    @Test
    fun advancedRevisionWithMismatchedEditsIsIgnored() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val themed = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        ).state
        val retentive = reduceSettingsRoute(themed, SettingsRouteIntent.SetRetentionDaysText("45")).state
        val edited = reduceSettingsRoute(retentive, SettingsRouteIntent.SetDebugAudio(true)).state
        val saving = reduceSettingsRoute(edited, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save
        assertEquals(SettingsRouteEdits(SettingsRouteTheme.DARK, 45, true), effect.request.edits)

        val mismatched = listOf(
            SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 45, true, 5L),
            SettingsRouteSnapshot(SettingsRouteTheme.DARK, 44, true, 5L),
            SettingsRouteSnapshot(SettingsRouteTheme.DARK, 45, false, 5L),
        )
        mismatched.forEach { candidate ->
            val reduction = reduceSettingsRoute(
                saving.state,
                SettingsRouteIntent.SaveSucceeded(effect.generation, candidate),
            )
            assertEquals(saving.state, reduction.state)
            assertEquals(null, reduction.effect)
        }

        val authoritative = SettingsRouteSnapshot(SettingsRouteTheme.DARK, 45, true, 5L)
        val completed = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(effect.generation, authoritative),
        ).state
        assertEquals(SettingsRouteLoad.Ready(authoritative), completed.load)
        assertEquals(SettingsRouteFeedback.Saved(5L), completed.feedback)
    }

    @Test
    fun duplicateCompletionAfterAcceptedSuccessIsIgnored() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saving = reduceSettingsRoute(edited.state, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save
        val authoritative = SettingsRouteSnapshot(SettingsRouteTheme.DARK, 30, false, 5L)
        val accepted = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(effect.generation, authoritative),
        ).state

        val replay = reduceSettingsRoute(
            accepted,
            SettingsRouteIntent.SaveSucceeded(effect.generation, authoritative),
        )
        assertEquals(accepted, replay.state)
        assertEquals(null, replay.effect)

        val lateAdvance = reduceSettingsRoute(
            accepted,
            SettingsRouteIntent.SaveSucceeded(
                effect.generation,
                SettingsRouteSnapshot(SettingsRouteTheme.DARK, 30, false, 6L),
            ),
        )
        assertEquals(accepted, lateAdvance.state)
        assertEquals(SettingsRouteLoad.Ready(authoritative), lateAdvance.state.load)
    }

    @Test
    fun saveFailuresLeaveTypedEditableOrUncertainStatesAndIgnoreStaleCompletions() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saving = reduceSettingsRoute(edited.state, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save

        val error = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveFailed(effect.generation, SettingsRouteSaveFailure.Error("offline")),
        ).state
        assertTrue(error.feedback is SettingsRouteFeedback.Error)
        assertTrue(error.canEdit)
        assertEquals(saving.state.load, error.load)
        assertEquals(null, error.pendingSave)

        val conflict = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveFailed(
                effect.generation,
                SettingsRouteSaveFailure.Conflict(expectedRevision = 4L, actualRevision = 5L),
            ),
        ).state
        assertEquals(SettingsRouteFeedback.Conflict(4L, 5L), conflict.feedback)
        assertTrue(conflict.canEdit)
        assertEquals(null, conflict.pendingSave)

        val uncertain = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveFailed(effect.generation, SettingsRouteSaveFailure.Uncertain("unknown outcome")),
        ).state
        assertEquals(SettingsRouteFeedback.Uncertain("unknown outcome"), uncertain.feedback)
        assertFalse(uncertain.canEdit)
        assertEquals(null, uncertain.pendingSave)

        val stale = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveSucceeded(effect.generation - 1L, SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 1, false, 6L)),
        )
        assertEquals(saving.state, stale.state)

        val duplicate = reduceSettingsRoute(
            error,
            SettingsRouteIntent.SaveSucceeded(effect.generation, SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 1, false, 6L)),
        )
        assertEquals(error, duplicate.state)

        // Even a completion that would satisfy the original request cannot resurrect a failed save.
        val requestCorresponding = SettingsRouteSnapshot(SettingsRouteTheme.DARK, 30, false, 5L)
        assertEquals(
            error,
            reduceSettingsRoute(
                error,
                SettingsRouteIntent.SaveSucceeded(effect.generation, requestCorresponding),
            ).state,
        )
        assertEquals(
            uncertain,
            reduceSettingsRoute(
                uncertain,
                SettingsRouteIntent.SaveSucceeded(effect.generation, requestCorresponding),
            ).state,
        )

        // A stale failure cannot clear or complete the newer in-flight save.
        val secondSaving = reduceSettingsRoute(error, SettingsRouteIntent.Save)
        assertEquals(2L, secondSaving.state.saveGeneration)
        val staleFailure = reduceSettingsRoute(
            secondSaving.state,
            SettingsRouteIntent.SaveFailed(effect.generation, SettingsRouteSaveFailure.Error("late")),
        )
        assertEquals(secondSaving.state, staleFailure.state)
        assertEquals(secondSaving.state.pendingSave, staleFailure.state.pendingSave)
    }

    @Test
    fun uncertainSaveFenceSurvivesPendingAndFailedReloadUntilAuthoritativeRead() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saving = reduceSettingsRoute(edited.state, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save
        val uncertain = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveFailed(
                effect.generation,
                SettingsRouteSaveFailure.Uncertain("unknown outcome"),
            ),
        ).state

        val reloading = reduceSettingsRoute(uncertain, SettingsRouteIntent.RetryLoad)
        assertEquals(SettingsRouteLoad.Loading, reloading.state.load)
        assertEquals(uncertain.feedback, reloading.state.feedback)
        assertEquals(uncertain.pendingSave, reloading.state.pendingSave)
        assertTrue(reloading.state.hasUnresolvedSaveFence)
        assertFalse(reloading.state.canEdit)

        val failed = reduceSettingsRoute(
            reloading.state,
            SettingsRouteIntent.LoadFailed(reloading.state.requestGeneration, "offline"),
        ).state
        assertEquals(SettingsRouteLoad.Error("offline"), failed.load)
        assertEquals(uncertain.feedback, failed.feedback)
        assertTrue(failed.hasUnresolvedSaveFence)
        assertFalse(failed.canEdit)

        val authoritative = SettingsRouteSnapshot(SettingsRouteTheme.DARK, 45, true, 5L)
        val recovered = reduceSettingsRoute(
            failed,
            SettingsRouteIntent.LoadSucceeded(failed.requestGeneration, authoritative),
        ).state
        assertEquals(SettingsRouteLoad.Ready(authoritative), recovered.load)
        assertEquals(SettingsRouteDraft.from(authoritative), recovered.draft)
        assertEquals(SettingsRouteFeedback.Idle, recovered.feedback)
        assertEquals(null, recovered.pendingSave)
        assertFalse(recovered.hasUnresolvedSaveFence)
        assertTrue(recovered.canEdit)
    }

    @Test
    fun conflictFeedbackOffersReloadAndRefreshesExpectedRevisionBeforeSavingAgain() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val edited = reduceSettingsRoute(
            SettingsRouteState.ready(snapshot),
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saving = reduceSettingsRoute(edited.state, SettingsRouteIntent.Save)
        val effect = saving.effect as SettingsRouteEffect.Save
        val conflict = reduceSettingsRoute(
            saving.state,
            SettingsRouteIntent.SaveFailed(
                effect.generation,
                SettingsRouteSaveFailure.Conflict(expectedRevision = 4L, actualRevision = 5L),
            ),
        ).state

        assertTrue(settingsFeedbackOffersReload(conflict.feedback))
        assertTrue(settingsFeedbackOffersReload(SettingsRouteFeedback.Uncertain("unconfirmed")))
        val reloading = reduceSettingsRoute(conflict, SettingsRouteIntent.RetryLoad)
        val load = reloading.effect as SettingsRouteEffect.Load
        val refreshed = SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 31, false, 5L)
        val ready = reduceSettingsRoute(
            reloading.state,
            SettingsRouteIntent.LoadSucceeded(load.generation, refreshed),
        ).state
        assertEquals(SettingsRouteFeedback.Idle, ready.feedback)
        assertEquals(5L, ready.draft?.baseRevision)

        val editedAgain = reduceSettingsRoute(
            ready,
            SettingsRouteIntent.SetTheme(SettingsRouteTheme.DARK),
        )
        val saveAgain = reduceSettingsRoute(editedAgain.state, SettingsRouteIntent.Save)
        assertEquals(5L, (saveAgain.effect as SettingsRouteEffect.Save).request.expectedRevision)
    }

    @Test
    fun staleLoadCannotJumpTheSettingsRouteAndVersionIsAStableRootContract() {
        val initial = SettingsRouteState.initial()
        val firstLoad = reduceSettingsRoute(initial, SettingsRouteIntent.RetryLoad)
        val firstReady = reduceSettingsRoute(
            firstLoad.state,
            SettingsRouteIntent.LoadSucceeded(firstLoad.state.requestGeneration, SettingsRouteSnapshot(SettingsRouteTheme.LIGHT, 1, false, 1L)),
        )
        assertEquals(firstLoad.state.requestGeneration, firstReady.state.requestGeneration)

        val secondLoad = reduceSettingsRoute(firstReady.state, SettingsRouteIntent.RetryLoad)
        val secondReady = reduceSettingsRoute(
            secondLoad.state,
            SettingsRouteIntent.LoadSucceeded(secondLoad.state.requestGeneration, SettingsRouteSnapshot(SettingsRouteTheme.DARK, 2, true, 2L)),
        )
        val stale = reduceSettingsRoute(
            secondReady.state,
            SettingsRouteIntent.LoadSucceeded(firstLoad.state.requestGeneration, SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 3, false, 3L)),
        )
        assertEquals(secondReady.state, stale.state)
        assertEquals("OpenLess 0.1.0", SETTINGS_ROUTE_VERSION)
    }

    @Test
    fun inputRowsExposeDistinctSearchableKeyboardDestinations() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        val sections = settingsRouteSearchSections(snapshot, "", chinese = true)
        assertEquals(listOf("keyboard", "schemes", "layout", "feedback", "typing"), sections.input.map { it.id })
        assertEquals(listOf("输入方案与词库", "外观与布局", "按键反馈与手势", "打字习惯"), sections.input.drop(1).map { it.title })
        assertEquals(listOf("voice"), sections.speech.map { it.id })
        assertEquals(listOf("hardware", "computer"), sections.devices.map { it.id })
        assertEquals(listOf("外接键盘", "连接电脑"), sections.devices.map { it.title })
        assertEquals(SettingsRowDestination.Computer, settingsRouteSearchSections(snapshot, "配对").devices.single().destination)
        assertEquals(SettingsRowDestination.Schemes, settingsRouteSearchSections(snapshot, "词库").input.single().destination)
        assertEquals(SettingsRowDestination.Layout, settingsRouteSearchSections(snapshot, "layout", chinese = true).input.single().destination)
    }

    @Test
    fun groupedOrderPlacesHighFrequencyFirstAndDiagnosticsLastWithBilingualSearch() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        // Group order: keyboard high-frequency, then speech/polishing, then devices/remote.
        val all = settingsRouteSearchSections(snapshot, "", chinese = true)
        assertEquals(listOf("keyboard", "schemes", "layout", "feedback", "typing"), all.input.map { it.id })
        assertEquals(listOf("voice"), all.speech.map { it.id })
        assertEquals(listOf("hardware", "computer"), all.devices.map { it.id })
        // Retention/debug (diagnostics-adjacent) are still searchable and last in UI order.
        assertEquals(listOf("retention", "debug-audio"), all.retention.map { it.id })
        // Chinese and English keywords both hit high-frequency, device/remote and diagnostics rows.
        val queries = mapOf(
            "词库" to "schemes", "dictionary" to "schemes",
            "润色" to "voice", "polishing" to "voice", "翻译" to "voice", "translation" to "voice",
            "外接键盘" to "hardware", "external keyboard" to "hardware",
            "连接电脑" to "computer", "connect to computer" to "computer", "配对" to "computer", "remote" to "computer",
            "保留天数" to "retention", "retention" to "retention",
            "调试音频" to "debug-audio", "debug audio" to "debug-audio",
        )
        for (chinese in listOf(true, false)) for ((query, id) in queries) {
            val s = settingsRouteSearchSections(snapshot, query, chinese = chinese)
            val found = (s.input + s.speech + s.devices + s.retention + s.appearance + s.about).map { it.id }
            assertTrue("$query (chinese=$chinese) should hit $id in $found", id in found)
        }
    }

    @Test
    fun localizedSearchDoesNotShowTrialOrEmptyHintForUnrelatedSections() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)
        fun search(q: String) = settingsRouteSearchSections(snapshot, q, chinese = true)
        assertTrue(search("").showTrial)
        assertTrue(search(" 试打 ").hasVisibleSections)
        assertTrue(search("试打").showTrial)
        assertFalse(search("隐私").showTrial)
        assertFalse(search("隐私").showSave)
        assertTrue(search("主题").showSave)
        assertTrue(search("主题").retention.isEmpty())
        assertTrue(search("历史").showSave)
        assertEquals("跟随系统", SettingsRouteTheme.SYSTEM.displayName(true))
        assertEquals("Dark", SettingsRouteTheme.DARK.displayName(false))
        assertEquals("隐私与数据", search("privacy").about.single().title)
        assertEquals("retention", search("历史").retention.single().id)
        assertEquals("feedback", search("震动").input.single().id)
        assertEquals("computer", search("配对").devices.single().id)
        assertFalse(search("无匹配项目").hasVisibleSections)
    }

    @Test
    fun searchSectionsUseDisplayedValuesForVisibilityAndEmptyState() {
        val snapshot = SettingsRouteSnapshot(SettingsRouteTheme.SYSTEM, 30, false, 4L)

        val appearance = settingsRouteSearchSections(snapshot, "System")
        assertTrue(appearance.appearance.isNotEmpty())
        assertTrue(appearance.hasVisibleSections)

        val retention = settingsRouteSearchSections(snapshot, "retention")
        assertTrue(retention.retention.isNotEmpty())
        assertTrue(retention.hasVisibleSections)
    }

    @Test
    fun routeSourceUsesLiquidSearchSectionsAndFullDockClearanceWithoutPlatformAccess() {
        val source = locateRouteRoot().resolve("settings/SettingsRoute.kt").readText()
        assertTrue(source.contains("OpenLessSearchField"))
        assertTrue(source.contains("Typing & keyboard") && source.contains("输入习惯与键盘功能"))
        assertTrue(source.contains("Speech, polishing and translation") && source.contains("语音、润色与翻译"))
        assertTrue(source.contains("Devices & remote") && source.contains("设备与远程"))
        assertTrue(source.contains("Privacy & help") && source.contains("隐私与帮助"))
        assertTrue(source.contains("if (matchedSections.showTrial)"))
        assertTrue(source.contains("SETTINGS_ROUTE_VERSION"))
        assertTrue(source.contains("dockClearance"))
        assertTrue(source.contains("settingsFeedbackOffersReload(feedback)"))
        assertTrue(source.contains("SettingsRouteIntent.RetryLoad"))
        assertTrue(!source.contains("android.content.Context"))
        assertTrue(!source.contains("Activity"))
        assertTrue(!source.contains("JNI"))
    }

    private fun locateRouteRoot(): Path {
        val cwd = Path.of(System.getProperty("user.dir")).toAbsolutePath().normalize()
        return generateSequence(cwd) { it.parent }
            .map { it.resolve("app/src/main/java/com/openless/app/mainui/compose/routes") }
            .firstOrNull { Files.isDirectory(it) }
            ?: error("Cannot locate route source root from $cwd")
    }
}
