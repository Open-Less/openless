package com.openless.app

import android.widget.Button
import android.widget.EditText
import android.view.View
import android.view.ViewGroup
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** UI/permission/lifecycle OS fixture; real JNI/frames run separately. */
@RunWith(RobolectricTestRunner::class)
class RemoteMicrophoneActivityTest {
    class FixtureActivity : RemoteMicrophoneActivity() {
        companion object {
            val calls = CopyOnWriteArrayList<JSONObject>()
            var connected = CountDownLatch(1)
            var unbound = CountDownLatch(1)
            var stopped = CountDownLatch(1)
            var started = CountDownLatch(1)
            var stopEntered = CountDownLatch(1)
            @Volatile var stopRelease: CountDownLatch? = null
            @Volatile var stopFails = false
        }
        override fun invokeNative(args: String): String {
            val request = JSONObject(args); calls.add(request)
            when (request.getString("action")) {
                "connect" -> connected.countDown()
                "unbind" -> unbound.countDown()
                "start" -> started.countDown()
                "stop" -> { stopped.countDown(); stopEntered.countDown(); stopRelease?.await(5, TimeUnit.SECONDS); if (stopFails) throw RuntimeException("fake native stop failure") }
            }
            return JSONObject().put("ok",true).put("value",JSONObject().put("state","CONNECTED").put("epoch",1)).toString()
        }
    }
    @Before fun reset() { FixtureActivity.calls.clear(); FixtureActivity.connected = CountDownLatch(1); FixtureActivity.unbound = CountDownLatch(1); FixtureActivity.stopped = CountDownLatch(1); FixtureActivity.started = CountDownLatch(1); FixtureActivity.stopEntered = CountDownLatch(1); FixtureActivity.stopRelease = null; FixtureActivity.stopFails = false }
    private fun atomicField(activity: RemoteMicrophoneActivity, name: String) = RemoteMicrophoneActivity::class.java.getDeclaredField(name).apply{isAccessible=true}.get(activity) as java.util.concurrent.atomic.AtomicBoolean
    private fun clickButton(activity: RemoteMicrophoneActivity, prefix: String) { views(activity.window.decorView).filterIsInstance<Button>().first{it.text.toString().startsWith(prefix)}.performClick() }
    private fun awaitFalse(flag: java.util.concurrent.atomic.AtomicBoolean) { val deadline = System.nanoTime() + 3_000_000_000L; while (flag.get() && System.nanoTime() < deadline) Thread.sleep(5); assertFalse(flag.get()) }
    private fun views(view: View): List<View> = listOf(view) + if (view is ViewGroup) (0 until view.childCount).flatMap { views(view.getChildAt(it)) } else emptyList()
    @Test fun openingDoesNotPairRecordOrRunLocalAsr() {
        val controller = Robolectric.buildActivity(FixtureActivity::class.java).setup()
        assertTrue(FixtureActivity.calls.isEmpty())
        assertNull(shadowOf(controller.get()).lastRequestedPermission)
        controller.pause().stop().destroy()
        assertTrue(FixtureActivity.unbound.await(3,TimeUnit.SECONDS))
    }
    @Test fun manualPairHasNoTrustBypassFlagAndBackgroundUnbindClearsCode() {
        val controller = Robolectric.buildActivity(FixtureActivity::class.java).setup()
        val activity = controller.get(); val all = views(activity.window.decorView)
        val fields = all.filterIsInstance<EditText>(); fields[0].setText("192.168.1.2"); fields[1].setText("123456")
        all.filterIsInstance<Button>().first { it.text == "配对 / 连接" }.performClick()
        assertTrue(FixtureActivity.connected.await(3,TimeUnit.SECONDS))
        val pair = FixtureActivity.calls.first { it.getString("action") == "pair" }
        assertEquals("192.168.1.2:8443",pair.getString("endpoint")); assertFalse(pair.has("cert_sha256"))
        assertEquals("123456",pair.getString("pair_code"))
        controller.pause()
        assertTrue(FixtureActivity.unbound.await(3,TimeUnit.SECONDS)); assertEquals("",fields[1].text.toString())
        assertFalse(FixtureActivity.calls.any { it.optString("action") in listOf("start","pcm") })
        controller.stop().destroy()
    }
    @Test fun reconnectCancelsActiveRecordingWithoutFinalizingOrRestarting() {
        val controller = Robolectric.buildActivity(FixtureActivity::class.java).setup()
        try {
            val activity=controller.get()
            val sending=RemoteMicrophoneActivity::class.java.getDeclaredField("sending").apply{isAccessible=true}.get(activity) as java.util.concurrent.atomic.AtomicBoolean
            sending.set(true) // OS fixture: an active recorder/UUID, not a disconnected idle page.
            views(activity.window.decorView).filterIsInstance<Button>().first{it.text.toString().startsWith("断线重连")}.performClick()
            assertFalse(sending.get())
            assertTrue(FixtureActivity.connected.await(3,TimeUnit.SECONDS))
            assertEquals(listOf("disconnect","connect"),FixtureActivity.calls.map{it.getString("action")})
            assertFalse(FixtureActivity.calls.any{it.optString("action") in listOf("stop","start","pcm")})
        }finally{controller.pause().stop().destroy()}
    }
    @Test fun ordinaryStopHungBlocksRestartAndDuplicateStopIsDeduped() {
        FixtureActivity.stopRelease = CountDownLatch(1)
        val controller = Robolectric.buildActivity(FixtureActivity::class.java).setup()
        try {
            val activity = controller.get()
            val sending = atomicField(activity, "sending"); val stopping = atomicField(activity, "stopping")
            clickButton(activity, "说完了")
            assertTrue(FixtureActivity.stopEntered.await(3, TimeUnit.SECONDS)) // native stop queued + hung on the worker
            assertTrue(stopping.get())
            assertFalse(sending.get()) // sending revoked before recorder.stop()/queueing
            clickButton(activity, "说完了") // duplicate ordinary stop: claimed already, queues nothing
            // Restart while stopping: rejected before any worker task / "start" call.
            RemoteMicrophoneActivity::class.java.getDeclaredMethod("startCapture").apply{isAccessible=true}.invoke(activity)
            assertFalse(sending.get())
            assertFalse(FixtureActivity.calls.any { it.getString("action") == "start" })
            FixtureActivity.stopRelease!!.countDown()
            awaitFalse(stopping) // worker finally releases the gate
            assertEquals(1, FixtureActivity.calls.count { it.getString("action") == "stop" })
            assertFalse(FixtureActivity.calls.any { it.getString("action") == "start" })
        } finally { FixtureActivity.stopRelease?.countDown(); controller.pause().stop().destroy() }
    }
    @Test fun focusLossUnbindAfterOrdinaryStopReachesRevokerImmediately() {
        FixtureActivity.stopRelease = CountDownLatch(1)
        val controller = Robolectric.buildActivity(FixtureActivity::class.java).setup()
        try {
            val activity = controller.get()
            clickButton(activity, "说完了")
            assertTrue(FixtureActivity.stopEntered.await(3, TimeUnit.SECONDS)) // ordinary stop still hung on worker
            controller.pause() // focus loss -> stopCapture(true) on the revoker, independent of the hung stop
            assertTrue(FixtureActivity.unbound.await(3, TimeUnit.SECONDS)) // reached revoker while stop still hung
            assertEquals(1, FixtureActivity.calls.count { it.getString("action") == "unbind" })
        } finally { FixtureActivity.stopRelease?.countDown(); controller.stop().destroy() }
    }
    @Test fun nativeStopThrowingReleasesGateInFinallyAndRestartReachesStart() {
        FixtureActivity.stopFails = true
        val controller = Robolectric.buildActivity(FixtureActivity::class.java).setup()
        try {
            val activity = controller.get()
            val stopping = atomicField(activity, "stopping")
            clickButton(activity, "说完了")
            assertTrue(FixtureActivity.stopped.await(3, TimeUnit.SECONDS))
            awaitFalse(stopping) // finally releases the gate even though the native stop threw
            assertEquals(1, FixtureActivity.calls.count { it.getString("action") == "stop" })
            // Gate reopened: a new startCapture is no longer rejected at the gate.
            RemoteMicrophoneActivity::class.java.getDeclaredMethod("startCapture").apply{isAccessible=true}.invoke(activity)
            assertTrue(FixtureActivity.started.await(3, TimeUnit.SECONDS))
        } finally { controller.pause().stop().destroy() }
    }
    @Test fun recordingRequiresExplicitMicrophonePermission() {
        val controller = Robolectric.buildActivity(FixtureActivity::class.java).setup()
        val activity = controller.get()
        views(activity.window.decorView).filterIsInstance<Button>().first { it.text == "开始说话（只发送给电脑）" }.performClick()
        assertArrayEquals(arrayOf(android.Manifest.permission.RECORD_AUDIO),shadowOf(activity).lastRequestedPermission?.requestedPermissions)
        assertFalse(FixtureActivity.calls.any { it.optString("action") == "start" })
        controller.pause().stop().destroy()
    }
}
