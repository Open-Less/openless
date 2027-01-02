package com.openless.app

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
class ImeCaptureLifecycleTest {
    @Test fun sampleBeforeRotationKeepsEnoughPixelsForOcr() {
        assertEquals(4, ImePhotoImages.sampleSize(6000, 8000, 1600))
        assertEquals(2, ImePhotoImages.sampleSize(4000, 3000, 1600))
        assertEquals(1, ImePhotoImages.sampleSize(3199, 1000, 1600))
        assertEquals(1, ImePhotoImages.sampleSize(320, 240, 1600))
    }

    @Test fun unreadableCaptureIsDeletedButOtherImagesAreNot() {
        val app = RuntimeEnvironment.getApplication()
        val capture = ImePhotoCapture.captureFile(app)
        val other = java.io.File(app.cacheDir, capture.name)
        try {
            for (file in listOf(capture, other)) {
                file.writeBytes(byteArrayOf())
                ImePhotoImages.loadBound(file.absolutePath)
            }
            assertFalse(capture.exists())
            assertTrue(other.exists())
        } finally {
            capture.delete()
            other.delete()
        }
    }

    @Test fun closeRunsAfterPendingWorkAndRejectsLateTasks() {
        val release = CountDownLatch(1)
        val cleaned = CountDownLatch(1)
        val events = mutableListOf<String>()
        val worker = ImeOcrWorker { events.add("cleanup"); cleaned.countDown() }
        try {
            assertTrue(worker.submit { release.await(); events.add("loaded") })
            assertTrue(worker.submit { events.add("queued") })
            worker.close()
            worker.close()
            assertFalse(worker.submit { events.add("late") })
            assertEquals(1L, cleaned.count)
        } finally {
            release.countDown()
            worker.close()
        }
        assertTrue(cleaned.await(5, TimeUnit.SECONDS))
        assertEquals(listOf("loaded", "queued", "cleanup"), events)
    }
}
