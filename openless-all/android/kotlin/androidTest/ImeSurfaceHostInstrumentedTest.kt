package com.openless.app

import android.content.Context
import android.content.ContextWrapper
import android.content.SharedPreferences
import android.graphics.drawable.ColorDrawable
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.TextView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ImeSurfaceHostInstrumentedTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context get() = instrumentation.targetContext
    private fun onMain(block: () -> Unit) = instrumentation.runOnMainSync(block)
    private fun dp(value: Int) = (value * context.resources.displayMetrics.density).toInt()

    private class PreferredView(context: Context, private val preferred: Int) : View(context) {
        override fun onMeasure(width: Int, height: Int) {
            val bound = MeasureSpec.getSize(height)
            val actual = when (MeasureSpec.getMode(height)) {
                MeasureSpec.EXACTLY -> bound
                MeasureSpec.AT_MOST -> minOf(bound, preferred)
                else -> preferred
            }
            setMeasuredDimension(MeasureSpec.getSize(width), actual)
        }
    }

    private fun measure(host: View, height: Int, mode: Int = View.MeasureSpec.AT_MOST) {
        host.measure(View.MeasureSpec.makeMeasureSpec(dp(360), View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(height, mode))
        host.layout(0, 0, host.measuredWidth, host.measuredHeight)
    }

    @Test fun presentationChangesKeepTheSameRoot() {
        var stable = false
        var oldDetached = false
        onMain {
            val host = ImeSurfaceHost(context)
            val first = PreferredView(context, dp(300))
            host.render(first, null)
            measure(host, dp(900))
            val root = host
            val second = PreferredView(context, dp(300))
            host.render(second, null)
            measure(host, dp(900))
            stable = root === host && second.parent === host
            oldDetached = first.parent == null
        }
        assertTrue(stable)
        assertTrue(oldDetached)
    }

    @Test fun exactAcknowledgementDoesNotRepeatedlyShrinkTheKeyboard() {
        var before = 0
        var after = 0
        onMain {
            val host = ImeSurfaceHost(context)
            host.render(PreferredView(context, dp(300)), null)
            measure(host, dp(900))
            before = host.measuredHeight
            repeat(4) { measure(host, host.measuredHeight, View.MeasureSpec.EXACTLY) }
            after = host.measuredHeight
        }
        assertEquals(dp(300), before)
        assertEquals(before, after)
    }

    @Test fun constrainedDraftScrollsAboveUsableKeysWithoutOverlap() {
        var bounded = false
        var noOverlap = false
        var retained = false
        onMain {
            val host = ImeSurfaceHost(context)
            val keys = PreferredView(context, dp(300))
            val draft = PreferredView(context, dp(500))
            host.render(keys, draft)
            measure(host, dp(360))
            val scroll = host.findViewWithTag<View>("ime-draft-scroll")
            bounded = host.measuredHeight <= dp(360) && keys.measuredHeight >= dp(220)
            noOverlap = keys.top >= scroll.bottom && keys.bottom <= host.measuredHeight
            retained = draft.parent === scroll && draft.measuredHeight >= scroll.measuredHeight
        }
        assertTrue(bounded)
        assertTrue(noOverlap)
        assertTrue(retained)
    }

    @Test fun closingDraftRemovesItsChromeButKeepsKeysAndRoot() {
        var gone = false
        var keysRemain = false
        onMain {
            val host = ImeSurfaceHost(context)
            val keys = PreferredView(context, dp(300))
            host.render(keys, PreferredView(context, dp(140)))
            measure(host, dp(900))
            host.render(keys, null)
            measure(host, dp(900))
            gone = host.findViewWithTag<View>("ime-draft-scroll").visibility == View.GONE
            keysRemain = keys.parent === host && keys.top == 0 && host.measuredHeight == dp(300)
        }
        assertTrue(gone)
        assertTrue(keysRemain)
    }

    private class IsolatedContext(base: Context) : ContextWrapper(base) {
        override fun getSharedPreferences(name: String?, mode: Int): SharedPreferences =
            super.getSharedPreferences("ime_surface_test__${name ?: "null"}", mode)
    }

    private fun newService(): OpenLessImeService {
        val isolated = IsolatedContext(context)
        isolated.getSharedPreferences("openless_ime_ui", 0).edit()
            .clear().putBoolean("key_haptic_enabled", false).putInt("keyboard_height_dp", 300)
            .putString("theme_mode", "dark").commit()
        val service = OpenLessImeService()
        ContextWrapper::class.java.getDeclaredMethod("attachBaseContext", Context::class.java)
            .apply { isAccessible = true }.invoke(service, isolated)
        return service
    }

    private fun field(owner: Any, name: String): Any? =
        owner.javaClass.getDeclaredField(name).apply { isAccessible = true }.get(owner)
    private fun setField(service: OpenLessImeService, name: String, value: Any?) {
        OpenLessImeService::class.java.getDeclaredField(name).apply { isAccessible = true }.set(service, value)
    }

    @Test fun strokeFloatingToolbarDragLiftsActualShellAndRestoresPosition() {
        onMain {
            val service=newService()
            val prefs=service.getSharedPreferences("openless_ime_ui",0)
            prefs.edit().putString("ime_keyboard_form","Floating").commit()
            val panel=ImeStrokePanel(service,ImePalette.resolve(true),service.buildKeyboardHeader(),false,{},{},{})
            val wrap=OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise",View::class.java).apply { isAccessible=true }
            val shell=wrap.invoke(service,panel) as ImeFlexShell
            val w=context.resources.displayMetrics.widthPixels;val h=dp(700)
            fun layout(v:View) { v.measure(View.MeasureSpec.makeMeasureSpec(w,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(h,View.MeasureSpec.EXACTLY));v.layout(0,0,w,h) }
            layout(shell)
            val before=shell.touchBounds()
            val logo=shell.findViewWithTag<View>("ime-toolbar-more")
            val rect=android.graphics.Rect(0,0,logo.width,logo.height);shell.offsetDescendantRectToMyCoords(logo,rect)
            fun send(action:Int,dx:Float,dy:Float) {
                val e=android.view.MotionEvent.obtain(10,20,action,rect.exactCenterX()+dx,rect.exactCenterY()+dy,0)
                shell.dispatchTouchEvent(e);e.recycle()
            }
            send(0,0f,0f);send(2,dp(20).toFloat(),-dp(100).toFloat());send(2,dp(30).toFloat(),-dp(140).toFloat());layout(shell);send(1,dp(30).toFloat(),-dp(140).toFloat())
            assertTrue(shell.touchBounds().bottom<before.bottom)
            assertTrue(prefs.getInt("ime_floating_y",0)>0)
            val restored=wrap.invoke(service,PreferredView(service,dp(300))) as ImeFlexShell;layout(restored)
            assertEquals(shell.touchBounds().bottom,restored.touchBounds().bottom)
            assertFalse(shell.touchBounds().contains(0,0))
        }
    }

    private class ControlProbe(context: Context) : ImeControlSlot(context) {
        var model: ImeControlContent? = null
        var revocations = 0
        override fun render(content: ImeControlContent) { model = content }
        override fun cancelInteractions() { revocations++ }
        fun cancelButton() = model as ImeControlContent.VoiceCancel
    }

    private fun withTypingPanel(
        candidate: Boolean,
        checkPanel: (ImeTypingPanel, List<ControlProbe>, List<Boolean>) -> Unit,
    ) = onMain {
        val previous = ImeSurfaceHost.candidate
        val slots = mutableListOf<ControlProbe>()
        val ends = mutableListOf<Boolean>()
        try {
            ImeSurfaceHost.candidate = if (candidate) ImeControlFactory { ctx, _ ->
                ControlProbe(ctx).also { slots.add(it) }
            } else null
            val service = newService()
            val panel = ImeTypingPanel(service, ImePalette.resolve(false), View(service),
                onAction = { error("Unexpected key: $it") }, onFeedback = {},
                onVoiceStart = { true }, onVoiceEnd = { ends.add(it) })
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH,
                ImeLetterCase.LOWER, "Enter", englishUi = false)
            measure(panel, dp(300), View.MeasureSpec.EXACTLY)
            try {
                checkPanel(panel, slots, ends)
            } finally {
                panel.closeTransientUi()
            }
        } finally {
            ImeSurfaceHost.candidate = previous
        }
    }

    private fun cancelLabel(view: View): TextView? {
        if (view is TextView && view.isClickable && view.text.toString() in listOf("取消", "Cancel")) return view
        if (view is ViewGroup) for (i in 0 until view.childCount) {
            cancelLabel(view.getChildAt(i))?.let { return it }
        }
        return null
    }

    @Test fun typingVoiceWithoutFactoryKeepsTheViewsButton() = withTypingPanel(false) { panel, slots, ends ->
        panel.renderVoice("Busy", recording = false, busy = true, cancellable = false)
        assertTrue(slots.isEmpty())
        val button = checkNotNull(cancelLabel(panel))
        assertFalse(button.isEnabled)
        panel.renderVoice("Processing", recording = false, busy = true, cancellable = true)
        assertSame(button, cancelLabel(panel))
        assertTrue(button.isEnabled)
        assertTrue(button.performClick())
        assertEquals(listOf(true), ends)
    }

    @Test fun typingVoiceRevokesDisabledClosedAndHiddenCallbacks() = withTypingPanel(true) { panel, slots, ends ->
        panel.renderVoice("Processing", false, true)
        val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
        val first = slot.cancelButton()
        assertEquals("取消", first.label)
        assertTrue(first.enabled)
        assertTrue(cancelLabel(panel) == null)
        assertFalse(slot.isClickable)
        assertFalse(panel.hasFocus())
        val before = slot.revocations
        panel.renderVoice("Busy", false, true, cancellable = false)
        assertTrue(slot.revocations > before)
        val disabled = slot.cancelButton()
        assertFalse(disabled.enabled)
        disabled.cancel()
        first.cancel()
        panel.renderVoice("Processing", false, true)
        val closed = slot.cancelButton()
        panel.closeTransientUi()
        closed.cancel()
        panel.renderVoice("Processing", false, true)
        val hidden = slot.cancelButton()
        panel.renderVoice("", false, false)
        assertEquals(View.GONE, (slot.parent as View).visibility)
        panel.renderVoice("Processing", false, true)
        assertEquals(View.VISIBLE, (slot.parent as View).visibility)
        listOf(first, disabled, closed, hidden).forEach { it.cancel() }
        assertTrue(ends.isEmpty())
        slot.cancelButton().cancel()
        assertEquals(listOf(true), ends)
    }

    @Test fun typingVoiceReleaseTransfersCancelToProcessingOnlyOnce() = withTypingPanel(true) { panel, slots, ends ->
        panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH,
            ImeLetterCase.LOWER, "Enter", englishUi = true)
        panel.renderVoice("Recording", true, false)
        val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
        val recording = slot.cancelButton()
        val before = slot.revocations
        panel.renderVoice("Recording", true, false, level = 0.5f)
        assertSame(recording, slot.cancelButton())
        assertEquals(before, slot.revocations)
        panel.renderVoice("Processing", false, true)
        val processing = slot.cancelButton()
        assertEquals("Cancel", processing.label)
        recording.cancel()
        assertTrue(ends.isEmpty())
        processing.cancel()
        processing.cancel()
        panel.renderVoice("Processing", false, true)
        assertFalse(slot.cancelButton().enabled)
        slot.cancelButton().cancel()
        assertEquals(listOf(true), ends)
        panel.renderVoice("", false, false)
        panel.renderVoice("Recording", true, false)
        processing.cancel()
        assertEquals(listOf(true), ends)
        slot.cancelButton().cancel()
        assertEquals(listOf(true, true), ends)
    }

    private class HeldSpace(private val panel: ImeTypingPanel) {
        private val space = checkNotNull(panel.findViewWithTag<View>("ime-key-space"))
        private val grid = space.parent as ViewGroup
        private val arbiter = grid.javaClass.getDeclaredField("arbiter").apply { isAccessible = true }.get(grid) as ImeTouchArbiter
        private val down = SystemClock.uptimeMillis()
        private val held = ImeTypingPanel::class.java.getDeclaredField("holdingVoice").apply { isAccessible = true }
        val holding get() = held.getBoolean(panel)

        init {
            send(MotionEvent.ACTION_DOWN)
            assertTrue(space.isPressed)
            val pending = checkNotNull(arbiter.session(0))
            arbiter.tick(pending.deadline + 1)
            assertEquals(ImeTouchArbiter.State.VOICE, arbiter.session(0)?.state)
            assertTrue(holding)
        }

        fun send(action: Int, rise: Int = 0) {
            val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action,
                space.left + space.width / 2f, space.top + space.height / 2f - rise, 0)
            try { grid.dispatchTouchEvent(event) } finally { event.recycle() }
        }
    }

    @Test fun heldSpaceCanCancelStartingBeforeFirstSessionFrame() = withTypingPanel(true) { panel, slots, ends ->
        val space = HeldSpace(panel)
        val service = panel.context as OpenLessImeService
        val owner = ImeRequestOwner(field(service, "sessionEpoch") as Long, 41L)
        // Seed the admitted request without a microphone or JNI. The source contract
        // checks that onVoiceStart performs the second render before returning.
        setField(service, "typingPanel", panel)
        setField(service, "imeRequestId", owner.requestId)
        setField(service, "activeImeOwner", owner)
        service.recording = true
        val render = OpenLessImeService::class.java.getDeclaredMethod("renderVoiceUi", java.lang.Boolean.TYPE)
            .apply { isAccessible = true }
        render.invoke(service, false)
        val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
        val unowned = slot.cancelButton()
        assertFalse(unowned.enabled)

        setField(service, "typingVoiceOwner", owner)
        render.invoke(service, false)
        val snapshot = OpenLessImeService::class.java.getDeclaredMethod("voiceUiState")
            .apply { isAccessible = true }.invoke(service) as ImeVoiceUiSnapshot
        assertEquals(ImeVoicePhase.STARTING, snapshot.phase)
        val starting = slot.cancelButton()
        assertTrue(starting.enabled)
        space.send(MotionEvent.ACTION_MOVE) // refreshHeldVoice only; no capsule or session event
        assertSame(starting, slot.cancelButton())
        unowned.cancel()
        assertTrue(ends.isEmpty())
        starting.cancel()
        assertFalse(space.holding)
        space.send(MotionEvent.ACTION_UP)
        starting.cancel()
        assertEquals(listOf(true), ends)
    }

    @Test fun typingVoiceHeldSpaceCancelClearsPointerBeforeUp() = withTypingPanel(true) { panel, slots, ends ->
        val space = HeldSpace(panel)
        panel.renderVoice("Starting", false, true, cancellable = false)
        val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
        space.send(MotionEvent.ACTION_MOVE)
        assertFalse(slot.cancelButton().enabled)
        panel.renderVoice("Recording", true, false, cancellable = true)
        val cancel = slot.cancelButton()
        cancel.cancel()
        assertFalse(space.holding)
        space.send(MotionEvent.ACTION_UP)
        cancel.cancel()
        assertEquals(listOf(true), ends)
    }

    @Test fun processingBeforeSpaceUpKeepsCancelWithoutAnotherHostFrame() = withTypingPanel(true) { panel, slots, ends ->
        val space = HeldSpace(panel)
        panel.renderVoice("Recording", true, false, cancellable = true)
        val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
        val recording = slot.cancelButton()
        panel.renderVoice("Processing", false, true, cancellable = true)
        val held = slot.cancelButton()
        assertTrue(held.enabled)
        val before = slot.revocations
        space.send(MotionEvent.ACTION_UP)
        assertFalse(space.holding)
        assertTrue(slot.revocations > before)
        val sheet = slot.parent as ViewGroup
        assertEquals(View.VISIBLE, sheet.visibility)
        assertTrue((0 until sheet.childCount).any { (sheet.getChildAt(it) as? TextView)?.text == "正在处理…" })
        val released = slot.cancelButton()
        assertTrue(released.enabled)
        recording.cancel()
        held.cancel()
        assertEquals(listOf(false), ends)
        released.cancel()
        assertEquals(listOf(false, true), ends)
        assertFalse(slot.cancelButton().enabled)
        released.cancel()
        slot.cancelButton().cancel()
        assertEquals(listOf(false, true), ends)
    }

    @Test fun spaceUpCannotRestoreLostCancelGrant() = withTypingPanel(true) { panel, slots, ends ->
        val space = HeldSpace(panel)
        panel.renderVoice("Processing", false, true, cancellable = true)
        val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
        val owned = slot.cancelButton()
        panel.renderVoice("Busy", false, true, cancellable = false)
        space.send(MotionEvent.ACTION_UP)
        assertFalse(slot.cancelButton().enabled)
        owned.cancel()
        slot.cancelButton().cancel()
        assertEquals(listOf(false), ends)
    }

    @Test fun processingCancelAfterSpaceUpExpiresOnHide() = withTypingPanel(true) { panel, slots, ends ->
        val space = HeldSpace(panel)
        panel.renderVoice("Processing", false, true, cancellable = true)
        val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
        space.send(MotionEvent.ACTION_UP)
        val released = slot.cancelButton()
        panel.closeTransientUi()
        released.cancel()
        panel.renderVoice("", false, false)
        panel.renderVoice("Processing", false, true, cancellable = true)
        released.cancel()
        assertEquals(listOf(false), ends)
        slot.cancelButton().cancel()
        assertEquals(listOf(false, true), ends)
    }

    @Test fun spaceReleaseWhileRecordingWaitsForProcessingGrant() = withTypingPanel(true) { panel, slots, ends ->
        val space = HeldSpace(panel)
        panel.renderVoice("Recording", true, false, cancellable = true)
        val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
        val recording = slot.cancelButton()
        space.send(MotionEvent.ACTION_UP)
        recording.cancel()
        slot.cancelButton().cancel()
        assertEquals(listOf(false), ends)
        panel.renderVoice("Processing", false, true, cancellable = true)
        recording.cancel()
        assertEquals(listOf(false), ends)
        slot.cancelButton().cancel()
        assertEquals(listOf(false, true), ends)
    }

    @Test fun cancelledSpaceNeverTransfersProcessingCancel() {
        for (swipe in listOf(true, false)) withTypingPanel(true) { panel, slots, ends ->
            val space = HeldSpace(panel)
            panel.renderVoice("Processing", false, true, cancellable = true)
            val slot = slots.single { it.model is ImeControlContent.VoiceCancel }
            val held = slot.cancelButton()
            if (swipe) {
                space.send(MotionEvent.ACTION_MOVE, dp(64))
                space.send(MotionEvent.ACTION_UP, dp(64))
            } else space.send(MotionEvent.ACTION_CANCEL)
            assertFalse(space.holding)
            assertEquals(listOf(true), ends)
            held.cancel()
            slot.cancelButton().cancel()
            assertEquals(listOf(true), ends)
        }
    }

    @Test fun serviceThemeRefreshDoesNotReplaceTheFrameworkRoot() {
        var same = false
        var changed = false
        onMain {
            val service = newService()
            val root = service.onCreateInputView()
            val first = field(service, "keyboardSurface") as ViewGroup
            service.getSharedPreferences("openless_ime_ui", 0).edit().putString("theme_mode", "light").commit()
            service.refreshInputView()
            val second = field(service, "keyboardSurface") as ViewGroup
            same = field(service, "surfaceHost") === root && second.parent === root
            // The shared shell now wraps RaisedKeyboardHost on every input page.
            val raised = second.getChildAt(0) as ViewGroup
            changed = first !== second && second is ImeFlexShell &&
                (raised.getChildAt(0).background as? ColorDrawable)?.color == ImePalette.resolve(false).surface
        }
        assertTrue(same)
        assertTrue(changed)
    }

    @Test fun serviceDraftOpenClosePreservesRootAndEditorContent() {
        var same = false
        var content = ""
        var start = -1
        var end = -1
        var draftGone = false
        onMain {
            val service = newService()
            val root = service.onCreateInputView()
            val editor = EditText(context).apply { setText("unchanged draft"); setSelection(2, 7) }
            setField(service, "draftEdit", editor)
            setField(service, "draftToken", 1L)
            service.refreshInputView()
            content = editor.text.toString()
            start = editor.selectionStart
            end = editor.selectionEnd
            same = field(service, "surfaceHost") === root
            setField(service, "draftEdit", null)
            setField(service, "draftToken", 2L)
            service.refreshInputView()
            draftGone = root.findViewWithTag<View>("ime-draft-scroll").visibility == View.GONE
            same = same && field(service, "surfaceHost") === root
        }
        assertTrue(same)
        assertEquals("unchanged draft", content)
        assertEquals(2, start)
        assertEquals(7, end)
        assertTrue(draftGone)
    }

    @Test fun previewUsesActualTypingKeysAndSuppressesFakeAccessibilityActions() {
        var actualKeys = 0
        var hidden = false
        onMain {
            val preview = ImeKeyboardPreview(context, ImePalette.resolve(false), false)
            fun count(view: View) {
                if ((view.tag as? String)?.startsWith("ime-key-") == true) actualKeys++
                if (view is ViewGroup) for (i in 0 until view.childCount) count(view.getChildAt(i))
            }
            count(preview)
            hidden = preview.importantForAccessibility == View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        assertEquals(ImeKeyboardLayouts.rows(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.PINYIN, ImeLetterCase.LOWER, "换行").sumOf { it.size }, actualKeys)
        assertTrue(hidden)
    }

    @Test fun previewTouchDoesNotPressInteractiveDescendants() {
        var consumed = false
        var pressed = true
        onMain {
            val preview = ImeKeyboardPreview(context, ImePalette.resolve(false), false)
            measure(preview, dp(300), View.MeasureSpec.EXACTLY)
            val key = preview.findViewWithTag<View>("ime-key-letters_r1_c1")
            val rect = android.graphics.Rect(0, 0, key.width, key.height)
            preview.offsetDescendantRectToMyCoords(key, rect)
            val now = android.os.SystemClock.uptimeMillis()
            for (action in listOf(android.view.MotionEvent.ACTION_DOWN, android.view.MotionEvent.ACTION_UP)) {
                val event = android.view.MotionEvent.obtain(now, now, action, rect.exactCenterX(), rect.exactCenterY(), 0)
                consumed = preview.dispatchTouchEvent(event)
                event.recycle()
            }
            pressed = key.isPressed
        }
        assertTrue(consumed)
        assertFalse(pressed)
    }

    @Test fun previewFitsAllSupportedHeightChoices() {
        val heights = mutableListOf<Int>()
        onMain {
            val preview = ImeKeyboardPreview(context, ImePalette.resolve(true), true)
            for (height in listOf(220, 300, 420)) {
                measure(preview, dp(height), View.MeasureSpec.EXACTLY)
                heights += preview.measuredHeight
            }
        }
        assertEquals(listOf(dp(220), dp(300), dp(420)), heights)
    }
}
