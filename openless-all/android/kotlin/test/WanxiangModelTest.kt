package com.openless.app

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.util.concurrent.Executor

class WanxiangModelTest {
    @get:Rule val folder = TemporaryFolder()
    private val bytes = ByteArray(300_000) { (it % 251).toByte() }
    private fun store(): WanxiangModelStore {
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        return WanxiangModelStore(folder.newFolder(), digest, bytes.size.toLong())
    }
    private class Queue : Executor {
        val pending = ArrayDeque<Runnable>()
        override fun execute(command: Runnable) { pending.add(command) }
        fun run() { pending.removeFirst().run() }
    }
    @Test fun cancellationBeforeMoveKeepsActiveModel() {
        val store = store()
        store.model.writeBytes(bytes)
        val shared = folder.newFolder()
        store.syncTo(shared, true)
        var cancelled = false
        val failure = runCatching {
            store.download(bytes.inputStream(), { cancelled }, {}) { commit ->
                cancelled = true
                store.changeAndReload(commit, { fail() }, { fail() }, { fail() })
            }
        }.exceptionOrNull()
        assertTrue(failure is java.util.concurrent.CancellationException)
        assertTrue(store.valid())
        assertTrue(File(shared, WanxiangModelStore.NAME).isFile)
    }

    @Test fun failedReloadDetachesLinksButPreservesDownload() {
        for (recover in listOf(true, false)) {
            val store = store()
            val shared = folder.newFolder()
            var attempts = 0
            var unavailable = false
            val failure = runCatching {
                store.download(bytes.inputStream(), { false }, {}) { commit ->
                    store.changeAndReload(commit, { store.syncTo(shared, it) }, {
                        if (++attempts == 1 || !recover) error("reload $attempts")
                    }, { unavailable = true })
                }
            }.exceptionOrNull()
            assertEquals("reload 1", failure?.message)
            assertEquals(2, attempts)
            assertEquals(!recover, unavailable)
            assertTrue(store.valid())
            assertFalse(File(shared, WanxiangModelStore.NAME).exists())
        }
    }

    @Test fun atomicInstallNeverExposesPartialModel() {
        val store = store()
        var progress = 0L
        var commits = 0
        store.download(ByteArrayInputStream(bytes), { false }, {
            progress = it; assertFalse(store.model.exists()); assertTrue(store.temporary.exists())
        }, { commit -> assertFalse(store.model.exists()); commit(); commits++ })
        assertEquals(bytes.size.toLong(), progress)
        assertEquals(1, commits)
        assertTrue(store.valid())
        assertFalse(store.temporary.exists())
    }
    @Test fun truncatedAndCorruptDownloadsNeverReplaceExistingModel() {
        val store = store()
        store.model.writeBytes(bytes)
        for (input in listOf(bytes.copyOf(100), bytes.clone().apply { this[0] = 99 }, bytes + byteArrayOf(1))) {
            assertThrows(IllegalStateException::class.java) {
                store.download(ByteArrayInputStream(input), { false }, {}, { it() })
            }
            assertTrue(store.valid()); assertFalse(store.temporary.exists())
        }
    }
    @Test fun cancelDuringReadCleansTemporaryAndKeepsBaseFallback() {
        val store = store(); val queue = Queue()
        lateinit var manager: WanxiangModelDownload
        manager = WanxiangModelDownload(store, queue, {
            object : ByteArrayInputStream(bytes) {
                override fun read(buffer: ByteArray, off: Int, len: Int): Int {
                    val result = super.read(buffer, off, len); manager.cancel(); return result
                }
            }
        }, {}, { it() })
        queue.run(); manager.download(); queue.run()
        assertEquals(WanxiangModelDownload.Phase.CANCELLED, manager.state.phase)
        assertFalse(store.model.exists()); assertFalse(store.temporary.exists())
    }
    @Test fun interruptedStreamAndCancellationAtCommitLeaveNoPartialModel() {
        val store = store()
        val interrupted = object : ByteArrayInputStream(bytes) {
            var reads = 0
            override fun read(buffer: ByteArray, off: Int, len: Int): Int {
                if (++reads == 2) throw IOException("connection lost")
                return super.read(buffer, off, len)
            }
        }
        assertThrows(IOException::class.java) { store.download(interrupted, { false }, {}, { it() }) }
        assertFalse(store.model.exists()); assertFalse(store.temporary.exists())
        var cancel = false
        assertThrows(java.util.concurrent.CancellationException::class.java) {
            store.download(ByteArrayInputStream(bytes), { cancel }, {}, { commit -> cancel = true
                // Matches the controller's cancellation gate before entering the commit phase.
                if (cancel) throw java.util.concurrent.CancellationException() else commit()
            })
        }
        assertFalse(store.model.exists()); assertFalse(store.temporary.exists())
    }
    @Test fun failureRetrySingleFlightInstallAndDeleteRedeploy() {
        val store = store(); val queue = Queue(); var fail = true; var deployments = 0
        val manager = WanxiangModelDownload(store, queue, {
            if (fail) throw IOException("network unavailable")
            ByteArrayInputStream(bytes)
        }, {}, { mutation -> mutation(); deployments++ })
        assertEquals(WanxiangModelDownload.Phase.CHECKING, manager.state.phase)
        queue.run(); assertEquals(WanxiangModelDownload.Phase.ABSENT, manager.state.phase)
        manager.download(); manager.download(); assertEquals(1, queue.pending.size)
        queue.run(); assertEquals(WanxiangModelDownload.Phase.FAILED, manager.state.phase)
        assertFalse(store.model.exists())
        fail = false; manager.download(); queue.run()
        assertEquals(WanxiangModelDownload.Phase.INSTALLED, manager.state.phase)
        assertEquals(1, deployments)
        manager.delete(); queue.run()
        assertEquals(WanxiangModelDownload.Phase.ABSENT, manager.state.phase)
        assertEquals(2, deployments); assertFalse(store.model.exists()); assertFalse(store.temporary.exists())
    }
    @Test fun cancelBeforeNetworkAndRetry() {
        val store = store(); val queue = Queue(); var connections = 0
        val manager = WanxiangModelDownload(store, queue, { connections++; ByteArrayInputStream(bytes) }, {}, { it() })
        queue.run(); manager.download(); manager.cancel(); queue.run()
        assertEquals(0, connections); assertEquals(WanxiangModelDownload.Phase.CANCELLED, manager.state.phase)
        manager.download(); queue.run(); assertTrue(manager.state.installed)
    }
    @Test fun stalePartialRecoveredAfterProcessDeath() {
        val store = store(); store.temporary.writeText("partial")
        val queue = Queue()
        val manager = WanxiangModelDownload(store, queue, { ByteArrayInputStream(bytes) }, {}, { it() })
        queue.run(); assertFalse(store.temporary.exists()); assertFalse(manager.state.installed)
    }
    @Test fun downloadedUserModelSurvivesApkAssetResetAndDeletionReleasesAllLinks() {
        val store = store(); store.model.writeBytes(bytes)
        val shared = folder.newFolder(); val public = folder.newFolder()
        store.syncTo(shared, store.valid()); store.syncTo(public, store.valid())
        assertTrue(java.nio.file.Files.isSymbolicLink(File(shared, WanxiangModelStore.NAME).toPath()))
        assertTrue(java.nio.file.Files.isSameFile(store.model.toPath(), File(shared, WanxiangModelStore.NAME).toPath()))
        shared.deleteRecursively(); shared.mkdirs()
        store.syncTo(shared, store.valid()) // Same path used by OpenLessRime.initialize, even without a bundled model.
        assertTrue(store.valid()); assertEquals(bytes.size.toLong(), File(shared, WanxiangModelStore.NAME).length())
        store.delete(); store.syncTo(shared, false); store.syncTo(public, false)
        assertFalse(store.model.exists()); assertFalse(File(shared, WanxiangModelStore.NAME).exists())
        assertFalse(File(public, WanxiangModelStore.NAME).exists())
        assertFalse(java.nio.file.Files.exists(File(public, WanxiangModelStore.NAME).toPath(), java.nio.file.LinkOption.NOFOLLOW_LINKS))
    }
    @Test fun verifiedLegacyDataDirectoryModelIsAdoptedBeforeAssetReset() {
        val store = store(); val shared = folder.newFolder()
        File(shared, WanxiangModelStore.NAME).writeBytes(bytes)
        store.adoptExisting(shared)
        shared.deleteRecursively(); shared.mkdirs()
        assertTrue(store.valid())
        store.syncTo(shared, store.valid())
        assertTrue(File(shared, WanxiangModelStore.NAME).isFile)
        val corrupt = this.store(); val old = folder.newFolder()
        File(old, WanxiangModelStore.NAME).writeText("untrusted")
        corrupt.adoptExisting(old); assertFalse(corrupt.model.exists())
    }
    @Test fun corruptModelIsNeverExposedToRime() {
        val store = store(); store.model.writeText("corrupt")
        val shared = folder.newFolder(); File(shared, WanxiangModelStore.NAME).writeText("stale")
        assertFalse(store.valid()); store.syncTo(shared, store.valid())
        assertFalse(File(shared, WanxiangModelStore.NAME).exists())
    }
    @Test fun corruptModelStillOffersDeletionAndReleasesSpace() {
        val store = store(); store.model.writeText("corrupt")
        val queue = Queue()
        val manager = WanxiangModelDownload(store, queue, { ByteArrayInputStream(bytes) }, {}, { it() })
        queue.run()
        assertFalse(manager.state.installed); assertTrue(manager.state.removable)
        manager.delete(); queue.run()
        assertEquals(WanxiangModelDownload.Phase.ABSENT, manager.state.phase)
        assertFalse(store.model.exists())
    }
    @Test fun errorsAreReadableAndDiagnosticsRetainFailurePhase() {
        for (error in listOf(java.net.SocketTimeoutException(), java.net.UnknownHostException(), javax.net.ssl.SSLException("certificate"), IllegalStateException())) {
            val store = store(); val queue = Queue()
            val reported = mutableListOf<WanxiangModelDownload.Phase>()
            val manager = WanxiangModelDownload(store, queue, { throw error }, {}, { it() }, failure = { phase, _, actual ->
                assertSame(error, actual); reported.add(phase)
            })
            queue.run(); manager.download(); queue.run()
            assertEquals(WanxiangModelDownload.Phase.FAILED, manager.state.phase)
            assertTrue(manager.state.error!!.startsWith("模型下载失败："))
            assertFalse(manager.state.error!!.endsWith("null"))
            assertEquals(listOf(WanxiangModelDownload.Phase.DOWNLOADING), reported)
        }
    }
    @Test fun deploymentFailureReportsFailureNotInstalled() {
        val store = store(); val queue = Queue()
        val manager = WanxiangModelDownload(store, queue, { ByteArrayInputStream(bytes) }, {}, { mutation ->
            mutation(); store.delete(); throw IOException("deployment failed; base restored")
        })
        queue.run(); manager.download(); queue.run()
        assertEquals(WanxiangModelDownload.Phase.FAILED, manager.state.phase)
        assertFalse(manager.state.installed); assertFalse(store.temporary.exists())
    }
}
