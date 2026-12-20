package com.openless.app

import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import java.util.concurrent.TimeUnit

/** Regression coverage for PR #1513: ordinary nine-key digit drafts are a
 *  code, never host-visible output; Enter/Space/finishComposing must commit a
 *  Han candidate when one exists and otherwise drop the digit draft. */
class ImeT9DigitCommitTest {
    @Before fun load() {
        val library = System.getenv("IME_LIVE_JNI_LIBRARY")
        assumeTrue(!library.isNullOrEmpty())
        System.load(requireNotNull(library))
    }

    @Test fun nineKeyEnterCommitsHanNeverRawDigits() {
        val h = ImeLiveSessionTest.Harness(pro = "{\"t9\":true}", predictions = false)
        try {
            h.model.input("64426")
            val rows = h.settledView { it.second.any { r -> r.text == "你好" } }.second
            assertFalse("raw digit row must not be exposed", rows.any { it.id == "0" && it.text == "64426" })
            h.model.commitRaw()
            h.settledView { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("你好", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun nineKeyEnterWithoutAnyCandidateNeverCommitsDigits() {
        val h = ImeLiveSessionTest.Harness(pro = "{\"t9\":true}", predictions = false)
        try {
            h.model.input("22222")
            val rows = h.settledView { it.first == "22222" }.second
            assertFalse("raw digit row must not be offered", rows.any { it.text == "22222" && it.id == "0" })
            h.model.commitRaw()
            h.settledView { it.first.isEmpty() }
            assertEquals(0, h.editor.writes)
            assertEquals("", h.editor.text)
            assertFalse(h.model.hasDraft())
        } finally { h.model.close() }
    }

    @Test fun nineKeySpaceCommitsHan() {
        val h = ImeLiveSessionTest.Harness(pro = "{\"t9\":true}", predictions = false)
        try {
            h.model.input("64426")
            val rows = h.settledView { it.second.any { r -> r.text == "你好" } }.second
            assertFalse("raw digit string must not be a candidate", rows.any { it.text == "64426" })
            h.model.space()
            h.settledView { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("你好", h.editor.text)
        } finally { h.model.close() }
    }

    @Test fun nineKeyFinishForSwitchDropsUnmatchedDigits() {
        val h = ImeLiveSessionTest.Harness(pro = "{\"t9\":true}", predictions = false)
        try {
            h.model.input("22222")
            h.settledView { it.first == "22222" }
            assertTrue(h.model.finishPinyinForSwitch().get(5, TimeUnit.SECONDS))
            assertEquals(0, h.editor.writes)
            assertEquals("", h.editor.text)
            assertFalse(h.model.hasDraft())
        } finally { h.model.close() }
    }

    @Test fun literalNumericPadDigitsStillCommit() {
        val h = ImeLiveSessionTest.Harness(pro = "{\"t9\":true}", predictions = false)
        try {
            h.model.input("6", literalDecimal = true)
            h.model.input("4", literalDecimal = true)
            val rows = h.settledView { it.first == "64" }.second
            assertTrue("literal digits remain committable", rows.any { it.text == "64" })
            h.model.commitRaw()
            h.settledView { h.editor.writes == 1 && it.first.isEmpty() }
            assertEquals("64", h.editor.text)
        } finally { h.model.close() }
    }
}
