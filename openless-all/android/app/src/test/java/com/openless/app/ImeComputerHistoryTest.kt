package com.openless.app

import android.app.Application
import android.content.Context
import androidx.activity.ComponentActivity
import androidx.compose.ui.platform.ComposeView
import com.openless.app.mainui.compose.keyboardprefs.rememberComputerHistory
import javax.crypto.KeyGenerator
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
class ImeComputerHistoryTest {
    private val app = RuntimeEnvironment.getApplication()
    private val prefs = app.getSharedPreferences("ime_computer", Context.MODE_PRIVATE)
    private val client = ImeComputerConnection
    private val first = "192.168.1.2:8443"
    private val next = "10.1.1.2:8443"
    private val pair = requireNotNull(client.parse("openless-remote://$first?pin=012345&fp=${"ab".repeat(32)}&ips=10.1.1.2"))
    private val key = KeyGenerator.getInstance("AES").generateKey()
    private fun seal(data: ByteArray, aad: ByteArray) = byteArrayOf(0) + OpenLessCredentialCipher.seal(key, data, aad)
    private fun open(data: ByteArray, aad: ByteArray) = byteArrayOf(0) + OpenLessCredentialCipher.open(key, data, aad)

    @Test fun historySurvivesScreenRecreationAndMigratesOnlyOnSuccess() {
        val activity = Robolectric.buildActivity(android.app.Activity::class.java).setup()
        assertTrue(client.rememberPair(activity.get(), first, pair, null, ::seal))
        activity.pause().stop().destroy()
        assertFalse(prefs.all.values.any { it.toString().contains(pair.fingerprint) || it.toString().contains("pin=") })
        val restored = requireNotNull(client.readPair(app, first, ::open))
        assertEquals(pair.pin, restored.pin)
        assertEquals(pair.hosts, restored.hosts)
        assertFalse(client.rememberPair(app, next, restored, first) { _, _ -> byteArrayOf(3) })
        assertEquals(listOf(first), client.savedAddresses(app))
        assertTrue(client.rememberPair(app, next, restored, first, ::seal))
        assertEquals(listOf(next), client.savedAddresses(app))
        assertEquals(next, client.lastEndpoint(app))
        assertEquals(pair.fingerprint, client.readPair(app, next, ::open)?.fingerprint)
        assertTrue(client.forget(app, next))
        assertNull(client.lastEndpoint(app))
        assertTrue(client.savedAddresses(app).isEmpty())
        assertNull(client.readPair(app, next, ::open))
    }

    @Test fun keyboardConnectOpensSavedMenuWithoutSendingOrConnecting() {
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
            assertTrue(client.rememberPair(app, first, pair, null, ::seal))
            val session = ImeComputerStrip.Session(null)
            val strip = ImeComputerStrip(owner.get(), ImePalette.resolve(false), false, { true },
                { fail("must offer history before settings") }, {}, session)
            owner.get().setContentView(strip)
            strip.findViewWithTag<android.view.View>("ime-computer-connect").performClick()
            val popup = requireNotNull(org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu())
            assertEquals(2, popup.menu.size())
            assertEquals("重连 · $first", popup.menu.getItem(0).title.toString())
            assertEquals("连接其他电脑", popup.menu.getItem(1).title.toString())
            assertNull(session.target)
            assertEquals(0, session.pending)
            assertFalse(client.isConnected())
            popup.dismiss()
        }
    }

    // A separate file name forces a cold XML read instead of reusing Android's
    // cached SharedPreferences. Only the synthetic test key survives the restart.
    private fun coldHistory(name: String): Context {
        val dir = java.io.File(app.applicationInfo.dataDir, "shared_prefs")
        dir.resolve("ime_computer.xml").copyTo(dir.resolve("$name.xml"))
        return object : android.content.ContextWrapper(app) {
            override fun getSharedPreferences(file: String, mode: Int) =
                app.getSharedPreferences(if (file == "ime_computer") name else file, mode)
        }
    }

    private fun longHost(index: Int) = "2001:0db8:0000:0000:0000:0000:0000:" + index.toString(16).padStart(4, '0')

    @Test fun fullLengthScanMigratesToLongestAlternateAndColdReadsAllRetainedAddresses() {
        val short = "192.0.2.1"
        val alternatives = (1..16).map(::longHost)
        val advertised = listOf(short, alternatives.first()) + alternatives
        val prefix = "openless-remote://$short:65535?pin=${pair.pin}&fp=${pair.fingerprint}" +
            "&ips=${advertised.joinToString(",")}&mdns="
        val raw = prefix.padEnd(4096, 'a')
        assertEquals(4096, raw.length)
        assertNull(client.parse(raw + "a"))
        val scanned = requireNotNull(client.parse(raw))
        assertEquals(listOf(short) + alternatives.take(15), scanned.hosts)
        val original = "$short:65535"
        val alternate = "[${alternatives[14]}]:65535"
        assertEquals(47, alternate.length)
        assertTrue(client.rememberPair(app, original, scanned, null, ::seal))
        val saved = requireNotNull(client.readPair(app, original, ::open))
        assertTrue(client.rememberPair(app, alternate, saved, original, ::seal))
        val cold = coldHistory("cold_long_alternate")
        assertEquals(listOf(alternate), client.savedAddresses(cold))
        assertEquals(alternate, client.lastEndpoint(cold))
        assertNull(client.readPair(cold, original, ::open))
        val restored = requireNotNull(client.readPair(cold, alternate, ::open))
        assertEquals(listOf(alternatives[14], short) + alternatives.take(14), restored.hosts)
        assertEquals(65535, restored.port)
        assertEquals(scanned.fingerprint, restored.fingerprint)
    }

    @Test fun manyMaximumSizeHistoryRecordsSurviveColdReadWithoutEviction() {
        // 16 limits interfaces per computer, not the number of computers in history.
        val expected = (1..64).associate { index ->
            val hosts = (0 until 16).map { longHost(index * 16 + it) }
            val endpoint = "[${hosts.first()}]:65535"
            val raw = "openless-remote://$endpoint?pin=${pair.pin}&fp=${pair.fingerprint}&ips=${hosts.joinToString(",")}"
            val parsed = requireNotNull(client.parse(raw))
            assertEquals(788, client.pairingRecord(endpoint, parsed).toByteArray().size)
            assertTrue(client.rememberPair(app, endpoint, parsed, null, ::seal))
            endpoint to hosts
        }
        val cold = coldHistory("cold_full_history")
        assertEquals(expected.keys.sorted(), client.savedAddresses(cold))
        assertEquals(expected.keys.last(), client.lastEndpoint(cold))
        for ((endpoint, hosts) in expected) {
            assertEquals(hosts, requireNotNull(client.readPair(cold, endpoint, ::open)).hosts)
        }
    }

    @Test fun coldReadRestoresSavedInterfacesButNoLiveTargetOrDraft() {
        assertTrue(client.rememberPair(app, first, pair, null, ::seal))
        val cold = coldHistory("cold_peer")
        assertNotSame(prefs, cold.getSharedPreferences("ime_computer", Context.MODE_PRIVATE))
        assertEquals(first, client.lastEndpoint(cold))
        assertEquals(listOf(first), client.savedAddresses(cold))
        val restored = requireNotNull(client.readPair(cold, first, ::open))
        assertEquals(pair.hosts, restored.hosts)
        assertEquals(pair.port, restored.port)
        assertEquals(pair.pin, restored.pin)
        assertEquals(pair.fingerprint, restored.fingerprint)
        assertTrue(client.targets.value.isEmpty())
        val session = ImeComputerStrip.Session(client.target.value)
        assertNull(session.target)
        assertEquals("", session.draft)
        assertEquals(0, session.pending)
    }

    @Test fun legacyHintSurvivesFailedUpgradeAndOnlySuccessfulSaveCreatesHistory() {
        assertTrue(prefs.edit().putString("address", first).commit())
        val cold = coldHistory("cold_legacy")
        assertEquals(first, client.lastEndpoint(cold))
        assertTrue(client.savedAddresses(cold).isEmpty())
        assertEquals(ImeComputerConnection.Result.HISTORY_UNAVAILABLE,
            client.reconnect(cold, first, accept = { error("no connection attempt") }) { fail("no selection") })
        assertFalse(client.rememberPair(cold, next, pair, null) { _, _ -> byteArrayOf() })
        assertEquals(first, client.lastEndpoint(cold))
        assertTrue(client.savedAddresses(cold).isEmpty())
        assertTrue(client.rememberPair(cold, next, pair, null, ::seal))
        assertEquals(listOf(next), client.savedAddresses(cold))
        assertEquals(next, client.lastEndpoint(cold))
        assertNull(client.readPair(cold, first, ::open))
        assertEquals(pair.pin, client.readPair(cold, next, ::open)?.pin)
        assertFalse(client.isConnected())
    }

    @Test fun unreadableHistoryRemainsRetryableAndDoesNotReplaceAnotherRecord() {
        assertTrue(client.rememberPair(app, first, pair, null, ::seal))
        assertTrue(client.rememberPair(app, next, pair, null, ::seal))
        val before = prefs.all.toMap()
        assertNull(client.readPair(app, first) { _, _ -> byteArrayOf(3) })
        assertNull(client.readPair(app, first) { _, _ -> error("synthetic storage failure") })
        assertNull(client.readPair(app, first) { _, _ -> byteArrayOf(0) + "invalid record".toByteArray() })
        assertFalse(client.rememberPair(app, next, pair, first) { _, _ -> byteArrayOf(3) })
        assertEquals(before, prefs.all)
        assertEquals(pair.pin, client.readPair(app, first, ::open)?.pin)
        assertEquals(pair.pin, client.readPair(app, next, ::open)?.pin)
        assertTrue(client.forget(app, first))
        assertEquals(next, client.lastEndpoint(app))
        assertEquals(listOf(next), client.savedAddresses(app))
    }

    private fun backgroundHint(address: String) {
        val write = java.util.concurrent.FutureTask { prefs.edit().putString("address", address).commit() }
        Thread(write, "synthetic-history").start()
        assertTrue(write.get(5, java.util.concurrent.TimeUnit.SECONDS))
    }

    @Test @org.robolectric.annotation.LooperMode(org.robolectric.annotation.LooperMode.Mode.PAUSED)
    fun closingSubscriptionDropsAlreadyPostedBackgroundNotification() {
        val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
        val notifications = mutableListOf<String?>()
        val subscription = client.observeHistory(app) { notifications.add(it.last) }
        backgroundHint(first)
        assertEquals(listOf<String?>(null), notifications)
        subscription.close()
        main.idle()
        assertEquals(listOf<String?>(null), notifications)
        client.observeHistory(app) {
            assertSame(android.os.Looper.getMainLooper(), android.os.Looper.myLooper())
            notifications.add(it.last)
        }.use {
            assertEquals(first, notifications.last())
            backgroundHint(next)
            main.idle()
            assertEquals(listOf(null, first, next), notifications)
        }
    }

    private fun checkReattachment() {
        Robolectric.buildActivity(ComponentActivity::class.java).setup().use { owner ->
            val activity = owner.get()
            val host = android.widget.LinearLayout(activity).apply { orientation = android.widget.LinearLayout.VERTICAL }
            activity.setContentView(host)
            var seen: ImeComputerConnection.History? = null
            val page = ComposeView(activity).apply {
                setContent {
                    val history = rememberComputerHistory()
                    androidx.compose.runtime.SideEffect { seen = history }
                }
            }
            val strip = ImeComputerStrip(activity, ImePalette.resolve(false), false, { true }, {}, {},
                ImeComputerStrip.Session(null))
            val line = strip.findViewWithTag<android.widget.TextView>("ime-computer-status")
            val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
            fun settle() = main.idleFor(java.time.Duration.ofMillis(100))
            fun attach() {
                host.addView(page, 300, 100)
                host.addView(strip, 700, 200)
                settle()
            }
            backgroundHint(first)
            attach()
            assertEquals(first, seen?.last)
            assertEquals(first, line.text.toString())
            host.removeAllViews()
            page.disposeComposition()
            backgroundHint(next)
            settle()
            assertEquals(first, seen?.last)
            assertEquals(first, line.text.toString())
            attach()
            assertEquals(next, seen?.last)
            assertEquals(next, line.text.toString())
            val forget = java.util.concurrent.FutureTask { client.forget(app, next) }
            Thread(forget, "synthetic-forget").start()
            assertTrue(forget.get(5, java.util.concurrent.TimeUnit.SECONDS))
            assertNull(client.lastEndpoint(app))
            main.idle() // Deliver the worker's preference callback before advancing Compose frames.
            assertFalse(line.text.contains(next))
            settle()
            assertEquals(ImeComputerConnection.History(null, emptyList()), seen)
        }
    }

    @Test fun settingsInstancesAndAttachedKeyboardFollowExternalHistoryWithoutDeviceChanges() {
        Robolectric.buildActivity(ComponentActivity::class.java).setup().use { owner ->
            val activity = owner.get()
            val host = android.widget.LinearLayout(activity).apply { orientation = android.widget.LinearLayout.VERTICAL }
            activity.setContentView(host)
            val seen = arrayOfNulls<ImeComputerConnection.History>(2)
            val pages = List(2) { index ->
                ComposeView(activity).also { page ->
                    page.setContent {
                        val history = rememberComputerHistory()
                        androidx.compose.runtime.SideEffect { seen[index] = history }
                    }
                    host.addView(page, 300, 100)
                }
            }
            val session = ImeComputerStrip.Session(null)
            var attempts = 0
            val strip = ImeComputerStrip(activity, ImePalette.resolve(false), false, { true },
                { fail("expected remaining history") }, {}, session, reconnectSaved = { _, _, _, _ ->
                    attempts++; ImeComputerConnection.Result.CONNECTION_FAILED
                })
            host.addView(strip, 700, 200)
            val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
            fun settle() = main.idleFor(java.time.Duration.ofMillis(100))
            val line = strip.findViewWithTag<android.widget.TextView>("ime-computer-status")
            settle()
            assertEquals(listOf(emptyList<String>(), emptyList<String>()), seen.map { it?.saved })
            assertTrue(client.rememberPair(app, next, pair, null, ::seal))
            assertTrue(client.rememberPair(app, first, pair, null, ::seal))
            settle()
            val both = ImeComputerConnection.History(first, listOf(next, first).sorted())
            assertEquals(listOf(both, both), seen.toList())
            assertEquals(first, line.text.toString())
            fun menu(): android.widget.PopupMenu {
                strip.findViewWithTag<android.view.View>("ime-computer-title").performClick()
                return requireNotNull(org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu())
            }
            val old = menu()
            val entry = (0 until old.menu.size()).map { old.menu.getItem(it) }.single { it.title == "重连 · $first" }
            assertTrue(client.forget(activity, first))
            settle()
            val remaining = ImeComputerConnection.History(null, listOf(next))
            assertEquals(listOf(remaining, remaining), seen.toList())
            assertFalse(line.text.contains(first))
            old.menu.performIdentifierAction(entry.itemId, 0)
            assertEquals(0, session.pending)
            assertEquals(0, attempts)
            assertNull(session.target)
            val fresh = menu()
            assertEquals(2, fresh.menu.size())
            assertEquals("重连 · $next", fresh.menu.getItem(0).title.toString())
            fresh.dismiss()
            host.removeView(pages.first())
            pages.first().disposeComposition()
            assertTrue(client.forget(app, next))
            settle()
            assertEquals(remaining, seen.first())
            assertEquals(ImeComputerConnection.History(null, emptyList()), seen.last())
            assertTrue(client.targets.value.isEmpty())
        }
        // Recreate the activity on the same process main looper, then reuse its views.
        checkReattachment()
    }

    @Test fun offlineMenuEntryForgottenBeforeTapFailsWithoutSendingOrSelecting() {
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
            assertTrue(client.rememberPair(app, first, pair, null, ::seal))
            val session = ImeComputerStrip.Session(null).apply {
                manual = true; stopped = true; draft = "合成草稿"
            }
            val strip = ImeComputerStrip(owner.get(), ImePalette.resolve(false), false, { true },
                { fail("stale history must not open settings") }, {}, session)
            owner.get().setContentView(strip)
            assertTrue(strip.findViewWithTag<android.view.View>("ime-computer-title").performClick())
            val popup = requireNotNull(org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu())
            val entry = popup.menu.getItem(0)
            assertEquals("重连 · $first", entry.title.toString())
            assertTrue(client.forget(app, first)) // no record exists when reconnect runs
            assertTrue(popup.menu.performIdentifierAction(entry.itemId, 0))
            val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
            val deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(5)
            while (session.pending != 0 && System.nanoTime() < deadline) {
                main.idle()
                Thread.yield()
            }
            assertEquals(0, session.pending)
            assertEquals("配对记录已移除，请重新配对", session.status)
            assertTrue(session.stopped && session.manual)
            assertEquals("合成草稿", session.draft)
            assertNull(session.target)
            assertFalse(client.isConnected())
            assertTrue(client.savedAddresses(app).isEmpty())
            popup.dismiss()
        }
    }

    @Test fun detachedReconnectCannotClearNewAttemptOrKeepPresentationBusy() {
        assertTrue(client.rememberPair(app, first, pair, null, ::seal))
        val session = ImeComputerStrip.Session(null).apply { manual = true; stopped = true; draft = "草稿" }
        val workers = java.util.concurrent.LinkedBlockingQueue<Thread>()
        val gates = List(2) { java.util.concurrent.CountDownLatch(1) }
        val allowed = java.util.concurrent.LinkedBlockingQueue<Boolean>()
        val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
        try {
            Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
                fun start(index: Int): Thread {
                    val strip = ImeComputerStrip(owner.get(), ImePalette.resolve(false), false, { true }, {}, {}, session,
                        reconnectSaved = { _, _, accept, _ ->
                            workers.add(Thread.currentThread())
                            check(gates[index].await(5, java.util.concurrent.TimeUnit.SECONDS))
                            allowed.add(accept())
                            ImeComputerConnection.Result.CONNECTION_FAILED
                        })
                    owner.get().setContentView(strip)
                    strip.findViewWithTag<android.view.View>("ime-computer-title").performClick()
                    val popup = requireNotNull(org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu())
                    popup.menu.performIdentifierAction(popup.menu.getItem(0).itemId, 0)
                    popup.dismiss()
                    return requireNotNull(workers.poll(5, java.util.concurrent.TimeUnit.SECONDS))
                }
                val old = start(0)
                owner.get().setContentView(android.view.View(owner.get()))
                assertEquals(0, session.pending)
                assertEquals("", session.status)
                val fresh = start(1)
                gates[0].countDown(); old.join(5000); main.idle()
                assertEquals(false, allowed.poll())
                assertEquals(1, session.pending)
                assertEquals("正在重连…", session.status)
                gates[1].countDown(); fresh.join(5000); main.idle()
                assertEquals(true, allowed.poll())
                assertEquals(0, session.pending)
                assertEquals("草稿", session.draft)
                assertNull(session.target)
            }
        } finally { gates.forEach { it.countDown() } }
    }

    @Test fun sameAddressReplacementRequiresSelectionEvenWithDraft() {
        val field = client.javaClass.getDeclaredField("router").apply { isAccessible = true }
        val router = field.get(client) as ImeComputerConnection.Router
        fun peer() = object : ImeComputerConnection.Peer {
            override val address = first
            override val clipboard = ImeComputerConnection.ClipboardChannel()
            override fun close() = Unit
            override fun commit(text: String, stillSelected: () -> Boolean): ImeComputerConnection.Result = error("unexpected send")
        }
        val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
        for (manual in listOf(false, true)) {
            val old = peer(); val replacement = peer()
            try {
                assertTrue(router.attach(old))
                Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
                    val session = ImeComputerStrip.Session(client.target.value)
                    session.manual = manual
                    val strip = ImeComputerStrip(owner.get(), ImePalette.resolve(false), false, { true }, {}, {}, session)
                    owner.get().setContentView(strip); main.idle()
                    if (manual) assertTrue(strip.accept("草稿"))
                    assertTrue(router.attach(replacement)); main.idle()
                    assertTrue(session.stopped)
                    assertFalse(strip.accept("新"))
                    val button = strip.findViewWithTag<android.widget.TextView>("ime-computer-connect")
                    assertTrue(button.isShown && button.isEnabled)
                    assertEquals("连接电脑", button.text.toString())
                    button.performClick()
                    val popup = requireNotNull(org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu())
                    popup.menu.performIdentifierAction(popup.menu.getItem(0).itemId, 0)
                    popup.dismiss(); main.idle()
                    assertFalse(session.stopped)
                    assertSame(replacement.clipboard, session.target?.clipboard)
                    assertEquals(if (manual) "草稿" else "", session.draft)
                    assertEquals(0, session.pending)
                }
            } finally { router.remove(old); router.remove(replacement) }
        }
    }

    @Test fun missingFocusStopsQueuedWritesUntilExplicitReviewAndSend() =
        checkRefusal(ImeComputerConnection.Result.TARGET_UNAVAILABLE, "电脑输入框")

    @Test fun deniedTextStopsQueuedWritesUntilExplicitReviewAndSend() =
        checkRefusal(ImeComputerConnection.Result.TEXT_NOT_ALLOWED, "文字输入权限")

    @Test fun uncertainWriteIsNotReportedAsUnsentWhenQueueDrains() =
        checkRefusal(ImeComputerConnection.Result.UNKNOWN, "未确认")

    private fun checkRefusal(reason: ImeComputerConnection.Result, hint: String) {
        val field = client.javaClass.getDeclaredField("router").apply { isAccessible = true }
        val router = field.get(client) as ImeComputerConnection.Router
        val writes = java.util.concurrent.LinkedBlockingQueue<String>()
        val gate = java.util.concurrent.CountDownLatch(1)
        val peer = object : ImeComputerConnection.Peer {
            override val address = first
            override val clipboard = ImeComputerConnection.ClipboardChannel()
            override fun close() = Unit
            override fun commit(text: String, stillSelected: () -> Boolean): ImeComputerConnection.Result {
                writes.add(text)
                check(gate.await(5, java.util.concurrent.TimeUnit.SECONDS))
                return if (writes.size == 1) reason else ImeComputerConnection.Result.OK
            }
        }
        try {
            assertTrue(router.attach(peer))
            Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
                val session = ImeComputerStrip.Session(client.target.value)
                val strip = ImeComputerStrip(owner.get(), ImePalette.resolve(false), false, { true }, {}, {}, session)
                owner.get().setContentView(strip)
                fun drain() {
                    val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
                    val deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(5)
                    while (session.pending != 0 && System.nanoTime() < deadline) { main.idle(); Thread.yield() }
                    assertEquals(0, session.pending)
                }
                assertTrue(strip.accept("甲"))
                assertTrue(strip.accept("乙"))
                gate.countDown(); drain()
                if (reason == ImeComputerConnection.Result.UNKNOWN) {
                    assertTrue(session.stopped)
                    assertNull(client.target.value)
                    assertEquals(listOf("甲"), writes.toList())
                    assertTrue(session.manual)
                    assertEquals("甲乙", session.draft)
                    assertTrue(session.status.contains(hint))
                    val line = strip.findViewWithTag<android.widget.TextView>("ime-computer-status")
                    assertEquals(session.status, line.text.toString())
                    return@use
                }
                assertTrue(session.manual && session.stopped)
                assertSame(session.target, client.target.value)
                assertEquals("甲乙", session.draft)
                assertTrue(session.status.contains(hint))
                val send = strip.findViewWithTag<android.view.View>("ime-computer-connect")
                send.performClick()
                assertFalse(session.stopped)
                assertEquals(0, session.pending)
                assertEquals(listOf("甲"), writes.toList())
                send.performClick(); drain()
                assertEquals(listOf("甲", "甲乙"), writes.toList())
                assertEquals("", session.draft)
            }
        } finally { gate.countDown(); router.remove(peer) }
    }

    @Test fun recoveredNetworkNeedsHistoryTapAndNeverReplaysDisconnectedDraft() {
        // Attach only in-memory peers to the process router. No sockets or device pairing.
        val field = client.javaClass.getDeclaredField("router").apply { isAccessible = true }
        val router = field.get(client) as ImeComputerConnection.Router
        val writes = java.util.concurrent.LinkedBlockingQueue<String>()
        fun peer(result: ImeComputerConnection.Result) = object : ImeComputerConnection.Peer {
            override val address = first
            override val clipboard = ImeComputerConnection.ClipboardChannel()
            override fun close() = Unit
            override fun commit(text: String, stillSelected: () -> Boolean): ImeComputerConnection.Result {
                check(stillSelected())
                writes.offer(text)
                return result
            }
        }
        val old = peer(ImeComputerConnection.Result.UNKNOWN)
        val recovered = peer(ImeComputerConnection.Result.OK)
        var online = false
        var attempts = 0
        val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
        fun await(condition: () -> Boolean) {
            val deadline = System.nanoTime() + java.util.concurrent.TimeUnit.SECONDS.toNanos(5)
            while (!condition() && System.nanoTime() < deadline) { main.idle(); Thread.yield() }
            assertTrue(condition())
        }
        try {
            assertTrue(client.rememberPair(app, first, pair, null, ::seal))
            router.attach(old)
            Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
                val session = ImeComputerStrip.Session(client.target.value).apply {
                    manual = true; draft = "合成断线草稿"
                }
                val strip = ImeComputerStrip(owner.get(), ImePalette.resolve(false), false, { true },
                    { fail("history exists") }, {}, session,
                    reconnectSaved = { context, address, accept, selected ->
                        attempts++
                        assertEquals(first, address)
                        assertNotNull(client.readPair(context, address, ::open))
                        if (!online) ImeComputerConnection.Result.CONNECTION_FAILED
                        else {
                            check(router.attach(recovered, accept))
                            selected(requireNotNull(router.target.value))
                            ImeComputerConnection.Result.OK
                        }
                    })
                var activations = 0
                strip.activateInput = { activations++; true }
                owner.get().setContentView(strip)
                val send = strip.findViewWithTag<android.view.View>("ime-computer-connect")
                assertTrue(send.performClick())
                assertEquals("合成断线草稿", writes.poll(5, java.util.concurrent.TimeUnit.SECONDS))
                await { session.pending == 0 && session.stopped }
                assertNull(client.target.value)
                assertEquals("合成断线草稿", session.draft)
                val stale = session.target
                fun tapHistory() {
                    strip.findViewWithTag<android.view.View>("ime-computer-title").performClick()
                    val popup = requireNotNull(org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu())
                    assertEquals("重连 · $first", popup.menu.getItem(0).title.toString())
                    popup.menu.performIdentifierAction(popup.menu.getItem(0).itemId, 0)
                    popup.dismiss()
                    await { session.pending == 0 }
                }
                tapHistory()
                assertEquals(1, attempts)
                assertTrue(session.stopped)
                online = true
                strip.refreshState(); main.idle()
                assertEquals(1, attempts) // Network recovery alone starts nothing.
                assertNull(client.target.value)
                tapHistory()
                assertEquals(2, attempts)
                assertEquals(1, activations)
                assertFalse(session.stopped)
                assertTrue(session.manual)
                assertNotSame(stale, session.target)
                assertSame(client.target.value, session.target)
                assertEquals("合成断线草稿", session.draft)
                assertTrue(writes.isEmpty())
                assertFalse(router.enqueue("stale", stale) { fail("stale target queued") })
                strip.refreshState(); main.idle()
                assertTrue(writes.isEmpty())
                // A new explicit send is required after reviewing the preserved draft.
                assertTrue(send.performClick())
                assertEquals("合成断线草稿", writes.poll(5, java.util.concurrent.TimeUnit.SECONDS))
                await { session.pending == 0 && session.draft.isEmpty() }
                assertTrue(writes.isEmpty())
            }
        } finally {
            router.remove(old); router.remove(recovered)
        }
    }

    @Test fun repeatedSyntheticScanKeepsOneHistoryEntryPerEndpointAndPreservesOtherComputer() {
        val other = "192.0.2.7:8443"
        val otherPair = requireNotNull(client.parse("openless-remote://$other?pin=654321&fp=${"cd".repeat(32)}"))
        assertTrue(client.rememberPair(app, other, otherPair, null, ::seal))
        repeat(3) {
            val scanned = requireNotNull(client.parse(client.pairingRecord(first, pair)))
            assertTrue(client.rememberPair(app, first, scanned, null, ::seal))
            assertEquals(listOf(other, first).sorted(), client.savedAddresses(app))
        }
        val changed = requireNotNull(client.parse("openless-remote://$first?pin=123456&fp=${"ef".repeat(32)}&ips=10.1.1.2"))
        assertTrue(client.rememberPair(app, first, changed, null, ::seal))
        assertEquals(changed.pin, client.readPair(app, first, ::open)?.pin)
        assertEquals(changed.fingerprint, client.readPair(app, first, ::open)?.fingerprint)
        assertEquals(otherPair.fingerprint, client.readPair(app, other, ::open)?.fingerprint)
        assertEquals(2, client.savedAddresses(app).size)
        assertTrue(client.rememberPair(app, next, changed, first, ::seal))
        assertEquals(listOf(other, next).sorted(), client.savedAddresses(app))
        assertNull(client.readPair(app, first, ::open))
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
            val strip = ImeComputerStrip(owner.get(), ImePalette.resolve(false), false, { true }, {}, {},
                ImeComputerStrip.Session(null))
            owner.get().setContentView(strip)
            strip.findViewWithTag<android.view.View>("ime-computer-connect").performClick()
            val popup = requireNotNull(org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu())
            assertEquals(listOf(other, next).sorted().map { "重连 · $it" } + "连接其他电脑",
                (0 until popup.menu.size()).map { popup.menu.getItem(it).title.toString() })
            popup.dismiss()
        }
        assertFalse(client.isConnected())
    }

    @Test fun legacyAddressAloneIsNotAStoredPairing() {
        prefs.edit().putString("address", first).commit()
        assertTrue(client.savedAddresses(app).isEmpty())
        assertNull(client.readPair(app, first, ::open))
    }
}
