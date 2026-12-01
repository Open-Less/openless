package com.openless.app.mainui.capture

import android.app.Application
import android.content.ClipboardManager
import android.content.Context
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import com.openless.app.mainui.components.NativeLevelMeter
import android.widget.TextView
import org.junit.After
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import java.util.Locale

/** Host effects only; no JNI, microphone or production Application. */
class FakeMainRecordingPort(var current: MainRecordingState = MainRecordingState(available = true)) : MainRecordingPort {
    var starts = 0
    var stops = 0
    var cancels = 0
    var autoTransition = true
    val visibility = mutableMapOf<Any, Boolean>()
    val listeners = mutableSetOf<(MainRecordingState) -> Unit>()
    val retiredListeners = mutableListOf<(MainRecordingState) -> Unit>()
    override fun setVisible(uiToken: Any, visible: Boolean) { visibility[uiToken] = visible }
    override fun startFromUserGesture() {
        starts++
        if (autoTransition) emit(current.copy(phase = MainRecordingPhase.STARTING, sessionId = "main-test-session"))
    }
    override fun stopFromUserGesture() {
        stops++
        if (autoTransition) emit(current.copy(phase = MainRecordingPhase.PROCESSING))
    }
    override fun cancelFromUserGesture() {
        cancels++
        if (autoTransition) emit(MainRecordingState(available = true))
    }
    override fun observe(listener: (MainRecordingState) -> Unit): AutoCloseable {
        listeners.add(listener)
        listener(current)
        return AutoCloseable { if (listeners.remove(listener)) retiredListeners.add(listener) }
    }
    fun emit(next: MainRecordingState) { current = next; listeners.toList().forEach { it(next) } }
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
@LooperMode(LooperMode.Mode.PAUSED)
class MainRecordingCardTest {
    private lateinit var previousLocale: Locale
    private var card: MainRecordingCard? = null
    @Before fun setup() { previousLocale = Locale.getDefault(); Locale.setDefault(Locale.US) }
    @After fun cleanup() { card?.close(); Locale.setDefault(previousLocale) }
    private fun all(view: View): List<View> = listOf(view) + if (view is ViewGroup)
        (0 until view.childCount).flatMap { all(view.getChildAt(it)) } else emptyList()
    private fun texts(view: View) = all(view).filterIsInstance<TextView>().map { it.text.toString() }
    private fun button(view: View, label: String) = all(view).filterIsInstance<Button>().single { it.text.toString() == label }
    private fun build(port: MainRecordingPort?, supported: Boolean = true, granted: Boolean = true,
                      start: () -> Unit = { port?.startFromUserGesture() }): MainRecordingCard =
        MainRecordingCard(RuntimeEnvironment.getApplication(), port, supported, granted, start).also { card = it }

    @Test fun missingPortOrUnsupportedCapabilityCannotStartEvenWithGrantedPermission() {
        var attempts = 0
        val missing = build(null, granted = true) { attempts++ }
        assertFalse(button(missing, "Start recording").isEnabled)
        button(missing, "Start recording").performClick()
        assertEquals(0, attempts)
        missing.close()
        val port = FakeMainRecordingPort()
        val unsupported = build(port, supported = false)
        assertFalse(button(unsupported, "Start recording").isEnabled)
        button(unsupported, "Start recording").performClick()
        assertEquals(0, port.starts)
    }
    @Test fun grantedPermissionBindingDoesNotStartAndNextGestureDoes() {
        val port = FakeMainRecordingPort()
        var requests = 0
        lateinit var view: MainRecordingCard
        view = build(port, granted = false) { requests++; view.bindPermission(false, true) }
        button(view, "Enable microphone").performClick()
        button(view, "Enable microphone").performClick()
        assertEquals(1, requests)
        assertEquals(0, port.starts)
        view.bindPermission(true, false, "Permission granted. Tap again.")
        assertEquals(0, port.starts)
        view.close()
        val allowed = build(port, granted = true)
        button(allowed, "Start recording").performClick()
        assertEquals(1, port.starts)
    }
    @Test fun repeatedStartStopAndCancelAreBoundToRealPhaseTransitions() {
        val port = FakeMainRecordingPort()
        port.autoTransition = false
        val view = build(port)
        val start = button(view, "Start recording")
        start.performClick(); start.performClick()
        assertEquals(1, port.starts)
        assertFalse(start.isEnabled)
        port.emit(MainRecordingState(MainRecordingPhase.RECORDING, true, "one", 0.4f))
        val stop = button(view, "Stop recording")
        stop.performClick(); stop.performClick()
        assertEquals(1, port.stops)
        port.emit(port.current.copy(phase = MainRecordingPhase.PROCESSING))
        val cancel = button(view, "Cancel recording")
        cancel.performClick(); cancel.performClick()
        assertEquals(1, port.cancels)
        port.emit(MainRecordingState(available = true))
        assertTrue(button(view, "Start recording").isEnabled)
    }
    @Test fun observerRebindShowsActualStateWithoutRecordingOrCancellingOnClose() {
        val port = FakeMainRecordingPort(MainRecordingState(MainRecordingPhase.RECORDING, true, "existing", 0.35f))
        val first = build(port)
        assertEquals(35, all(first).filterIsInstance<NativeLevelMeter>().single().progress)
        first.close()
        assertTrue(port.listeners.isEmpty())
        assertEquals(0, port.cancels)
        port.retiredListeners.single()(MainRecordingState(MainRecordingPhase.COMPLETED, true, finalText = "late result"))
        assertFalse(texts(first).contains("late result"))
        val rebound = build(port)
        assertEquals(1, port.listeners.size)
        assertTrue(button(rebound, "Stop recording").isEnabled)
        assertEquals(0, port.starts)
        assertEquals(0, port.stops)
        assertEquals(0, port.cancels)
    }
    @Test fun onlyRealFiniteRecordingLevelsAreDisplayedAndResultsDoNotAutoCopy() {
        val port = FakeMainRecordingPort()
        val view = build(port)
        val meter = all(view).filterIsInstance<NativeLevelMeter>().single()
        assertEquals(View.GONE, meter.visibility)
        port.emit(MainRecordingState(MainRecordingPhase.RECORDING, true, "one", Float.NaN))
        assertEquals(0, meter.progress)
        port.emit(port.current.copy(level = 3f)); assertEquals(100, meter.progress)
        port.emit(port.current.copy(phase = MainRecordingPhase.PROCESSING, level = 0.8f))
        assertEquals(View.GONE, meter.visibility); assertEquals(0, meter.progress)
        val clipboard = view.context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val previous = clipboard.primaryClip?.getItemAt(0)?.text?.toString()
        port.emit(MainRecordingState(MainRecordingPhase.COMPLETED, true, "one", rawText = "Actual original", finalText = "Actual result"))
        assertTrue(texts(view).contains("Actual original")); assertTrue(texts(view).contains("Actual result"))
        assertEquals(previous, clipboard.primaryClip?.getItemAt(0)?.text?.toString())
        button(view, "Copy result").performClick()
        assertEquals("Actual result", clipboard.primaryClip!!.getItemAt(0).text.toString())
    }
    @Test fun unavailableStateAndBusyPhasesDoNotPretendTheyCanStart() {
        val port = FakeMainRecordingPort(MainRecordingState(available = false, error = "Recorder unavailable"))
        val view = build(port)
        assertTrue(texts(view).contains("Recorder unavailable"))
        assertFalse(button(view, "Start recording").isEnabled)
        for (phase in listOf(MainRecordingPhase.PREPARING, MainRecordingPhase.STARTING, MainRecordingPhase.PROCESSING)) {
            port.emit(MainRecordingState(phase, true, "one"))
            assertFalse(button(view, "Working…").isEnabled)
            assertTrue(button(view, "Cancel recording").isEnabled)
        }
        assertEquals(0, port.starts)
    }
}
