package com.openless.app

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

class ImeDebugTraceTest {
    @get:Rule val temp = TemporaryFolder()

    private val timestamp = 1_700_000_000_000L
    private val fixtures = mutableListOf<Fixture>()

    private class Fixture(
        val directory: File,
        val store: ImeDebugTraceStore,
        val core: ImeDebugTraceCore,
    )

    private fun fixture(
        maxBytes: Int = ImeDebugTrace.MAX_BYTES,
        maxFiles: Int = ImeDebugTrace.MAX_FILES,
        maxPending: Int = ImeDebugTrace.MAX_PENDING,
        beforeWrite: (() -> Unit)? = null,
    ): Fixture {
        val directory = temp.newFolder()
        val store = ImeDebugTraceStore(
            directory, maxBytes, maxFiles, maxPending,
            ImeDebugTrace.FILE_NAME, "openless-ime-trace-test", beforeWrite,
        )
        val core = ImeDebugTraceCore(store) { timestamp }
        return Fixture(directory, store, core).also { fixtures += it }
    }

    @After fun closeFixtures() {
        fixtures.forEach { it.store.close() }
    }

    private fun suffixOf(file: File): Int =
        if (file.name == ImeDebugTrace.FILE_NAME) -1
        else file.name.substringAfterLast('.').toIntOrNull() ?: -2

    /** Oldest rolling file first, newest (base) file last. */
    private fun rolling(fixture: Fixture): List<File> =
        fixture.directory.listFiles().orEmpty().sortedByDescending(::suffixOf)

    private fun lines(fixture: Fixture): List<String> = rolling(fixture).flatMap { it.readLines() }

    @Test fun debugBuildsRequireOptInAndReleaseBuildsStayOff() {
        assertFalse(ImeDebugTrace.allowsTrace(debugBuild = true))
        assertFalse(ImeDebugTrace.allowsTrace(requested = true, debugBuild = false))
        assertTrue(ImeDebugTrace.allowsTrace(requested = true, debugBuild = true))
        assertFalse(ImeDebugTrace.allowsTrace(requested = false, debugBuild = true))
        assertFalse(ImeDebugTrace.allowsTrace(debugBuild = false))
        assertFalse(ImeDebugTrace.allowsTrace(requested = false, debugBuild = false))
    }

    @Test fun disabledCoreNeverWritesOrSamples() {
        val core = ImeDebugTraceCore(store = null)
        assertFalse(core.isEnabled)
        assertFalse(core.hostField(0x1, 0, "com.tencent.mm"))
        assertFalse(core.isSampling)
        assertFalse(core.pinyinMenu("nihao", listOf("你好"), hasNext = false))
        assertFalse(core.candidatePick(0, "rime-local", 1))
        assertFalse(core.record(ImeDebugTrace.Event.SESSION, mapOf(ImeDebugTrace.Field.SCHEMA to 1L)))
        assertFalse(core.flush())
    }

    @Test fun onlyOrdinaryLearningTextFieldsAreSampled() {
        assertTrue(ImeDebugTrace.samplesField(0x1, 0, null))
        assertTrue(ImeDebugTrace.samplesField(0x1, 0, "com.tencent.mm"))
        assertTrue(ImeDebugTrace.samplesField(0x20001, 0, "org.telegram.messenger"))
        assertTrue(ImeDebugTrace.samplesField(0x10001, 0, null))
        for (input in listOf(0x81, 0xe1, 0x91, 0x12, 0x0, 0x2, 0x3, 0x4)) {
            assertFalse(Integer.toHexString(input), ImeDebugTrace.samplesField(input, 0, "com.tencent.mm"))
        }
        assertFalse(ImeDebugTrace.samplesField(0x1, 0x1000000, "com.tencent.mm"))
        for (name in listOf("com.x8bit.bitwarden", "com.termux", "com.agilebits.onepassword")) {
            assertFalse(name, ImeDebugTrace.samplesField(0x1, 0, name))
        }
    }

    @Test fun fieldEventStoresClassificationButNoPackageOrSceneText() {
        val f = fixture()
        assertFalse(f.core.hostField(0x81, 0, "com.x8bit.bitwarden", scene = "chat"))
        assertFalse(f.core.hostField(0x1, 0x1000000, "com.tencent.mm"))
        assertFalse(f.core.isSampling)
        assertTrue(f.core.hostField(0x1, 0, "com.tencent.mm", scene = "unlisted-scene"))
        assertTrue(f.core.isSampling)
        assertTrue(f.core.pinyinMenu("ni", listOf("你"), hasNext = false))
        assertTrue(f.store.flush(2_000))

        val text = lines(f).joinToString("\n")
        assertTrue(text.startsWith("1|"))
        for (field in listOf(
            "INPUT_CLASS=1", "PASSWORD=1", "SENSITIVE_PACKAGE=1",
            "NO_PERSONALIZED_LEARNING=1", "ELIGIBLE=0", "ELIGIBLE=1", "SCENE=1", "SCENE=0",
        )) assertTrue(field, text.contains(field))
        for (secret in listOf("bitwarden", "com.tencent.mm", "unlisted-scene", "ni", "你")) {
            assertFalse(secret, text.contains(secret))
        }
    }

    @Test fun pinyinMenuAndPickStoreOnlyCounts() {
        val f = fixture()
        assertTrue(f.core.hostField(0x1, 0, null))
        val composition = "nihao"
        val rows = listOf("你好", "世界", "nǐhǎo", "hello")
        val sources = listOf("rime-local", "rime-cloud", "rime-prediction", "secret-source")
        assertTrue(f.core.pinyinMenu(composition, rows, hasNext = true, sources = sources, elapsedMs = 7))
        assertTrue(f.core.candidatePick(2, "actor:l2", rows.size, page = 1))
        assertTrue(f.store.flush(2_000))

        val stored = lines(f)
        val menu = stored.single { it.contains("|PINYIN_MENU|") }
        assertTrue(menu.startsWith("1|$timestamp|PINYIN_MENU|"))
        for (field in listOf(
            "COMPOSITION_CHARS=5", "CANDIDATE_ROWS=4", "DISTINCT_ROWS=4", "MULTI_CHAR_ROWS=4",
            "MAX_ROW_CHARS=5", "HAS_NEXT=1", "ELAPSED_MS=7", "SOURCE_LOCAL=1", "SOURCE_CLOUD=1",
            "SOURCE_CORRECTION=0", "SOURCE_PREDICTION=1", "SOURCE_ACTOR=0", "SOURCE_OTHER=1",
        )) assertTrue(field, menu.contains("|$field"))

        val pick = stored.single { it.contains("|CANDIDATE_PICK|") }
        for (field in listOf("ROW=2", "SOURCE_CLASS=5", "CANDIDATE_ROWS=4", "PAGE=1")) {
            assertTrue(field, pick.contains("|$field"))
        }
        val text = stored.joinToString("\n")
        for (secret in listOf(composition, "你好", "世界", "nǐhǎo", "hello", "secret-source", "actor", "rime-")) {
            assertFalse(secret, text.contains(secret))
        }
    }

    @Test fun candidateDisabledWhileNotSampling() {
        val f = fixture()
        assertFalse(f.core.pinyinMenu("ni", listOf("你"), hasNext = false))
        assertFalse(f.core.candidatePick(0, "rime-local", 1))
        assertTrue(f.core.hostField(0x1, 0, null))
        assertTrue(f.core.pinyinMenu("ni", listOf("你"), hasNext = false))
        assertTrue(f.core.candidatePick(0, "rime-local", 1))
        assertFalse(f.core.hostField(0x81, 0, null))
        assertFalse(f.core.pinyinMenu("ni", listOf("你"), hasNext = false))
        assertFalse(f.core.candidatePick(0, "rime-local", 1))
        assertTrue(f.store.flush(2_000))
        assertEquals(1, lines(f).count { it.contains("|PINYIN_MENU|") })
        assertEquals(1, lines(f).count { it.contains("|CANDIDATE_PICK|") })
    }

    @Test fun eachEventWritesOnlyItsOwnFields() {
        val f = fixture()
        assertTrue(f.core.record(ImeDebugTrace.Event.SESSION, mapOf(
            ImeDebugTrace.Field.SCHEMA to 1L,
            ImeDebugTrace.Field.COMPOSITION_CHARS to 9L,
            ImeDebugTrace.Field.ELAPSED_MS to 3L,
        )))
        assertTrue(f.store.flush(2_000))
        assertEquals("1|$timestamp|SESSION|SCHEMA=1", lines(f).single())
    }

    @Test fun menuWithoutSourcesOmitsSourceCounts() {
        val f = fixture()
        assertTrue(f.core.hostField(0x1, 0, null))
        assertTrue(f.core.pinyinMenu("ni", listOf("你"), hasNext = false))
        assertTrue(f.store.flush(2_000))
        val menu = lines(f).single { it.contains("|PINYIN_MENU|") }
        assertFalse(menu.contains("SOURCE_LOCAL"))
        assertTrue(menu.contains("|COMPOSITION_CHARS=2"))
    }

    @Test fun pinyinSegmentRecordsLocalAndEngineSplits() {
        val f = fixture()
        assertTrue(f.core.hostField(0x1, 0, null))
        assertTrue(f.core.pinyinSegment("nihao", "ni hao"))
        assertTrue(f.store.flush(2_000))
        val line = lines(f).single { it.contains("|PINYIN_SEGMENT|") }
        for (field in listOf(
            "INPUT_CHARS=5", "SPELLING=nihao", "DISPLAY_SYLLABLES=ni hao",
            "ENGINE_SYLLABLES=ni hao", "SYLLABLE_COUNT=2", "COMPLETE=1",
        )) assertTrue(field, line.contains("|$field"))
    }

    @Test fun pinyinSegmentRejectsNonPinyinOversizeAndSensitiveFields() {
        val f = fixture()
        assertTrue(f.core.hostField(0x1, 0, null))
        for (raw in listOf("Nihao", "hello world", "你好", "ni-hao", "x".repeat(65), "")) {
            assertFalse(raw, f.core.pinyinSegment(raw))
        }
        assertTrue(f.store.flush(2_000))
        assertTrue(lines(f).none { it.contains("|PINYIN_SEGMENT|") })

        assertFalse(f.core.hostField(0x81, 0, "com.x8bit.bitwarden"))
        assertFalse(f.core.pinyinSegment("nihao"))
        assertFalse(f.core.candidateConsumption(5, listOf(5)))
        assertTrue(f.store.flush(2_000))
        assertTrue(lines(f).none { it.contains("|PINYIN_SEGMENT|") })
        assertTrue(lines(f).none { it.contains("|CANDIDATE_CONSUME|") })
    }

    @Test fun engineTextOutsideThePinyinTailIsNeverWritten() {
        val f = fixture()
        assertTrue(f.core.hostField(0x1, 0, null))
        assertTrue(f.core.pinyinSegment("nihao", "你好"))
        assertTrue(f.store.flush(2_000))
        val line = lines(f).single { it.contains("|PINYIN_SEGMENT|") }
        assertTrue(line.contains("|DISPLAY_SYLLABLES=ni hao"))
        assertFalse(line.contains("ENGINE_SYLLABLES"))
        assertFalse(line.contains("你好"))
    }

    @Test fun candidateConsumptionCountsFullPartialAndMissing() {
        val f = fixture()
        assertTrue(f.core.hostField(0x1, 0, null))
        assertTrue(f.core.candidateConsumption(5, listOf(5, 3, 5, -1, 7)))
        assertTrue(f.core.candidatePick(2, "actor:l2", 5, page = 1, consumeEnd = 4))
        assertTrue(f.store.flush(2_000))
        val consume = lines(f).single { it.contains("|CANDIDATE_CONSUME|") }
        for (field in listOf(
            "INPUT_CHARS=5", "CANDIDATE_ROWS=5", "CONSUME_FULL=2", "CONSUME_PARTIAL=1",
            "CONSUME_MISSING=2", "CONSUME_MIN=3", "CONSUME_MAX=5",
        )) assertTrue(field, consume.contains("|$field"))
        val pick = lines(f).single { it.contains("|CANDIDATE_PICK|") }
        assertTrue(pick.contains("|CONSUMED=4"))
    }

    @Test fun rollingStoreKeepsBoundedFilesAndDropsOldest() {
        val f = fixture(maxBytes = 100, maxFiles = 3)
        val payload = (0 until 12).map { "L" + it.toString().padStart(3, '0') + "-".repeat(20) }
        for (line in payload) assertTrue(f.store.offer(line))
        assertTrue(f.store.flush(2_000))

        val files = rolling(f)
        assertEquals(listOf("$fileName.2", "$fileName.1", fileName), files.map { it.name })
        assertTrue(files.all { it.length() <= 100L })
        assertEquals(payload.subList(0, 4), files[0].readLines())
        assertEquals(payload.subList(4, 8), files[1].readLines())
        assertEquals(payload.subList(8, 12), files[2].readLines())
    }

    @Test fun fullQueueDropsTheNewestRecordWithoutBlocking() {
        val entered = CountDownLatch(1)
        val release = CountDownLatch(1)
        val blocked = AtomicBoolean(false)
        val f = fixture(maxBytes = 4 * 1024, maxFiles = 2, maxPending = 2, beforeWrite = {
            if (blocked.compareAndSet(false, true)) {
                entered.countDown()
                release.await(2, TimeUnit.SECONDS)
            }
        })
        assertTrue(f.store.offer("first"))
        assertTrue("writer never reached the hook", entered.await(2, TimeUnit.SECONDS))
        assertTrue(f.store.offer("second"))
        assertTrue(f.store.offer("third"))
        assertFalse(f.store.offer("fourth"))
        assertEquals(1L, f.store.droppedCount)
        release.countDown()
        assertTrue(f.store.flush(2_000))
        assertEquals(listOf("first", "second", "third"), lines(f))
        assertEquals(3L, f.store.acceptedCount)
    }

    @Test fun recordsThatCannotFitOneFileAreSkipped() {
        val f = fixture(maxBytes = 64, maxFiles = 2)
        assertTrue(f.store.offer("x".repeat(100)))
        assertTrue(f.store.flush(2_000))
        assertEquals(1L, f.store.skippedCount)
        assertTrue(lines(f).isEmpty())
        assertFalse(File(f.directory, ImeDebugTrace.FILE_NAME).exists())
    }

    @Test fun closedStoreRejectsLateRecords() {
        val f = fixture()
        f.store.close()
        assertFalse(f.store.offer("late"))
        f.store.close()
    }

    private val fileName: String get() = ImeDebugTrace.FILE_NAME
}
