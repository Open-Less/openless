package com.openless.app

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.core.app.ActivityScenario
import org.junit.Assert.*
import org.junit.Test
import org.junit.Before
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class RimeEngineIntegrationTest {
    @Before fun keepDictionaryTestsOffline() {
        InstrumentationRegistry.getInstrumentation().targetContext
            .getSharedPreferences("openless_ime_ui", android.content.Context.MODE_PRIVATE)
            .edit().putBoolean("public_dictionary_updates", false).commit()
    }
    /** Explicit opt-in only: downloads 384 MB from the real official Release on the device. */
    @Test fun wanxiangOfficialDownloadInstallDecodeDelete() {
        org.junit.Assume.assumeTrue(InstrumentationRegistry.getArguments().getString("wanxiang_download") == "true")
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val manager = WanxiangModels.get(context)
        fun awaitIdle() {
            val deadline = System.nanoTime() + TimeUnit.MINUTES.toNanos(5)
            while (manager.state.phase in setOf(WanxiangModelDownload.Phase.CHECKING, WanxiangModelDownload.Phase.DOWNLOADING,
                    WanxiangModelDownload.Phase.INSTALLING, WanxiangModelDownload.Phase.DELETING)) {
                check(System.nanoTime() < deadline) { "Model operation timed out: ${manager.state}" }
                Thread.sleep(100)
            }
        }
        awaitIdle()
        org.junit.Assume.assumeFalse("Do not delete an existing user's model", manager.state.installed)
        val decoder = ImeLiveRimeDecoder(context)
        try {
            manager.download(); awaitIdle()
            assertEquals(manager.state.toString(), WanxiangModelDownload.Phase.INSTALLED, manager.state.phase)
            val store = WanxiangModels.store(context)
            assertTrue(store.valid())
            assertTrue(decoder.decode("nihao").get(30, TimeUnit.SECONDS).contains("你好"))
            manager.delete(); awaitIdle()
            assertEquals(WanxiangModelDownload.Phase.ABSENT, manager.state.phase)
            assertFalse(store.model.exists())
            assertTrue(decoder.decode("nihao").get(30, TimeUnit.SECONDS).contains("你好"))
        } finally {
            if (manager.state.installed) { manager.delete(); awaitIdle() }
            decoder.close()
        }
    }

    @Test fun modelReloadRecreatesLiveSessionsAndKeepsBaseInputAvailable() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val decoder = ImeLiveRimeDecoder(context)
        try {
            assertTrue(decoder.decode("nihao").get(30, TimeUnit.SECONDS).contains("你好"))
            repeat(2) {
                val generation = OpenLessRime.sessionGeneration
                OpenLessRime.changeWanxiangModel(context) {} // Reload without changing the user's model.
                assertTrue(OpenLessRime.sessionGeneration > generation)
                assertTrue(decoder.decode("nihao").get(30, TimeUnit.SECONDS).contains("你好"))
            }
        } finally { decoder.close() }
    }

    @Test fun liveFullPinyinDecodesBundledInitialOnlyPhrases() {
        val decoder = ImeLiveRimeDecoder(InstrumentationRegistry.getInstrumentation().targetContext)
        try {
            assertTrue(decoder.decode("hspg").get(30, TimeUnit.SECONDS).contains("红烧排骨"))
            assertTrue(decoder.decode("zgr").get(30, TimeUnit.SECONDS).contains("中国人"))
        } finally { decoder.close() }
    }

    @Test fun liveFullPinyinFallsBackWithoutConfirmingUndecodableTail() {
        val decoder = ImeLiveRimeDecoder(InstrumentationRegistry.getInstrumentation().targetContext)
        try {
            val raw = "ni'vvv"
            val whole = decoder.decode(raw).get(30, TimeUnit.SECONDS)
            assertFalse(whole.any { it.startsWith("你") && it.endsWith("vvv") })
            val prefix = ImePinyinRecall.fallback(raw, listOf(whole), { true }, decoder::decodePrefix)
                .get(30, TimeUnit.SECONDS) ?: error("No single-character fallback")
            assertEquals(3, prefix.consumeEnd)
            assertTrue(prefix.characters.contains("你"))
            assertTrue(prefix.characters.all { it.length == 1 })
        } finally { decoder.close() }
    }

    @Test fun bundledPredictionDbFindsSimplifiedContinuationByContextSuffix() {
        OpenLessRime.initialize(InstrumentationRegistry.getInstrumentation().targetContext)
        val rows = OpenLessRime.request("predict", "", "今天天气").getJSONArray("candidates")
        assertTrue((0 until rows.length()).any { rows.getString(it) == "预报" })
    }

    @Test fun predictionUsesBoundedSuffixWithoutChangingPrivateComposition() {
        OpenLessRime.initialize(InstrumentationRegistry.getInstrumentation().targetContext)
        val session = OpenLessRime.request("create", "", "private").getString("session")
        try {
            typePinyin(session, "nihao")
            val before = OpenLessRime.request("state", session)
            for (context in listOf("", "###")) {
                assertEquals(0, OpenLessRime.request("predict", "", context).getJSONArray("candidates").length())
            }
            val rows = OpenLessRime.request("predict", "", "中".repeat(50) + "今天天气").getJSONArray("candidates")
            assertTrue(rows.length() in 1..32)
            assertTrue((0 until rows.length()).any { rows.getString(it) == "预报" })
            val after = OpenLessRime.request("state", session)
            for (key in listOf("revision", "input", "preedit", "commit")) assertEquals(before.get(key), after.get(key))
        } finally { OpenLessRime.request("destroy", session) }
    }

    @Test fun externalCandidateUsesRevisionAndPendingCommitContract() {
        OpenLessRime.initialize(InstrumentationRegistry.getInstrumentation().targetContext)
        val session = OpenLessRime.request("create", "", "private").getString("session")
        try {
            val state = typePinyin(session, "nihao")
            val revision = state.getLong("revision")
            try {
                OpenLessRime.request("external", session, "${revision - 1}@你好世界")
                fail("A cloud reply from an obsolete composition must be rejected")
            } catch (_: IllegalStateException) {}
            val selected = OpenLessRime.request("external", session, "$revision@你好世界")
            assertEquals("你好世界", selected.getString("commit"))
            assertEquals("", selected.getString("input"))
            assertEquals("你好世界", OpenLessRime.request("state", session).getString("commit"))
            assertEquals("", OpenLessRime.request("ack", session).getString("commit"))
        } finally { OpenLessRime.request("destroy", session) }
    }
    @Test fun candidatesDeletionStaleSelectionAndCommitAcknowledgement() {
        OpenLessRime.initialize(InstrumentationRegistry.getInstrumentation().targetContext)
        var state = OpenLessRime.request("create", "", "private")
        val session = state.getString("session")
        try {
            for (letter in "nihao") state = OpenLessRime.request("key", session, letter.code.toString())
            val oldRevision = state.getLong("revision")
            state = OpenLessRime.request("key", session, "65288")
            assertEquals("niha", state.getString("input"))
            try {
                OpenLessRime.request("select", session, "0@$oldRevision")
                fail("Old candidate must be rejected")
            } catch (_: IllegalStateException) {}
            state = OpenLessRime.request("key", session, "111")
            val candidates = state.getJSONArray("candidates")
            val index = (0 until candidates.length()).first { candidates.getString(it) == "你好" }
            state = OpenLessRime.request("select", session, "$index@${state.getLong("revision")}")
            assertEquals("你好", state.getString("commit"))
            assertEquals("你好", OpenLessRime.request("state", session).getString("commit"))
            assertEquals("", OpenLessRime.request("ack", session).getString("commit"))
            state = OpenLessRime.request("clear", session)
            assertEquals("", state.getString("input"))
            for (letter in "nihao") state = OpenLessRime.request("key", session, letter.code.toString())
            assertEquals("你好", OpenLessRime.request("key", session, "32").getString("commit"))
            OpenLessRime.request("ack", session)
        } finally { OpenLessRime.request("destroy", session) }
        try {
            OpenLessRime.request("state", session)
            fail("Destroyed session must be rejected")
        } catch (_: IllegalStateException) {}
    }
    @Test fun observingAndExpandingCandidatesPreservesSelectionAndNativeOrder() {
        OpenLessRime.initialize(InstrumentationRegistry.getInstrumentation().targetContext)
        val session = OpenLessRime.request("create", "", "private").getString("session")
        try {
            var state = OpenLessRime.request("state", session)
            for (letter in "shi") state = OpenLessRime.request("key", session, letter.code.toString())
            val revision = state.getLong("revision")
            val firstPage = state.getJSONArray("candidates")
            val expanded = OpenLessRime.request("candidates", session)
            assertEquals(revision, expanded.getLong("revision"))
            assertEquals(revision, OpenLessRime.request("state", session).getLong("revision"))
            val rows = expanded.getJSONArray("candidates")
            assertTrue("Candidates beyond the first page must be available", rows.length() > firstPage.length())
            assertTrue(rows.length() <= 64)
            for (i in 0 until firstPage.length()) assertEquals(firstPage.getString(i), rows.getString(i))
            val index = firstPage.length()
            state = OpenLessRime.request("select_absolute", session, "$index@$revision")
            assertEquals(rows.getString(index), state.getString("commit"))
            OpenLessRime.request("ack", session)
        } finally { OpenLessRime.request("destroy", session) }
    }

    @Test fun rangedCandidatesDoNotChangeSpaceSelectionOrPage() {
        OpenLessRime.initialize(InstrumentationRegistry.getInstrumentation().targetContext)
        for (useSpace in listOf(true, false)) {
            val session = OpenLessRime.request("create", "", "private").getString("session")
            try {
                for (letter in "shi") OpenLessRime.request("key", session, letter.code.toString())
                val before = OpenLessRime.request("state", session)
                val revision = before.getLong("revision")
                val offset = before.getJSONArray("candidates").length()
                val range = OpenLessRime.request("candidates", session, "$offset@$revision")
                val rows = range.getJSONArray("candidates")
                assertTrue(rows.length() in 1..32)
                assertEquals(offset, range.getInt("candidateOffset"))
                assertEquals(revision, range.getLong("revision"))
                val after = OpenLessRime.request("state", session)
                assertEquals(before.getInt("page"), after.getInt("page"))
                assertEquals(before.getJSONArray("candidates").toString(), after.getJSONArray("candidates").toString())
                try {
                    OpenLessRime.request("candidates", session, "$offset@${revision - 1}")
                    fail("A range from an obsolete composition must be rejected")
                } catch (_: IllegalStateException) {}
                val selected = if (useSpace) OpenLessRime.request("key", session, "32")
                    else OpenLessRime.request("select_absolute", session, "$offset@$revision")
                assertEquals(if (useSpace) before.getJSONArray("candidates").getString(0) else rows.getString(0),
                    selected.getString("commit"))
                OpenLessRime.request("ack", session)
            } finally { OpenLessRime.request("destroy", session) }
        }
    }

    private fun typePinyin(session: String, input: String): org.json.JSONObject {
        for (letter in input) OpenLessRime.request("key", session, letter.code.toString())
        return OpenLessRime.request("candidates", session)
    }

    private fun choose(session: String, state: org.json.JSONObject, word: String): org.json.JSONObject {
        val rows = state.getJSONArray("candidates")
        val index = (0 until rows.length()).firstOrNull { rows.getString(it) == word }
        assertNotNull("Expected candidate $word", index)
        return OpenLessRime.request("select_absolute", session, "$index@${state.getLong("revision")}")
    }

    @Test fun nativeLearningSurvivesSessionRecreationAndPrivateSelectionsDoNotTrainIt() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        OpenLessRime.initialize(context)
        var session = OpenLessRime.request("create", "", "private").getString("session")
        val baseline: String
        try {
            val state = typePinyin(session, "ni")
            assertFalse(state.getBoolean("learning"))
            baseline = state.getJSONArray("candidates").getString(0)
        } finally { OpenLessRime.request("destroy", session) }
        assertNotEquals("Test needs a non-default candidate", "泥", baseline)
        repeat(6) {
            val created = OpenLessRime.request("create", "", "learning")
            assertTrue(created.getBoolean("learning"))
            session = created.getString("session")
            try {
                val state = choose(session, typePinyin(session, "ni"), "泥")
                assertEquals("泥", state.getString("commit"))
                OpenLessRime.request("ack", session)
            } finally { OpenLessRime.request("destroy", session) }
        }
        repeat(6) {
            session = OpenLessRime.request("create", "", "private").getString("session")
            try {
                val state = typePinyin(session, "ni")
                assertEquals(baseline, state.getJSONArray("candidates").getString(0))
                assertEquals("逆", choose(session, state, "逆").getString("commit"))
                OpenLessRime.request("ack", session)
            } finally { OpenLessRime.request("destroy", session) }
        }
        session = OpenLessRime.request("create", "", "learning").getString("session")
        try {
            assertEquals("泥", typePinyin(session, "ni").getJSONArray("candidates").getString(0))
        } finally { OpenLessRime.request("destroy", session) }
        val database = java.io.File(context.filesDir, "rime-user/pinyin_simp.userdb")
        assertTrue("Learning must be stored in the app's persistent profile", database.isDirectory)
        assertTrue(database.listFiles()?.any { it.length() > 0 } == true)
    }

    @Test fun selectingSeparateSyllablesLearnsANewPhrase() {
        OpenLessRime.initialize(InstrumentationRegistry.getInstrumentation().targetContext)
        repeat(3) {
            val session = OpenLessRime.request("create", "", "learning").getString("session")
            try {
                var state = typePinyin(session, "nihao")
                state = choose(session, state, "拟")
                assertEquals("", state.getString("commit"))
                state = OpenLessRime.request("candidates", session)
                state = choose(session, state, "蚝")
                assertEquals("拟蚝", state.getString("commit"))
                OpenLessRime.request("ack", session)
            } finally { OpenLessRime.request("destroy", session) }
        }
        val session = OpenLessRime.request("create", "", "learning").getString("session")
        try {
            val state = typePinyin(session, "nihao")
            assertEquals("拟蚝", state.getJSONArray("candidates").getString(0))
        } finally { OpenLessRime.request("destroy", session) }
        val privateSession = OpenLessRime.request("create", "", "private").getString("session")
        try {
            val rows = typePinyin(privateSession, "nihao").getJSONArray("candidates")
            assertFalse((0 until rows.length()).any { rows.getString(it) == "拟蚝" })
        } finally { OpenLessRime.request("destroy", privateSession) }
    }

    @Test fun userDictionaryExportsAndMergesSnapshots() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        OpenLessRime.initialize(context)
        repeat(3) {
            val session = OpenLessRime.request("create", "", "learning").getString("session")
            try {
                var state = typePinyin(session, "nihao")
                state = choose(session, state, "拟")
                state = choose(session, OpenLessRime.request("candidates", session), "蚝")
                assertEquals("拟蚝", state.getString("commit"))
                OpenLessRime.request("ack", session)
            } finally { OpenLessRime.request("destroy", session) }
        }
        val open = OpenLessRime.request("create", "", "learning").getString("session")
        val exported = java.io.File(context.cacheDir, "test-export-pinyin_simp.userdb.txt")
        val incoming = java.io.File(context.cacheDir, "test-import-pinyin_simp.userdb.txt")
        try {
            assertTrue(OpenLessRime.exportUserDictionary(context, exported))
            try {
                OpenLessRime.request("state", open)
                fail("Sessions must be closed by an export")
            } catch (_: IllegalStateException) {}
            val text = exported.readText()
            assertTrue(RimeUserDictionaryFile.entryCount(text) > 0)
            assertTrue(text.lines().any { it.split('\t').getOrNull(1) == "拟蚝" })
            val header = text.lines().filter { it.startsWith("#") }.joinToString("\n")
            fun importRow(row: String) {
                incoming.writeText("$header\n$row\n")
                OpenLessRime.importUserDictionary(context, incoming)
            }
            fun candidatesFor(input: String): List<String> {
                val session = OpenLessRime.request("create", "", "learning").getString("session")
                try {
                    val rows = typePinyin(session, input).getJSONArray("candidates")
                    return (0 until rows.length()).map { rows.getString(it) }
                } finally { OpenLessRime.request("destroy", session) }
            }
            assertFalse("No such word before the import", "抔掊" in candidatesFor("poupou"))
            try {
                importRow("pou pou \t抔掊\tc=9 d=9 t=1")
                assertTrue("Imported words become candidates", "抔掊" in candidatesFor("poupou"))
                assertTrue("Importing merges instead of replacing", "拟蚝" in candidatesFor("nihao"))
                importRow("pou pou \t抔掊\tc=-10 d=0 t=1")
                assertTrue("Importing a deletion marker must retain local words", "抔掊" in candidatesFor("poupou"))
            } finally {
                incoming.writeText("$header\npou pou \t抔掊\tc=-10 d=0 t=1\n")
                RimeTaskQueue.run { OpenLessRime.request("user_dict_import", "", incoming.absolutePath) }
            }
            assertFalse("The cleanup import deletes the word again", "抔掊" in candidatesFor("poupou"))
        } finally {
            exported.delete()
            incoming.delete()
        }
    }

    @Test fun fuzzyPinyinPatchIsDeployedAndRemoved() {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        OpenLessRime.initialize(context)
        fun candidatesFor(input: String): List<String> {
            val session = OpenLessRime.request("create", "", "private").getString("session")
            try {
                val rows = typePinyin(session, input).getJSONArray("candidates")
                return (0 until rows.length()).map { rows.getString(it) }
            } finally { OpenLessRime.request("destroy", session) }
        }
        assertFalse("知" in candidatesFor("zi"))
        try {
            OpenLessRime.applyFuzzyPinyin(context, setOf("zcs"))
            assertTrue("z = zh after the patch", "知" in candidatesFor("zi"))
        } finally {
            OpenLessRime.applyFuzzyPinyin(context, emptySet())
        }
        assertFalse(java.io.File(context.filesDir, "rime-user/openless_pinyin_private.custom.yaml").exists())
        assertFalse("知" in candidatesFor("zi"))
    }

    @Test fun controllerStartsANewSessionAfterSessionsWereClosed() = withController { controller, committed ->
        drain(controller) { for (letter in "ni") controller.appendLetter(letter) {} }
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        OpenLessRime.exportUserDictionary(context, java.io.File(context.cacheDir, "test-reset-pinyin_simp.userdb.txt").apply { deleteOnExit() })
        drain(controller) {
            for (letter in "nihao") controller.appendLetter(letter) {}
            controller.space {}
        }
        assertEquals("你好", committed.toString())
    }

    @Test fun exportRequestedDuringEditorDeliveryWaitsForAcknowledgement() = withController { controller, committed ->
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val caller = java.util.concurrent.Executors.newSingleThreadExecutor()
        val requested = CountDownLatch(1)
        val scratch = java.io.File(context.cacheDir, "test-in-flight-export.userdb.txt")
        var export: java.util.concurrent.Future<*>? = null
        try {
            drain(controller) {
                controller.bindCommit { text ->
                    committed.append(text)
                    if (export == null) {
                        export = caller.submit {
                            requested.countDown()
                            OpenLessRime.exportUserDictionary(context, scratch)
                        }
                    }
                    check(requested.await(5, TimeUnit.SECONDS))
                    true
                }
                for (letter in "nihao") controller.appendLetter(letter) {}
                controller.insertLiteral("!") {}
            }
            export!!.get(30, TimeUnit.SECONDS)
            drain(controller) { controller.refresh {} }
            assertEquals("你好!", committed.toString())
            assertTrue(controller.isEmpty())
        } finally {
            caller.shutdownNow()
            scratch.delete()
        }
    }

    @Test fun exportBetweenFailedEditorWriteAndRetryRetainsTextAndPunctuation() = withController { controller, committed ->
        val failed = CountDownLatch(1)
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val scratch = java.io.File(context.cacheDir, "test-failed-write-export.userdb.txt")
        try {
            InstrumentationRegistry.getInstrumentation().runOnMainSync {
                controller.bindCommit { failed.countDown(); false }
                for (letter in "nihao") controller.appendLetter(letter) {}
                controller.insertLiteral("!") {}
            }
            assertTrue(failed.await(30, TimeUnit.SECONDS))
            OpenLessRime.exportUserDictionary(context, scratch)
            drain(controller) {
                controller.bindCommit { committed.append(it); true }
                controller.refresh {}
            }
            assertEquals("你好!", committed.toString())
        } finally { scratch.delete() }
    }

    @Test fun exportChecklistSurvivesActivityRecreationWithoutAddingSensitiveSections() {
        val field = OpenLessKeyboardSettingsActivity::class.java.getDeclaredField("pendingExport").apply { isAccessible = true }
        val selected = setOf(KeyboardDataFile.Section.SETTINGS, KeyboardDataFile.Section.STROKE)
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val intent = android.content.Intent(context, OpenLessKeyboardSettingsActivity::class.java)
            .putExtra("legacy_keyboard_maintenance", true)
        assertNotNull("Keyboard settings must be registered in the target app", context.packageManager.resolveActivity(intent, 0))
        try {
            ActivityScenario.launch<OpenLessKeyboardSettingsActivity>(intent).use { scenario ->
                scenario.onActivity { activity ->
                    assertEquals(emptySet<KeyboardDataFile.Section>(), field.get(activity))
                    field.set(activity, selected)
                }
                scenario.recreate()
                scenario.onActivity { activity ->
                    assertEquals(selected, field.get(activity))
                    field.set(activity, emptySet<KeyboardDataFile.Section>())
                }
                scenario.recreate()
                scenario.onActivity { activity -> assertEquals(emptySet<KeyboardDataFile.Section>(), field.get(activity)) }
            }
        } finally {
            val worker = OpenLessKeyboardSettingsActivity::class.java.getDeclaredField("rimeWorker").apply { isAccessible = true }
                .get(null) as java.util.concurrent.ExecutorService
            worker.submit {}.get(30, TimeUnit.SECONDS)
        }
    }

    private fun withController(test: (RimePinyinController, StringBuilder) -> Unit) {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        OpenLessRime.initialize(instrumentation.targetContext)
        val controller = RimePinyinController(instrumentation.targetContext)
        val committed = StringBuilder()
        instrumentation.runOnMainSync { controller.bindCommit { committed.append(it); true } }
        try { test(controller, committed) }
        finally { instrumentation.runOnMainSync { controller.shutdown() } }
    }

    private fun drain(controller: RimePinyinController, actions: () -> Unit) {
        val done = CountDownLatch(1)
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            actions()
            controller.refresh { done.countDown() }
        }
        assertTrue("Input queue did not finish", done.await(30, TimeUnit.SECONDS))
    }

    @Test fun fastSpaceAndBackspaceUseQueuedCompositionRatherThanStaleUi() = withController { controller, committed ->
        val deletions = AtomicInteger()
        drain(controller) {
            for (letter in "nihao") controller.appendLetter(letter) {}
            controller.space {}
            controller.space {}
            controller.backspace({}, { deletions.incrementAndGet() })
        }
        assertEquals("你好 ", committed.toString())
        assertEquals(1, deletions.get())
        assertTrue(controller.isEmpty())
        drain(controller) {
            controller.appendLetter('n') {}
            controller.backspace({}, { deletions.incrementAndGet() })
        }
        assertEquals(1, deletions.get())
        assertTrue(controller.isEmpty())
    }

    @Test fun queuedEnterCommitsRawOnlyOnceThenUsesEditorAction() = withController { controller, committed ->
        val enters = AtomicInteger()
        drain(controller) {
            for (letter in "nihao") controller.appendLetter(letter) {}
            controller.commitRawInput({}, { enters.incrementAndGet() })
            controller.commitRawInput({}, { enters.incrementAndGet() })
        }
        assertEquals("nihao", committed.toString())
        assertEquals(1, enters.get())
        assertTrue(controller.isEmpty())
    }

    @Test fun pinyinCursorEditsInsideRawCompositionWithoutCommitting() = withController { controller, committed ->
        drain(controller) {
            for (letter in "nihao") controller.appendLetter(letter) {}
            controller.setCursor(2) {}
            controller.appendLetter('m') {}
        }
        assertEquals("nimhao", controller.currentEncoding())
        assertEquals("", committed.toString())
        drain(controller) {
            controller.backspace({}, {})
            controller.commitRawInput({}, {})
        }
        assertEquals("nihao", committed.toString())
        assertTrue(controller.isEmpty())
    }

    @Test fun refreshKeepsCompositionAndApostropheSeparatesSyllables() = withController { controller, committed ->
        drain(controller) {
            for (letter in "xi") controller.appendLetter(letter) {}
            controller.insertLiteral("'") {}
            for (letter in "an") controller.appendLetter(letter) {}
        }
        assertEquals("xi'an", controller.currentEncoding())
        assertEquals("", committed.toString())
        drain(controller) { controller.refresh {} }
        assertEquals("xi'an", controller.currentEncoding())
        drain(controller) { controller.selectCandidate("西安") {} }
        assertEquals("西安", committed.toString())
    }

    @Test fun failedCommitRetriesOnceWithoutLosingFollowingPunctuation() = withController { controller, committed ->
        val attempts = AtomicInteger()
        drain(controller) {
            controller.bindCommit { text ->
                if (attempts.incrementAndGet() == 1) false else { committed.append(text); true }
            }
            for (letter in "nihao") controller.appendLetter(letter) {}
            controller.insertLiteral("!") {}
        }
        assertEquals("你好!", committed.toString())
        assertEquals(3, attempts.get())
        drain(controller) { controller.refresh {} }
        assertEquals("你好!", committed.toString())
    }

    @Test fun clearingQueuedInputCannotWriteToNextEditor() = withController { controller, committed ->
        drain(controller) {
            for (letter in "nihao") controller.appendLetter(letter) {}
            controller.space {}
            controller.clear()
        }
        assertEquals("", committed.toString())
        assertTrue(controller.isEmpty())
    }

}
