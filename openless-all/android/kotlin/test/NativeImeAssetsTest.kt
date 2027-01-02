package com.openless.app

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class NativeImeAssetsTest {
    @get:Rule val temp = TemporaryFolder()
    private val models = setOf("char-3gram.olzhng1", "word-3gram.olzhng1", "native-lm-manifest.json")
    private val packaged = models + "base.olx"

    @Test fun warmStartDoesNotReopenAssetsButUpgradeAndTruncationRefreshThem() {
        val dir = temp.newFolder()
        fun stage(version: String) = NativeImeAssets.stage(dir, version, packaged, true) { "$version:$it".byteInputStream() }
        stage("first")
        NativeImeAssets.stage(dir, "first", packaged, true) { error("warm start opened $it") }
        stage("second")
        for (name in packaged) assertEquals("second:$name", File(dir, name).readText())
        File(dir, "base.olx").writeText("truncated")
        stage("second")
        assertEquals("second:base.olx", File(dir, "base.olx").readText())
    }

    @Test fun nonDebugOrIncompleteBundleCannotReuseDebugModels() {
        val dir = temp.newFolder()
        for (debug in listOf(false, true)) {
            NativeImeAssets.stage(dir, "one", packaged, true) { it.byteInputStream() }
            NativeImeAssets.stage(dir, "two", if (debug) packaged - "word-3gram.olzhng1" else packaged, debug) {
                assertEquals("base.olx", it)
                it.byteInputStream()
            }
            assertTrue(models.none { File(dir, it).exists() })
        }
    }
}
