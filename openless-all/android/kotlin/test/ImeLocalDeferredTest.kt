package com.openless.app

import android.os.Looper
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
@LooperMode(LooperMode.Mode.PAUSED)
class ImeLocalDeferredTest {
    @Test fun deferredBackspaceAndSecondEnterReachTheHostOnlyAfterThePendingBoundary() {
        for (last in listOf(ImeKeyAction.Backspace, ImeKeyAction.Enter)) {
            val worker = Executors.newSingleThreadExecutor()
            val events = mutableListOf<Any>()
            val session = ImeLocalChineseSession(RuntimeEnvironment.getApplication(), { "double" }, { null },
                dictionary = { error("missing") }, worker = worker, onUnhandled = { events.add(it) }) {
                events.add(it); ImePendingWrite.Outcome.APPLIED
            }
            try {
                session.handle(ImeKeyAction.Text("n"))
                session.handle(ImeKeyAction.Enter)
                session.handle(last)
                assertEquals("n", session.rawPinyin)
                worker.submit {}.get(5, TimeUnit.SECONDS)
                shadowOf(Looper.getMainLooper()).idle()
                assertEquals(listOf<Any>("n", last), events)
            } finally { session.close() }
        }
    }

    @Test fun editorResetDuringCommitDropsOldQueuedKeys() {
        val worker = Executors.newSingleThreadExecutor()
        val writes = mutableListOf<String>()
        lateinit var session: ImeLocalChineseSession
        session = ImeLocalChineseSession(RuntimeEnvironment.getApplication(), { "double" }, { null },
            dictionary = { error("missing") }, worker = worker) {
            writes.add(it)
            session.reset()
            ImePendingWrite.Outcome.UNKNOWN
        }
        try {
            session.handle(ImeKeyAction.Text("n"))
            session.handle(ImeKeyAction.Space)
            session.handle(ImeKeyAction.Text("。"))
            session.handle(ImeKeyAction.Text("h"))
            worker.submit {}.get(5, TimeUnit.SECONDS)
            shadowOf(Looper.getMainLooper()).idle()
            assertEquals(listOf("n"), writes)
            assertEquals("", session.rawPinyin)
        } finally { session.close() }
    }

    @Test fun retryOnlyDefiniteNonDeliveryAndKeepLaterKeys() {
        for (first in listOf(ImePendingWrite.Outcome.NOT_SENT, ImePendingWrite.Outcome.UNKNOWN)) {
            val writes = mutableListOf<String>()
            val worker = Executors.newSingleThreadExecutor()
            val session = ImeLocalChineseSession(RuntimeEnvironment.getApplication(), { "double" }, { null },
                dictionary = { error("missing") }, worker = worker) {
                writes.add(it)
                if (writes.size == 1) first else ImePendingWrite.Outcome.APPLIED
            }
            try {
                session.handle(ImeKeyAction.Text("n"))
                session.handle(ImeKeyAction.Space)
                session.handle(ImeKeyAction.Text("h"))
                worker.submit {}.get(5, TimeUnit.SECONDS)
                shadowOf(Looper.getMainLooper()).idle()
                assertEquals("n", session.rawPinyin)
                session.handle(ImeKeyAction.Enter)
                if (first == ImePendingWrite.Outcome.UNKNOWN) {
                    session.handle(ImeKeyAction.Text("。"))
                    assertEquals(listOf("n"), writes)
                    assertEquals("n", session.rawPinyin)
                    session.clear()
                    session.handle(ImeKeyAction.Text("。"))
                    assertEquals(listOf("n", "。"), writes)
                } else {
                    assertEquals(listOf("n", "n"), writes)
                    assertEquals("h", session.rawPinyin)
                }
            } finally { session.close() }
        }
    }

    @Test fun fifthWubiKeySurvivesFailedLookup() {
        val writes = mutableListOf<String>()
        val worker = Executors.newSingleThreadExecutor()
        val session = ImeLocalChineseSession(RuntimeEnvironment.getApplication(), { "wubi" }, { null },
            dictionary = { error("missing") }, worker = worker) { writes.add(it); ImePendingWrite.Outcome.APPLIED }
        try {
            for (key in "abcde") session.handle(ImeKeyAction.Text(key.toString()))
            session.handle(ImeKeyAction.Space)
            repeat(2) {
                worker.submit {}.get(5, TimeUnit.SECONDS)
                shadowOf(Looper.getMainLooper()).idle()
            }
            assertEquals(listOf("abcd", "e"), writes)
        } finally { session.close() }
    }

    @Test fun lookupFailureStillReplaysBoundaries() {
        for (boundary in listOf(ImeKeyAction.Space, ImeKeyAction.Enter, ImeKeyAction.Text("。"))) {
            val writes = mutableListOf<String>()
            val worker = Executors.newSingleThreadExecutor()
            val session = ImeLocalChineseSession(RuntimeEnvironment.getApplication(), { "double" }, { null },
                dictionary = { error("dictionary unavailable") }, worker = worker) {
                writes.add(it); ImePendingWrite.Outcome.APPLIED
            }
            try {
                session.handle(ImeKeyAction.Text("n"))
                session.handle(boundary)
                session.handle(ImeKeyAction.Text("h"))
                assertEquals(emptyList<String>(), writes)
                repeat(2) {
                    worker.submit {}.get(5, TimeUnit.SECONDS)
                    shadowOf(Looper.getMainLooper()).idle()
                }
                assertEquals(listOf(if (boundary is ImeKeyAction.Text) "n。" else "n"), writes)
                assertEquals("h", session.rawPinyin)
            } finally { session.close() }
        }
    }
}
