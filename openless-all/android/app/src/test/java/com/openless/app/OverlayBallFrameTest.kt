package com.openless.app

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.WindowManager
import android.widget.FrameLayout
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsConfiguration
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import com.openless.app.mainui.compose.designsystem.overlayGuideActions
import com.openless.app.mainui.compose.designsystem.overlayLegendAnchors
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows
import org.robolectric.annotation.Config

class OverlayBallFrameTest {
    private val idle = BallFrame(available = true)

    @Test fun unavailableVoiceEditIsDistinctFromNoneInEverySlot() {
        val directions = listOf("up", "left", "right", "down")
        val zh = listOf("上", "左", "右", "下")
        val en = listOf("Up", "Left", "Right", "Down")
        for (slot in directions.indices) {
            val actions = directions.associateWith { if (it == directions[slot]) "voice_edit" else "none" }
            val guide = OverlaySwipeGuide { actions.getValue(it) }

            assertEquals(directions.indices.map { if (it == slot) "pencil-off" else "minus" }, guide.legend)
            assertEquals(zh.indices.joinToString { i ->
                if (i == slot) "${zh[i]}: 语音编辑不可用" else "${zh[i]}: 无"
            }, guide.status(zh = true))
            assertEquals(en.indices.joinToString { i ->
                if (i == slot) "${en[i]}: Voice edit unavailable" else "${en[i]}: None"
            }, guide.status(zh = false))
        }
    }

    @Test fun unavailableDirectionKeepsTranslationAndCancellationInPlace() {
        val actions = mapOf("left" to "translation", "right" to "voice_edit", "down" to "none", "up" to "cancel")
        val guide = OverlaySwipeGuide { actions.getValue(it) }
        assertEquals(listOf("ban", "languages", "pencil-off", "minus"), guide.legend)
        assertEquals("上: 取消, 左: 翻译, 右: 语音编辑不可用, 下: 无", guide.status(zh = true))
        assertEquals("Up: Cancel, Left: Translate, Right: Voice edit unavailable, Down: None", guide.status(zh = false))
    }

    @Test fun guideIconsStayOnTheirPhysicalSwipeEdgesInLtrAndRtl() {
        val actions = mapOf("up" to "cancel", "left" to "translation", "right" to "voice_edit", "down" to "none")
        val guide = OverlaySwipeGuide { actions.getValue(it) }
        val glyph = IntSize(20, 20)
        val panel = IntSize(100, 100)
        val expected = listOf(
            "ban" to IntOffset(40, 0),
            "languages" to IntOffset(0, 40),
            "pencil-off" to IntOffset(80, 40),
            "minus" to IntOffset(40, 80),
        )
        for (direction in listOf(LayoutDirection.Ltr, LayoutDirection.Rtl)) {
            val positions = guide.legend.mapIndexed { index, icon ->
                icon to overlayLegendAnchors[index].align(glyph, panel, direction)
            }
            assertEquals(direction.name, expected, positions)
        }
    }

    @Test fun supportedDirectionsKeepTheirOwnIconsAndLabels() {
        val actions = mapOf("up" to "quick_note", "left" to "style_pack", "right" to "cancel", "down" to "translation")
        val guide = OverlaySwipeGuide { actions.getValue(it) }
        assertEquals(listOf("notebook-pen", "palette", "ban", "languages"), guide.legend)
        assertEquals("上: 速记, 左: 风格, 右: 取消, 下: 翻译", guide.status(zh = true))
        assertEquals("Up: Quick note, Left: Style, Right: Cancel, Down: Translate", guide.status(zh = false))
    }

    @Test fun tapAndGuideHaveDisjointReleases() {
        assertEquals(BallFrame.Release.Voice, idle.release(true, false))
        assertEquals(BallFrame.Release.Expand, idle.release(true, true))
        val panel = idle.copy(expanded = true)
        assertFalse(panel.mayExpand)
        assertEquals(BallFrame.Release.Close, panel.release(false, false))
        assertEquals(BallFrame.Release.Close, panel.release(true, true))
    }

    @Test fun dragSwipeHoldAndMirrorDoNotAcquireTapAuthority() {
        for (held in listOf(false, true)) {
            assertEquals(BallFrame.Release.Ignore, idle.release(false, held))
            assertEquals(BallFrame.Release.Ignore, idle.copy(tapMode = false).release(true, held))
            assertEquals(BallFrame.Release.Ignore, idle.copy(available = false).release(true, held))
        }
        val live = idle.copy(activeRequestId = 1L, visual = OverlayVisualState.Recording)
        assertFalse(live.mayExpand)
        assertEquals(BallFrame.Release.Voice, live.release(true, true))
        assertFalse(idle.copy(visual = OverlayVisualState.Processing).mayExpand)
    }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE, application = OverlayBallDispatchTest.TestApp::class)
class OverlayBallDispatchTest {
    class TestApp : Application(), OpenLessProducerCaptureOwner {
        val fake = OverlayProducerServiceRoutingTest.FakeBridge()
        var failObserve = false
        override val producerCaptureBridge = object : OpenLessProducerCaptureBridge by fake {
            override fun observe(owner: CaptureProducerOwner, callback: (String) -> Unit): AutoCloseable {
                check(!failObserve)
                return fake.observe(owner, callback)
            }
        }
    }

    private lateinit var service: OpenLessOverlayService
    private lateinit var ball: ComposeOverlayBall
    private val app get() = service.application as TestApp
    private val actions get() = app.fake.commands.map { it.getString("action") }

    private fun refresh() {
        service.javaClass.getDeclaredMethod("refreshExistingOverlayLayout", FrameLayout::class.java,
            WindowManager.LayoutParams::class.java).apply { isAccessible = true }
            .invoke(service, ball, ball.layoutParams)
    }

    private fun withBall(block: () -> Unit) {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().visible()
        val controller = Robolectric.buildService(OpenLessOverlayService::class.java).create()
        service = controller.get()
        ball = ComposeOverlayBall(service)
        val window = activity.get().window
        try {
            // Attach the real dispatch root, not a system overlay or a rendered composition.
            window.windowManager.addView(ball, WindowManager.LayoutParams().apply {
                type = WindowManager.LayoutParams.TYPE_APPLICATION_PANEL
                token = window.decorView.windowToken
            })
            Shadows.shadowOf(Looper.getMainLooper()).idle()
            assertTrue(ball.isAttachedToWindow)
            service.javaClass.getDeclaredField("iconButton").apply { isAccessible = true }.set(service, ball.face)
            refresh()
            assertTrue(ball.frame.mayClick && ball.frame.mayExpand)
            block()
            val beforeDetach = actions
            window.windowManager.removeViewImmediate(ball)
            assertFalse(ball.isAttachedToWindow || ball.frame.available)
            ball.performClick()
            assertEquals(beforeDetach, actions)
        } finally {
            if (ball.isAttachedToWindow) window.windowManager.removeViewImmediate(ball)
            controller.destroy()
            activity.pause().stop().destroy()
        }
    }

    private fun touch(action: Int, x: Float = 0f, count: Int = 1, firstId: Int = 0, held: Boolean = false,
        y: Float = 0f) {
        val duration = if (held) ViewConfiguration.getLongPressTimeout().toLong() else 0L
        val event = MotionEvent.obtain(1L, 1L + duration, action, count,
            Array(count) { i -> MotionEvent.PointerProperties().apply { id = firstId + i } },
            Array(count) { MotionEvent.PointerCoords().apply { this.x = x; this.y = y } },
            0, 0, 1f, 1f, 0, 0, 0, 0)
        try { assertTrue(ball.dispatchTouchEvent(event)) } finally { event.recycle() }
    }

    private fun interrupt(firstLift: Int, moveAfterLift: Boolean = true) {
        touch(MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), count = 2)
        touch(MotionEvent.ACTION_POINTER_UP or (firstLift shl MotionEvent.ACTION_POINTER_INDEX_SHIFT), count = 2)
        if (moveAfterLift) touch(MotionEvent.ACTION_MOVE, x = -1000f, firstId = 1 - firstLift)
        touch(MotionEvent.ACTION_UP, firstId = 1 - firstLift, held = true)
    }

    private fun confirmRecording() {
        val sid = "00000000-0000-0000-0000-000000000001"
        app.fake.event("started", app.fake.commands.single().getLong("requestId"), sid)
        service.onCapsuleStateChangedWithSession("recording", null, 0.5f, sid)
        assertEquals(OverlayVisualState.Recording, ball.frame.visual)
    }

    // The fixture has no composition. Observe the actual events forwarded to the
    // face and invoke the production click gate synchronously only on a real UP.
    private fun observeFace(onUp: () -> Unit = {}): List<Int> {
        val events = mutableListOf<Int>()
        ball.face.setOnTouchListener { _, event ->
            events += event.actionMasked
            if (event.actionMasked == MotionEvent.ACTION_UP) onUp()
            true
        }
        return events
    }

    private fun idleTap(callback: Boolean) = withBall {
        val side = (72 * service.resources.displayMetrics.density).toInt()
        ball.layout(0, 0, side, side)
        val center = side / 2f
        val slop = ViewConfiguration.get(service).scaledTouchSlop
        val up = if (callback) center else center + slop + 1f
        assertTrue(up < ball.width && (callback || up - center > slop))
        val idle = ball.frame
        val listener = Shadows.shadowOf(ball).onClickListener!!
        var clicks = 0
        ball.setOnClickListener { view ->
            clicks++
            listener.onClick(view)
        }
        val events = observeFace {
            if (callback) {
                ball.onButtonClick(idle)
                ball.onButtonClick(idle)
            }
            assertEquals(0, clicks)
        }
        touch(MotionEvent.ACTION_DOWN, center, y = center)
        // No MOVE: the service has not dragged, even if ButtonCore yields on UP.
        touch(MotionEvent.ACTION_UP, up, y = center)
        touch(MotionEvent.ACTION_UP, up, y = center)
        ball.onButtonClick(idle)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), events)
        assertEquals(1, clicks)
        assertEquals(listOf("start"), actions)
        assertEquals(app.fake.owner, app.fake.commandOwners.single())
        assertEquals(app.fake.commands.single().getLong("requestId"), ball.frame.activeRequestId)
        assertEquals(OverlayVisualState.Armed, ball.frame.visual)
        confirmRecording() // A second toggle while Armed would queue a stop.
        ball.onButtonClick(idle)
        assertEquals(listOf("start"), actions)
        assertEquals(1, clicks)
    }

    @Test fun idleUpBeyondSlopWithoutMoveOrCallbackStartsOnce() = idleTap(callback = false)

    @Test fun idleButtonCallbacksCannotDoubleToggle() = idleTap(callback = true)

    @Test fun onlyCurrentButtonHitKeepsExistingEdgeTolerance() = withBall {
        ball.layout(0, 0, 100, 100)
        val stale = ball.frame
        ball.render(OverlayVisualState.Idle, false, null)
        ball.render(OverlayVisualState.Idle, true, null)
        observeFace { ball.onButtonClick(stale) }
        touch(MotionEvent.ACTION_DOWN, 99f)
        touch(MotionEvent.ACTION_UP, 100f)
        assertTrue(actions.isEmpty())
        val current = ball.frame
        observeFace { ball.onButtonClick(current) }
        touch(MotionEvent.ACTION_DOWN, 99f)
        touch(MotionEvent.ACTION_UP, 100f)
        assertEquals(listOf("start"), actions)
    }

    @Test fun idleFallbackRequiresBothEndsInsideAndNativeApproval() = withBall {
        ball.layout(0, 0, 100, 100)
        val events = observeFace()
        touch(MotionEvent.ACTION_DOWN, 50f)
        touch(MotionEvent.ACTION_UP, 100f)
        touch(MotionEvent.ACTION_DOWN, -1f)
        touch(MotionEvent.ACTION_UP, 50f)
        touch(MotionEvent.ACTION_DOWN, 50f)
        touch(MotionEvent.ACTION_MOVE, 80f)
        touch(MotionEvent.ACTION_UP, 80f)
        assertEquals(MotionEvent.ACTION_CANCEL, events.last())
        touch(MotionEvent.ACTION_DOWN, 50f)
        touch(MotionEvent.ACTION_CANCEL, 50f)
        touch(MotionEvent.ACTION_UP, 50f)
        touch(MotionEvent.ACTION_DOWN, 50f)
        interrupt(1, moveAfterLift = false)
        touch(MotionEvent.ACTION_DOWN, 50f)
        touch(MotionEvent.ACTION_UP, 50f, firstId = 1)
        assertTrue(actions.isEmpty())
        assertFalse(ball.frame.expanded)
        touch(MotionEvent.ACTION_DOWN, 50f)
        touch(MotionEvent.ACTION_UP, 50f)
        assertEquals(listOf("start"), actions)
    }

    @Test fun idleHitCannotSurviveAvailabilityLossOrRebindDuringUp() = withBall {
        ball.layout(0, 0, 100, 100)
        for (rebind in listOf(false, true)) {
            val idle = ball.frame
            val events = observeFace {
                ball.onButtonClick(idle)
                if (rebind) {
                    service.javaClass.getDeclaredMethod("revokeNativeRoot").apply { isAccessible = true }.invoke(service)
                    refresh()
                } else {
                    ball.render(OverlayVisualState.Idle, false, null)
                    ball.render(OverlayVisualState.Idle, true, null)
                }
                ball.onButtonClick(ball.frame)
            }
            touch(MotionEvent.ACTION_DOWN)
            touch(MotionEvent.ACTION_UP)
            assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), events)
            assertTrue(idle == ball.frame && idle !== ball.frame)
            ball.onButtonClick(idle)
            assertTrue(actions.isEmpty())
        }
        ball.onButtonClick(ball.frame)
        assertEquals(listOf("start"), actions)
    }

    // Save the exact actions passed to OpenLessOverlayControl, not a fresh
    // lookup of ball.frame at invocation time. This fixture does not compose.
    private fun reboundButton(expand: Boolean) = withBall {
        val old = ball.buttonBinding
        val oldOwner = app.fake.owner!!
        service.javaClass.getDeclaredMethod("revokeNativeRoot").apply { isAccessible = true }.invoke(service)
        assertFalse(ball.frame.available)
        refresh()
        val current = ball.buttonBinding
        assertTrue(ball.isAttachedToWindow && oldOwner != app.fake.owner)
        assertEquals(old.snapshot, current.snapshot)
        assertTrue(old.snapshot !== current.snapshot)
        assertTrue(old.onClick != current.onClick && old.onExpand != current.onExpand)

        old.onClick()
        assertFalse(checkNotNull(old.onExpand).invoke())
        assertTrue(actions.isEmpty() && !ball.frame.expanded)
        if (expand) {
            assertTrue(checkNotNull(current.onExpand).invoke())
            assertTrue(ball.frame.expanded)
            assertTrue(actions.isEmpty())
        } else {
            current.onClick()
            assertEquals(listOf("start"), actions)
            assertEquals(app.fake.owner, app.fake.commandOwners.single())
        }
    }

    @Test fun equalIdleRebindOnlyAcceptsNewClick() = reboundButton(expand = false)

    @Test fun equalIdleRebindOnlyAcceptsNewExpand() = reboundButton(expand = true)

    // Use the production semantics installer without mounting a Compose tree. Keep the
    // registered action itself: looking up the current node would hide stale callbacks.
    private fun guideActions(): SemanticsConfiguration {
        val binding = ball.buttonBinding
        return SemanticsConfiguration().apply {
            overlayGuideActions(binding.onExpand, binding.onCollapse)
        }
    }

    private fun openGuide(): () -> Boolean {
        val closed = guideActions()
        assertFalse(closed.contains(SemanticsActions.Collapse))
        val expand = checkNotNull(closed[SemanticsActions.Expand].action)
        assertTrue(expand())
        assertFalse(expand())
        assertTrue(ball.frame.expanded)
        val panel = guideActions()
        assertFalse(panel.contains(SemanticsActions.Expand))
        return checkNotNull(panel[SemanticsActions.Collapse].action)
    }

    private fun checkGuideCollapse() {
        val listener = Shadows.shadowOf(ball).onClickListener!!
        var clicks = 0
        ball.setOnClickListener { view -> clicks++; listener.onClick(view) }
        for (state in listOf(OverlayVisualState.Idle, OverlayVisualState.Error)) {
            ball.render(state, true, null)
            val collapse = openGuide()
            val first = ball.buttonBinding
            ball.render(state, true, null)
            assertTrue(first === ball.buttonBinding)
            assertTrue(collapse())
            assertEquals(first.snapshot.copy(expanded = false), ball.frame)
            assertFalse(collapse())

            val current = openGuide()
            val second = ball.buttonBinding
            assertEquals(first.snapshot, second.snapshot)
            assertTrue(first.snapshot !== second.snapshot)
            assertFalse(collapse())
            assertTrue(second === ball.buttonBinding)
            assertTrue(current())
            assertFalse(ball.frame.expanded)

            val beforeClick = openGuide()
            ball.buttonBinding.onClick()
            assertFalse(ball.frame.expanded)
            assertFalse(beforeClick())
        }
        assertEquals(0, clicks)
        assertTrue(actions.isEmpty() && app.fake.commandOwners.isEmpty())
    }

    @Test fun tapGuideCollapseAcknowledgesOnlyItsOwnPanel() = withBall { checkGuideCollapse() }

    @Test fun holdGuideCollapseAcknowledgesOnlyItsOwnPanel() = withHoldMode { checkGuideCollapse() }

    @Test fun retiredCollapseCannotToggleTheNextRecording() = withBall {
        val collapse = openGuide()
        assertTrue(collapse())
        ball.buttonBinding.onClick()
        val request = checkNotNull(ball.frame.activeRequestId)
        assertFalse(collapse())
        confirmRecording()
        assertEquals(listOf("start"), actions)
        assertFalse(collapse())
        assertTrue(ball.frame.available)
        ball.buttonBinding.onClick()
        assertFalse(ball.frame.available)
        assertFalse(collapse())
        assertEquals(listOf("start", "stop"), actions)
        assertTrue(app.fake.commands.all { it.getLong("requestId") == request })
        assertTrue(app.fake.commandOwners.all { it == app.fake.owner })
    }

    @Test fun mirrorAndEqualRootRebindRetireCollapseWithoutDisablingNewPanel() = withBall {
        val beforeMirror = openGuide()
        val mirror = "00000000-0000-0000-0000-000000000002"
        service.onCapsuleStateChangedWithSession("recording", null, 0.5f, mirror)
        assertFalse(ball.frame.available || ball.frame.expanded)
        assertFalse(guideActions().contains(SemanticsActions.Collapse))
        assertFalse(beforeMirror())
        service.onCapsuleStateChangedWithSession("idle", null, 0f, mirror)
        val beforeRebind = openGuide()
        val panel = ball.frame
        assertFalse(beforeMirror())
        assertTrue(panel === ball.frame)

        val owner = app.fake.owner!!
        service.javaClass.getDeclaredMethod("revokeNativeRoot").apply { isAccessible = true }.invoke(service)
        assertFalse(ball.isEnabled || ball.frame.available || ball.frame.expanded)
        assertFalse(beforeRebind())
        refresh()
        assertTrue(owner != app.fake.owner)
        val current = openGuide()
        val replacement = ball.frame
        assertTrue(panel == replacement && panel !== replacement)
        assertFalse(beforeRebind())
        assertTrue(replacement === ball.frame)
        assertTrue(current())
        assertFalse(ball.frame.expanded)
        assertTrue(actions.isEmpty() && app.fake.commandOwners.isEmpty())
    }

    @Test fun removedWindowRejectsRetainedCollapse() {
        lateinit var collapse: () -> Boolean
        withBall { collapse = openGuide() }
        assertFalse(ball.isAttachedToWindow)
        assertFalse(collapse())
        assertFalse(ball.frame.expanded)
    }

    @Test fun duplicateIdleProjectionDuringPressKeepsButtonAuthority() = withBall {
        ball.layout(0, 0, 100, 100)
        val binding = ball.buttonBinding
        observeFace { binding.onClick() }
        touch(MotionEvent.ACTION_DOWN, 99f)
        ball.render(OverlayVisualState.Idle, true, null)
        assertTrue(binding === ball.buttonBinding)
        touch(MotionEvent.ACTION_UP, 100f)
        assertEquals(listOf("start"), actions)
    }

    @Test fun idleReleaseCannotStopRequestStartedDuringFeedback() = withBall {
        ball.layout(0, 0, 100, 100)
        val idle = ball.frame
        val events = observeFace {
            assertTrue(ball.performClick())
            ball.onButtonClick(idle)
            ball.onButtonClick(ball.frame)
        }
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), events)
        confirmRecording()
        assertEquals(listOf("start"), actions)
    }

    private fun readyDuringTap(recomposed: Boolean) = withBall {
        assertTrue(ball.performClick())
        val armed = ball.frame
        val request = app.fake.commands.single().getLong("requestId")
        assertEquals(OverlayVisualState.Armed, armed.visual)
        assertEquals(request, armed.activeRequestId)
        val events = observeFace {
            val callback = if (recomposed) ball.frame else armed
            ball.onButtonClick(callback)
            ball.onButtonClick(callback)
        }
        touch(MotionEvent.ACTION_DOWN)
        confirmRecording()
        val recording = ball.frame
        assertEquals(request, recording.activeRequestId)
        if (recomposed) touch(MotionEvent.ACTION_MOVE, x = 1f)
        touch(MotionEvent.ACTION_UP)
        touch(MotionEvent.ACTION_UP)
        ball.onButtonClick(armed)
        ball.onButtonClick(recording)
        val expected = mutableListOf(MotionEvent.ACTION_DOWN)
        if (recomposed) expected += MotionEvent.ACTION_MOVE
        expected += MotionEvent.ACTION_UP
        assertEquals(expected, events)
        assertEquals(listOf("start", "stop"), actions)
        assertEquals(request, app.fake.commands.last().getLong("requestId"))
        assertEquals("00000000-0000-0000-0000-000000000001", app.fake.commands.last().getString("sessionId"))
        assertFalse(ball.frame.available)
    }

    @Test fun readyBeforeUpAcceptsArmedCallbackOnce() = readyDuringTap(recomposed = false)

    @Test fun readyBeforeMoveAcceptsRecordingCallbackOnce() = readyDuringTap(recomposed = true)

    private fun auxiliarySwipe(action: String, beforeUp: () -> Unit = {}) {
        val prefs = app.filesDir.resolve("OpenLess/preferences.json")
        prefs.parentFile!!.mkdirs()
        prefs.writeText("""{"androidOverlayGestureActions":{"left":"$action"}}""")
        try {
            touch(MotionEvent.ACTION_DOWN)
            touch(MotionEvent.ACTION_MOVE, x = -1000f)
            assertEquals(OverlayVisualState.Processing, ball.frame.visual)
            beforeUp()
            touch(MotionEvent.ACTION_UP, x = -1000f)
        } finally { prefs.delete() }
    }

    private fun rejectedAuxiliary(action: String): Long {
        assertTrue(ball.performClick())
        val initial = ball.buttonBinding
        auxiliarySwipe(action)
        assertEquals(listOf("start"), actions)
        assertEquals(OverlayVisualState.Armed, ball.frame.visual)
        assertTrue(ball.frame.available && initial.snapshot == ball.frame && initial !== ball.buttonBinding)
        initial.onClick() // A previous Armed callback cannot queue a stop.
        assertTrue(ball.frame.available)
        return app.fake.commands.single().getLong("requestId")
    }

    private fun stopAfterRejectedSwipe(action: String, ready: Boolean) = withBall {
        val request = rejectedAuxiliary(action)
        val armed = ball.buttonBinding
        val owner = app.fake.owner
        val sid = "00000000-0000-0000-0000-000000000001"
        val listener = Shadows.shadowOf(ball).onClickListener!!
        var clicks = 0
        ball.setOnClickListener { view -> clicks++; listener.onClick(view) }
        val events = observeFace {
            armed.onClick()
            ball.buttonBinding.onClick()
            assertEquals(0, clicks)
        }
        touch(MotionEvent.ACTION_DOWN)
        app.fake.event("started", request, sid)
        app.fake.event("started", request, sid)
        assertTrue(armed === ball.buttonBinding)
        if (ready) {
            service.onCapsuleStateChangedWithSession("recording", null, 0.5f, sid)
            val recording = ball.buttonBinding
            service.onCapsuleStateChangedWithSession("recording", null, 0.5f, sid)
            assertEquals(OverlayVisualState.Recording, ball.frame.visual)
            assertTrue(recording === ball.buttonBinding)
        }
        val beforeUp = ball.buttonBinding
        touch(MotionEvent.ACTION_UP)
        touch(MotionEvent.ACTION_UP)
        beforeUp.onClick()
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), events)
        assertEquals(1, clicks)
        assertEquals(listOf("start", "stop"), actions)
        assertEquals(owner, app.fake.commandOwners.last())
        assertEquals(request, app.fake.commands.last().getLong("requestId"))
        assertEquals(sid, app.fake.commands.last().getString("sessionId"))
        assertFalse(ball.frame.available)
    }

    @Test fun rejectedStyleThenStartedDuringStopTapsOnce() = stopAfterRejectedSwipe("style_pack", false)

    @Test fun rejectedVoiceEditThenStartedAndReadyDuringStopTapsOnce() = stopAfterRejectedSwipe("voice_edit", true)

    @Test fun restoredPressStillRejectsAvailabilityLossMultiplePointersAndCancel() = withBall {
        val request = rejectedAuxiliary("style_pack")
        val events = observeFace { ball.buttonBinding.onClick() }
        touch(MotionEvent.ACTION_DOWN)
        ball.render(OverlayVisualState.Armed, false, request)
        confirmRecording()
        touch(MotionEvent.ACTION_UP)
        assertEquals(MotionEvent.ACTION_CANCEL, events.last())
        touch(MotionEvent.ACTION_DOWN)
        interrupt(1)
        assertEquals(listOf("start"), actions)
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_CANCEL)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "cancel"), actions)
    }

    @Test fun restoredPressCannotClickThroughTerminalMirrorOrReplacement() = withBall {
        val request = rejectedAuxiliary("voice_edit")
        val mirror = "00000000-0000-0000-0000-000000000002"
        touch(MotionEvent.ACTION_DOWN)
        app.fake.event("error", request, null)
        assertEquals(OverlayVisualState.Error, ball.frame.visual)
        service.onCapsuleStateChangedWithSession("recording", null, 0.5f, mirror)
        assertFalse(ball.frame.available || ball.frame.active)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start"), actions)
        service.onCapsuleStateChangedWithSession("idle", null, 0f, mirror)
        assertTrue(ball.performClick())
        touch(MotionEvent.ACTION_DOWN)
        val previous = app.fake.owner
        service.javaClass.getDeclaredMethod("revokeNativeRoot").apply { isAccessible = true }.invoke(service)
        refresh()
        assertTrue(previous != app.fake.owner && ball.performClick())
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "start", "start"), actions)
        assertTrue(ball.frame.available && ball.frame.active)
    }

    @Test fun boundAuxiliaryRetiresOnlyItsOwnPreview() = withBall {
        assertTrue(ball.performClick())
        confirmRecording()
        val sid = "00000000-0000-0000-0000-000000000001"
        auxiliarySwipe("style_pack")
        assertEquals(OverlayVisualState.Recording, ball.frame.visual)
        auxiliarySwipe("voice_edit") {
            val preview = ball.buttonBinding
            service.onCapsuleStateChangedWithSession("transcribing", null, 0f, sid)
            assertTrue(preview === ball.buttonBinding)
        }
        assertEquals(OverlayVisualState.Processing, ball.frame.visual)
        assertEquals(listOf("start", "style", "voice_edit"), actions)
        auxiliarySwipe("style_pack") {
            app.fake.event("error", checkNotNull(ball.frame.activeRequestId), sid)
        }
        assertEquals(OverlayVisualState.Error, ball.frame.visual)
        assertFalse(ball.frame.active)
        assertEquals(listOf("start", "style", "voice_edit"), actions)
    }

    private fun readyBeforeDown(staleCallback: Boolean) = withBall {
        assertTrue(ball.performClick())
        val armed = ball.frame
        confirmRecording()
        val recording = ball.frame
        val listener = Shadows.shadowOf(ball).onClickListener!!
        var clicks = 0
        ball.setOnClickListener { view ->
            clicks++
            listener.onClick(view)
        }
        val events = observeFace {
            val callback = if (staleCallback) armed else recording
            ball.onButtonClick(callback)
            ball.onButtonClick(callback)
            assertEquals(0, clicks)
        }
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP)
        touch(MotionEvent.ACTION_UP)
        ball.onButtonClick(armed)
        ball.onButtonClick(recording)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), events)
        assertEquals(1, clicks)
        assertEquals(listOf("start", "stop"), actions)
        assertEquals(armed.activeRequestId, app.fake.commands.last().getLong("requestId"))
        assertEquals(app.fake.commandOwners.first(), app.fake.commandOwners.last())
    }

    @Test fun readyJustBeforeDownWithArmedCallbackStopsOnce() = readyBeforeDown(staleCallback = true)

    @Test fun readyBeforeDownWithCurrentCallbackStopsOnce() = readyBeforeDown(staleCallback = false)

    private fun yieldedStop(unconfiguredDirection: Boolean) = withBall {
        assertTrue(ball.performClick())
        confirmRecording()
        val recording = ball.frame
        val slop = ViewConfiguration.get(service).scaledTouchSlop
        val threshold = (56 * service.resources.displayMetrics.density).toInt()
        val dx = if (unconfiguredDirection) threshold + slop else -(slop + 1)
        assertTrue(if (unconfiguredDirection) dx > slop else -dx in (slop + 1) until threshold)
        val events = observeFace() // ButtonCore yielded on MOVE: no click on UP.
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_MOVE, x = dx.toFloat())
        assertEquals(listOf("start"), actions)
        touch(MotionEvent.ACTION_UP, x = dx.toFloat())
        touch(MotionEvent.ACTION_UP, x = dx.toFloat())
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP), events)
        assertEquals(listOf("start", "stop"), actions)
        val stop = app.fake.commands.last()
        assertEquals(recording.activeRequestId, stop.getLong("requestId"))
        assertEquals("00000000-0000-0000-0000-000000000001", stop.getString("sessionId"))
        assertFalse(stop.getBoolean("translation") || stop.getBoolean("quickNote"))
    }

    @Test fun aboveSlopBelowLeftSwipeThresholdStopsWithoutCallback() = yieldedStop(false)

    @Test fun unconfiguredRightSwipeStopsWithoutCallback() = yieldedStop(true)

    @Test fun lostAvailabilityDuringForwardedUpRevokesStopEvenAfterRecovery() = withBall {
        assertTrue(ball.performClick())
        confirmRecording()
        val recording = ball.frame
        val events = observeFace {
            ball.onButtonClick(recording)
            ball.render(recording.visual, false, recording.activeRequestId)
            ball.render(recording.visual, true, recording.activeRequestId)
        }
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), events)
        assertEquals(listOf("start"), actions)
        ball.onButtonClick(recording)
        assertEquals(listOf("start"), actions)
        ball.onButtonClick(ball.frame)
        assertEquals(listOf("start", "stop"), actions)
    }

    @Test fun rebindDuringForwardedUpCannotStopReplacement() = withBall {
        assertTrue(ball.performClick())
        confirmRecording()
        val recording = ball.frame
        val events = observeFace {
            service.javaClass.getDeclaredMethod("revokeNativeRoot").apply { isAccessible = true }.invoke(service)
            refresh()
            assertTrue(ball.performClick())
            ball.onButtonClick(recording)
        }
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), events)
        assertTrue(app.fake.commandOwners.first() != app.fake.commandOwners.last())
        assertTrue(ball.frame.active && recording.activeRequestId != ball.frame.activeRequestId)
        ball.onButtonClick(recording)
        assertTrue(ball.frame.available)
        assertEquals(listOf("start", "start"), actions)
    }

    @Test fun noCallbackDoesNotTurnDragOrInterruptedRecordingIntoTap() = withBall {
        val events = observeFace()
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_MOVE, x = 100f)
        touch(MotionEvent.ACTION_UP, x = 100f)
        assertEquals(MotionEvent.ACTION_CANCEL, events.last())
        assertTrue(actions.isEmpty())
        assertTrue(ball.performClick())
        confirmRecording()
        touch(MotionEvent.ACTION_DOWN)
        interrupt(0)
        assertEquals(MotionEvent.ACTION_CANCEL, events.last())
        assertEquals(listOf("start"), actions)
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_CANCEL)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "cancel"), actions)
    }

    private fun replaceDuringTap(rebind: Boolean, tail: Int) = withBall {
        assertTrue(ball.performClick())
        val armed = ball.frame
        val owner = app.fake.owner
        val events = observeFace { ball.onButtonClick(ball.frame) }
        touch(MotionEvent.ACTION_DOWN)
        if (rebind) {
            service.javaClass.getDeclaredMethod("revokeNativeRoot").apply { isAccessible = true }.invoke(service)
            refresh()
        } else {
            app.fake.event("cancelled", armed.activeRequestId!!, null)
        }
        assertEquals(rebind, owner != app.fake.owner)
        assertTrue(ball.performClick())
        val request = app.fake.commands.last().getLong("requestId")
        assertTrue(request != armed.activeRequestId)
        val sid = "00000000-0000-0000-0000-000000000002"
        app.fake.event("started", request, sid)
        service.onCapsuleStateChangedWithSession("recording", null, 0.5f, sid)
        touch(tail)
        ball.onButtonClick(armed)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_CANCEL), events)
        assertEquals(listOf("start", "start"), actions)
        assertTrue(ball.frame.available && ball.frame.activeRequestId == request)
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "start", "stop"), actions)
        assertEquals(request, app.fake.commands.last().getLong("requestId"))
    }

    @Test fun sameBindingReplacementRejectsOldUp() = replaceDuringTap(false, MotionEvent.ACTION_UP)

    @Test fun sameBindingReplacementRejectsOldCancel() = replaceDuringTap(false, MotionEvent.ACTION_CANCEL)

    @Test fun sameRootRebindRejectsOldUp() = replaceDuringTap(true, MotionEvent.ACTION_UP)

    @Test fun stopAndRestartCannotInheritSwipeFromReadyPress() = withBall {
        assertTrue(ball.performClick())
        val armed = ball.frame
        val events = observeFace { ball.onButtonClick(ball.frame) }
        touch(MotionEvent.ACTION_DOWN)
        confirmRecording()
        val recording = ball.frame
        touch(MotionEvent.ACTION_MOVE, x = -1000f)
        assertEquals(OverlayVisualState.Processing, ball.frame.visual)
        assertTrue(ball.performClick())
        assertFalse(ball.frame.available)
        app.fake.event("completed", armed.activeRequestId!!, app.fake.commands.last().getString("sessionId"))
        assertTrue(ball.performClick())
        val request = app.fake.commands.last().getLong("requestId")
        val sid = "00000000-0000-0000-0000-000000000002"
        app.fake.event("started", request, sid)
        service.onCapsuleStateChangedWithSession("recording", null, 0.5f, sid)
        touch(MotionEvent.ACTION_UP)
        ball.onButtonClick(recording)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_CANCEL), events)
        assertEquals(listOf("start", "stop", "start"), actions)
        assertTrue(ball.frame.available && ball.frame.activeRequestId == request)
    }

    @Test fun readyDoesNotConvertCancellationIntoStop() = withBall {
        assertTrue(ball.performClick())
        val events = observeFace { ball.onButtonClick(ball.frame) }
        touch(MotionEvent.ACTION_DOWN)
        confirmRecording()
        touch(MotionEvent.ACTION_CANCEL)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_CANCEL), events)
        assertEquals(listOf("start", "cancel"), actions)
    }

    @Test fun readyDoesNotTransferApprovalToAnotherPointer() = withBall {
        assertTrue(ball.performClick())
        val events = observeFace { ball.onButtonClick(ball.frame) }
        touch(MotionEvent.ACTION_DOWN)
        confirmRecording()
        touch(MotionEvent.ACTION_UP, firstId = 1)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_CANCEL), events)
        assertEquals(listOf("start"), actions)
    }

    @Test fun interveningUnavailableFrameBreaksContinuityEvenWithSameRequestId() = withBall {
        assertTrue(ball.performClick())
        val armed = ball.frame
        val events = observeFace { ball.onButtonClick(armed) }
        touch(MotionEvent.ACTION_DOWN)
        ball.render(OverlayVisualState.Armed, false, armed.activeRequestId)
        confirmRecording()
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_CANCEL), events)
        assertEquals(listOf("start"), actions)
    }

    private fun terminalErrorDuringPreview(cancelPreview: Boolean, tail: () -> Unit) = withBall {
        assertTrue(ball.performClick())
        confirmRecording()
        val request = checkNotNull(ball.frame.activeRequestId)
        touch(MotionEvent.ACTION_DOWN)
        if (cancelPreview) {
            touch(MotionEvent.ACTION_MOVE, y = -1000f)
            assertEquals(OverlayVisualState.Error, ball.frame.visual)
        } else {
            touch(MotionEvent.ACTION_MOVE, x = -1000f)
            assertEquals(OverlayVisualState.Processing, ball.frame.visual)
        }
        assertEquals(request, ball.frame.activeRequestId)
        app.fake.event("error", request, "00000000-0000-0000-0000-000000000001")
        val failure = ball.buttonBinding
        assertEquals(OverlayVisualState.Error, failure.snapshot.visual)
        assertFalse(failure.snapshot.active)

        tail()
        assertTrue(failure === ball.buttonBinding)
        assertFalse(ball.frame.expanded)
        assertEquals("circle-x" to "出错或取消", ball.frame.visualFeedback(zh = true))
        assertEquals("circle-x" to "Error or cancellation", ball.frame.visualFeedback(zh = false))
        assertEquals(listOf("start"), actions)

        ball.layout(0, 0, 100, 100)
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "start"), actions)
        assertEquals(OverlayVisualState.Armed, ball.frame.visual)
        assertTrue(checkNotNull(ball.frame.activeRequestId) != request)
    }

    @Test fun staleSwipeUpKeepsTerminalError() = terminalErrorDuringPreview(false) {
        touch(MotionEvent.ACTION_UP)
    }

    @Test fun staleSwipeCancelKeepsTerminalError() = terminalErrorDuringPreview(false) {
        touch(MotionEvent.ACTION_CANCEL)
    }

    @Test fun secondPointerCannotDismissErrorAfterCancelPreview() = terminalErrorDuringPreview(true) {
        interrupt(1)
    }

    @Test fun secondPointerDropsPreviewAndTailButNextSingleSwipeCommits() = withBall {
        assertTrue(ball.performClick())
        confirmRecording()
        for (firstLift in 0..1) {
            touch(MotionEvent.ACTION_DOWN)
            touch(MotionEvent.ACTION_MOVE, x = -1000f)
            assertEquals(OverlayVisualState.Processing, ball.frame.visual)
            interrupt(firstLift)
            assertEquals(listOf("start"), actions)
            assertEquals(OverlayVisualState.Recording, ball.frame.visual)
        }
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_MOVE, x = -1000f)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "stop"), actions)
        assertTrue(app.fake.commands.last().getBoolean("translation"))
        assertFalse(ball.frame.available)
    }

    private fun withHoldMode(block: () -> Unit) = withBall {
        val prefs = app.filesDir.resolve("OpenLess/preferences.json")
        prefs.parentFile!!.mkdirs()
        prefs.writeText("""{"androidOverlayActivationMode":"long_press"}""")
        try {
            refresh()
            assertFalse(ball.frame.tapMode)
            block()
        } finally { prefs.delete() }
    }

    private fun resumeHold(firstLift: Int, readyDuringRetry: Boolean = false) = withHoldMode {
        val events = observeFace()
        touch(MotionEvent.ACTION_DOWN)
        val owner = app.fake.commandOwners.single()
        val request = app.fake.commands.single().getLong("requestId")
        if (!readyDuringRetry) confirmRecording()
        interrupt(firstLift)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start"), actions)
        assertTrue(ball.frame.available && ball.frame.activeRequestId == request)

        touch(MotionEvent.ACTION_DOWN)
        if (readyDuringRetry) confirmRecording()
        assertEquals(listOf("start"), actions)
        assertEquals(OverlayVisualState.Recording, ball.frame.visual)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "stop"), actions)
        val stop = app.fake.commands.last()
        assertEquals(owner, app.fake.commandOwners.last())
        assertEquals(request, stop.getLong("requestId"))
        assertEquals("00000000-0000-0000-0000-000000000001", stop.getString("sessionId"))
        assertFalse(stop.getBoolean("translation") || stop.getBoolean("quickNote"))
        assertFalse(ball.frame.available)
        touch(MotionEvent.ACTION_UP)
        touch(MotionEvent.ACTION_DOWN) // Already ending.
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "stop"), actions)
        assertTrue(events.isEmpty())
    }

    @Test fun firstFingerLiftsThenFreshHoldStopsOnce() = resumeHold(0)

    @Test fun secondFingerLiftsThenFreshHoldStopsOnce() = resumeHold(1)

    @Test fun startedAndReadyDuringFreshHoldStopOnce() = resumeHold(1, readyDuringRetry = true)

    @Test fun interruptedHoldDoesNotStopOrCancelButRealCancelStillWorks() = withHoldMode {
        touch(MotionEvent.ACTION_DOWN)
        confirmRecording()
        interrupt(1, moveAfterLift = false)
        touch(MotionEvent.ACTION_CANCEL)
        assertEquals(listOf("start"), actions)
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_CANCEL)
        assertEquals(listOf("start", "cancel"), actions)
        app.fake.event("cancelled", app.fake.commands.first().getLong("requestId"), "00000000-0000-0000-0000-000000000001")
        touch(MotionEvent.ACTION_DOWN)
        app.fake.event("started", app.fake.commands.last().getLong("requestId"), "00000000-0000-0000-0000-000000000002")
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "cancel", "start", "stop"), actions)
    }

    @Test fun resumedHoldStillCommitsSwipeInsteadOfPlainStop() = withHoldMode {
        touch(MotionEvent.ACTION_DOWN)
        confirmRecording()
        interrupt(0)
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_MOVE, x = -1000f)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "stop"), actions)
        assertTrue(app.fake.commands.last().getBoolean("translation"))
    }

    @Test fun holdCannotAcquireMirrorOrFinishRevokedPressOnReboundRoot() = withHoldMode {
        val mirror = "00000000-0000-0000-0000-000000000002"
        service.onCapsuleStateChangedWithSession("recording", null, 0.5f, mirror)
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP)
        assertFalse(ball.frame.available || ball.frame.active)
        assertTrue(actions.isEmpty())
        service.onCapsuleStateChangedWithSession("idle", null, 0f, mirror)
        touch(MotionEvent.ACTION_DOWN)
        confirmRecording()
        interrupt(1)
        touch(MotionEvent.ACTION_DOWN)
        val oldTouch = Shadows.shadowOf(ball).onTouchListener!!
        val oldOwner = app.fake.owner
        val oldRequest = ball.frame.activeRequestId
        service.javaClass.getDeclaredMethod("revokeNativeRoot").apply { isAccessible = true }.invoke(service)
        assertFalse(ball.frame.available)
        refresh()
        assertTrue(oldOwner != app.fake.owner)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start"), actions)
        touch(MotionEvent.ACTION_DOWN)
        val replacement = app.fake.commands.last().getLong("requestId")
        assertTrue(oldRequest != replacement)
        val lateUp = MotionEvent.obtain(1L, 2L, MotionEvent.ACTION_UP, 0f, 0f, 0)
        try { oldTouch.onTouch(ball, lateUp) } finally { lateUp.recycle() }
        assertTrue(ball.frame.available && ball.frame.activeRequestId == replacement)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf("start", "start"), actions)
        app.fake.event("started", replacement, "00000000-0000-0000-0000-000000000003")
        assertEquals(listOf("start", "start", "stop"), actions)
        assertEquals(replacement, app.fake.commands.last().getLong("requestId"))
        assertEquals(app.fake.owner, app.fake.commandOwners.last())
    }

    @Test fun interruptedTapStillWaitsForApprovedButtonRelease() = withBall {
        assertTrue(ball.performClick())
        confirmRecording()
        val events = observeFace { assertEquals(listOf("start"), actions) }
        touch(MotionEvent.ACTION_DOWN)
        interrupt(1)
        assertEquals(listOf("start"), actions)
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP)
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_CANCEL,
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), events)
        assertEquals(listOf("start", "stop"), actions)
    }

    @Test fun failedRegistrationThenSameRootRetryRestoresGuideWithoutProducerFrame() = withBall {
        val oldClick = Shadows.shadowOf(ball).onClickListener!!
        touch(MotionEvent.ACTION_DOWN)
        fun revoke() = service.javaClass.getDeclaredMethod("revokeNativeRoot").apply { isAccessible = true }.invoke(service)
        revoke()
        assertFalse(ball.frame.available)
        app.failObserve = true
        refresh()
        assertFalse(ball.frame.mayClick || ball.frame.mayExpand)
        assertFalse(ball.performClick())
        app.failObserve = false
        refresh()
        assertTrue(ball.isAttachedToWindow && ball.frame.mayClick && ball.frame.mayExpand)
        oldClick.onClick(ball)
        touch(MotionEvent.ACTION_UP, held = true)
        assertFalse(ball.frame.expanded)
        assertTrue(actions.isEmpty())
        touch(MotionEvent.ACTION_DOWN)
        touch(MotionEvent.ACTION_UP, held = true)
        assertTrue(ball.frame.expanded)
        revoke()
        assertFalse(ball.frame.available || ball.frame.expanded)
        refresh()
        assertTrue(ball.performClick())
        assertEquals(listOf("start"), actions)
        touch(MotionEvent.ACTION_DOWN)
        revoke()
        refresh()
        assertTrue(ball.frame.mayExpand)
        // A late CANCEL from the revoked press must not end the replacement request.
        assertTrue(ball.performClick())
        touch(MotionEvent.ACTION_CANCEL)
        assertEquals(listOf("start", "start"), actions)
        assertEquals(app.fake.owner, app.fake.commandOwners.last())
        assertTrue(ball.frame.active && ball.frame.available)
    }
}
