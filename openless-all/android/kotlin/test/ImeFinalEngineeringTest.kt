package com.openless.app

import android.app.Activity
import android.content.Context
import android.os.Looper
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.widget.EditText
import android.widget.TextView
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], manifest = Config.NONE)
@LooperMode(LooperMode.Mode.PAUSED)
class ImeFinalEngineeringTest {
    private val context: Context get() = RuntimeEnvironment.getApplication()
    private val clusters = listOf("👨‍👩‍👧‍👦", "👩🏽‍💻", "👍🏿", "🇨🇳", "e\u0301", "a\u0308\u0301", "1️⃣", "\r\n", "中", "A")
    private fun layout(v: View, w: Int = 1080, h: Int = 960) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY))
        v.layout(0, 0, w, h)
    }
    private fun all(v: View): List<View> = listOf(v) + if (v is ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
    private fun drain() { RimeTaskQueue.executor.submit {}.get(5, TimeUnit.SECONDS); shadowOf(Looper.getMainLooper()).idle() }
    private fun draft(value: String): Pair<EditText, InputConnection> {
        val edit = EditText(context).apply { setText(value); setSelection(value.length) }
        val target = edit.onCreateInputConnection(EditorInfo())!!
        val ctor = Class.forName("com.openless.app.OpenLessImeService\$DraftConnection").declaredConstructors.single().apply { isAccessible = true }
        return edit to (ctor.newInstance(target, edit) as InputConnection)
    }
    @Test fun graphemeForwardAndBackwardAreSymmetric() { clusters.forEach { assertEquals(it, it.length, ImeSelectionPolicy.move(it, 0, 1)); assertEquals(it, 0, ImeSelectionPolicy.move(it, it.length, -1)) } }
    @Test fun noInternalClusterOffsetIsAnEditingBoundary() { clusters.forEach { s -> for (i in 1 until s.length) assertFalse("$s:$i", ImeSelectionPolicy.isBoundary(s, i)) } }
    @Test fun floorAndCeilExpandRatherThanSplit() { clusters.forEach { s -> for (i in 1 until s.length) { assertEquals(0, ImeSelectionPolicy.floor(s,i)); assertEquals(s.length,ImeSelectionPolicy.ceil(s,i)) } } }
    @Test fun mixedChineseAsciiAndEmojiSelectionRoundTrips() {
        val text = clusters.joinToString("")
        var at = 0
        clusters.forEach { s -> val next = ImeSelectionPolicy.extend(text,0,0,at,ImeSelectionRange(0,at),1)!!; at += s.length; assertEquals(at,next.active) }
        clusters.reversed().forEach { s -> val next = ImeSelectionPolicy.extend(text,0,0,at,ImeSelectionRange(0,at),-1)!!; at -= s.length; assertEquals(at,next.active) }
    }
    @Test fun interiorAnchorFailsClosed() { assertNull(ImeSelectionPolicy.extend("e\u0301x",0,1,2,null,1)) }
    @Test fun draftBackspaceDeletesOneWholeCluster() { clusters.forEach { s -> val (e,c)=draft("X${s}Y"); e.setSelection(1+s.length); c.sendKeyEvent(KeyEvent(0,KeyEvent.KEYCODE_DEL)); assertEquals("$s", "XY", e.text.toString()) } }
    @Test fun draftForwardDeleteDeletesOneWholeCluster() { clusters.forEach { s -> val (e,c)=draft("X${s}Y");e.setSelection(1);c.sendKeyEvent(KeyEvent(0,KeyEvent.KEYCODE_FORWARD_DEL));assertEquals("$s","XY",e.text.toString()) } }
    @Test fun draftCodepointDeleteAlsoUsesGraphemes() { val (e,c)=draft("A👩🏽‍💻");c.deleteSurroundingTextInCodePoints(1,0);assertEquals("A",e.text.toString()) }
    @Test fun draftUtf16DeletionExpandsBoundaries() { val (e,c)=draft("A👍🏿");c.deleteSurroundingText(1,0);assertEquals("A",e.text.toString()) }
    @Test fun draftArrowsAndShiftNeverSplitEmoji() {
        val (e,c)=draft("A👩🏽‍💻B");e.setSelection(1)
        c.sendKeyEvent(KeyEvent(0,KeyEvent.KEYCODE_DPAD_RIGHT));assertEquals(e.text.length-1,e.selectionStart)
        c.sendKeyEvent(KeyEvent(0,0,KeyEvent.ACTION_DOWN,KeyEvent.KEYCODE_DPAD_LEFT,0,KeyEvent.META_SHIFT_ON))
        assertEquals(1,e.selectionEnd);assertEquals(e.text.length-1,e.selectionStart)
    }
    @Test fun draftPartialSelectionReplacementExpandsCluster() { val(e,c)=draft("Ae\u0301B");e.setSelection(2,3);c.commitText("Q",1);assertEquals("AQB",e.text.toString()) }

    @Test fun inputAdmissionIsBoundedAndCancellationReleasesEverySlot() {
        val gate=CountDownLatch(1);val entered=CountDownLatch(1);val owner=Any();val done=AtomicInteger();val executed=AtomicInteger()
        try {
            RimeTaskQueue.executor.execute { entered.countDown();gate.await(5,TimeUnit.SECONDS) };assertTrue(entered.await(5,TimeUnit.SECONDS))
            repeat(RimeTaskQueue.INPUT_CAPACITY) { assertTrue(RimeTaskQueue.offerInput(owner,{done.incrementAndGet()}){executed.incrementAndGet()}) }
            assertFalse(RimeTaskQueue.offerInput(owner){error("overflow must not run")})
            RimeTaskQueue.cancelInput(owner);assertEquals(256,done.get());assertEquals(0,executed.get())
            assertTrue(RimeTaskQueue.offerInput(owner){executed.incrementAndGet()})
        } finally { gate.countDown();drain() }
        assertEquals(1,executed.get());assertEquals(256,done.get())
    }
    @Test fun cancellingOneControllerDoesNotCancelAnother() {
        val gate=CountDownLatch(1);val a=Any();val b=Any();val result=mutableListOf<String>()
        try { RimeTaskQueue.executor.execute{gate.await(5,TimeUnit.SECONDS)}
            assertTrue(RimeTaskQueue.offerInput(a){result+="A"});assertTrue(RimeTaskQueue.offerInput(b){result+="B"})
            RimeTaskQueue.cancelInput(a)
        } finally {gate.countDown();drain()}
        assertEquals(listOf("B"),result)
    }
    @Test fun inputExceptionsReleaseAdmission() {
        val owner=Any();val done=AtomicInteger()
        assertTrue(RimeTaskQueue.offerInput(owner,{done.incrementAndGet()}){throw IllegalStateException("injected")});drain()
        assertEquals(1,done.get());assertTrue(RimeTaskQueue.offerInput(owner){});drain()
    }
    private class Engine {
        var raw="";val keys=mutableListOf<Char>()
        fun request(op:String, session:String, arg:String):JSONObject {
            when(op){"create"->return JSONObject().put("session","test");"destroy","clear"->raw="";"key"->{ val c=arg.toInt().toChar();keys+=c;raw+=c }}
            return JSONObject().put("input",raw).put("preedit",raw).put("revision",1).put("candidates",JSONArray(listOf(raw)))
        }
    }
    @Test fun slowInitializationOverflowReportsUnacceptedKeyAndDoesNotReplayIt() {
        val gate=CountDownLatch(1);val engine=Engine()
        val c=RimePinyinController(context,engine::request,{gate.await(5,TimeUnit.SECONDS)},{false},{0})
        try {
            repeat(256){c.appendLetter('a') {}}
            c.appendLetter('z'){}
            assertTrue(c.statusHint().orEmpty().contains("未接收"))
            gate.countDown();drain();assertEquals(256,engine.keys.size);assertFalse(engine.keys.contains('z'));assertEquals("a".repeat(256),c.currentEncoding())
        } finally {gate.countDown();c.shutdown();drain()}
    }
    @Test fun editorSwitchDuringInitializationNeverReplaysOldKeys() {
        val entered=CountDownLatch(1);val gate=CountDownLatch(1);val engine=Engine()
        val c=RimePinyinController(context,engine::request,{entered.countDown();gate.await(5,TimeUnit.SECONDS)},{false},{0})
        try { c.appendLetter('x'){};assertTrue(entered.await(5,TimeUnit.SECONDS));repeat(20){c.appendLetter('x'){}}
            c.clear();c.appendLetter('n'){};gate.countDown();drain();assertEquals(listOf('n'),engine.keys);assertEquals("n",c.currentEncoding())
        } finally {gate.countDown();c.shutdown();drain()}
    }
    @Test fun cancellationCompletesPendingBackspaceExactlyOnce() {
        val gate=CountDownLatch(1);val engine=Engine();val done=AtomicInteger()
        val c=RimePinyinController(context,engine::request,{},{true},{0})
        try {RimeTaskQueue.executor.execute{gate.await(5,TimeUnit.SECONDS)};c.backspace({}, {error("old editor")},completed={done.incrementAndGet()});c.clear();assertEquals(1,done.get())}
        finally {gate.countDown();c.shutdown();drain()};assertEquals(1,done.get())
    }
    private fun panel(activity:Activity,actions:MutableList<ImeKeyAction>):ImeTypingPanel = ImeTypingPanel(activity,ImePalette.resolve(false),View(activity),{actions+=it},{},{false},{}).also {
        activity.setContentView(it);it.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false);layout(it)
    }
    @Test fun accessibleLongClickExposesFocusableClickableChoicesAndRestoresFocus() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions=mutableListOf<ImeKeyAction>();val p=panel(owner.get(),actions)
            val key=all(p).first{it.tag=="ime-key-letters_r1_c1"};key.requestFocus()
            assertTrue(key.performAccessibilityAction(AccessibilityNodeInfo.ACTION_LONG_CLICK,null))
            val bubble=p.findViewWithTag<ViewGroup>("ime-long-press-choices");assertEquals(View.VISIBLE,bubble.visibility)
            val option=bubble.getChildAt(0);assertTrue(option.isFocusable);assertTrue(option.isClickable)
            option.performClick();assertEquals(1,actions.size);assertTrue(actions.single() is ImeKeyAction.Text);assertTrue(key.hasFocus());assertEquals(View.GONE,bubble.visibility)
        }
    }
    @Test fun oldAccessibleChoicesExpireOnKeyboardChange() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val actions=mutableListOf<ImeKeyAction>();val p=panel(owner.get(),actions);val key=all(p).first{it.tag=="ime-key-letters_r1_c1"}
            assertTrue(key.performLongClick());val old=p.findViewWithTag<ViewGroup>("ime-long-press-choices").getChildAt(0)
            p.renderKeyboard(ImeKeyboardLayer.NUMBERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false);layout(p)
            old.performClick();assertTrue(actions.isEmpty());assertFalse(key.performLongClick())
        }
    }
    @Test fun hiddenKeyboardRevokesAccessibleChoices() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner -> val actions=mutableListOf<ImeKeyAction>();val p=panel(owner.get(),actions)
            val key=all(p).first{it.tag=="ime-key-letters_r1_c1"};assertTrue(key.performLongClick());val old=p.findViewWithTag<ViewGroup>("ime-long-press-choices").getChildAt(0)
            p.visibility=View.GONE;old.performClick();assertTrue(actions.isEmpty());assertFalse(key.performLongClick()) }
    }
    @Test fun escClosesAlternatePopupWithoutTyping() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner -> val actions=mutableListOf<ImeKeyAction>();val p=panel(owner.get(),actions)
            assertTrue(all(p).first{it.tag=="ime-key-letters_r1_c1"}.performLongClick());assertTrue(p.dismissHardwareLayer());assertFalse(p.dismissHardwareLayer());assertTrue(actions.isEmpty()) }
    }
    private fun withStrip(block:(ImeCandidateStrip,MutableList<Int>)->Unit) {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner -> val selected=mutableListOf<Int>();val s=ImeCandidateStrip(owner.get(),ImePalette.resolve(false),false)
            owner.get().setContentView(s);layout(s,1080,100);s.submit((0..9).map{i->ImeCandidateStrip.Item("词$i",{selected+=i})},composition="draft",displayFrame=true);layout(s,1080,100);block(s,selected) }
    }
    @Test fun physicalNumbersUseDisplayedCandidateCallbacks() { withStrip{s,chosen->assertTrue(s.handleHardwareKey(KeyEvent.KEYCODE_3));assertTrue(s.handleHardwareKey(KeyEvent.KEYCODE_0));assertEquals(listOf(2,9),chosen)} }
    @Test fun physicalArrowThenEnterSelectsHighlightedCandidate() {withStrip{s,chosen->assertTrue(s.handleHardwareKey(KeyEvent.KEYCODE_DPAD_DOWN));assertTrue(s.handleHardwareKey(KeyEvent.KEYCODE_ENTER));assertEquals(listOf(1),chosen)} }
    @Test fun blockedAndHiddenCandidateActionsNeverCommit() {withStrip{s,chosen->s.setBlocked(true);assertFalse(s.handleHardwareKey(KeyEvent.KEYCODE_1));s.setBlocked(false);s.visibility=View.GONE;assertFalse(s.handleHardwareKey(KeyEvent.KEYCODE_1));assertTrue(chosen.isEmpty())} }
    @Test fun candidateReplacementUsesCurrentGrantNotOldCallback() {withStrip{s,chosen->s.submit(listOf(ImeCandidateStrip.Item("新",{chosen+=42})),composition="new",displayFrame=true);assertTrue(s.handleHardwareKey(KeyEvent.KEYCODE_1));assertEquals(listOf(42),chosen)} }
    @Test fun physicalPagingUsesCurrentPageForDigitsAndSpace() = withStrip { strip, chosen ->
        for (key in listOf(KeyEvent.KEYCODE_EQUALS, KeyEvent.KEYCODE_1, KeyEvent.KEYCODE_MINUS,
            KeyEvent.KEYCODE_9, KeyEvent.KEYCODE_RIGHT_BRACKET, KeyEvent.KEYCODE_SPACE,
            KeyEvent.KEYCODE_LEFT_BRACKET, KeyEvent.KEYCODE_SPACE)) assertTrue(strip.handleHardwareKey(key))
        assertEquals(listOf(9, 8, 9, 0), chosen)
    }

    @Test fun hardwareCollapseRequiresKeyboardAndPlainTyping() {
        val config = android.content.res.Configuration().apply {
            keyboard = android.content.res.Configuration.KEYBOARD_QWERTY
            hardKeyboardHidden = android.content.res.Configuration.HARDKEYBOARDHIDDEN_NO
        }
        assertTrue(PhysicalKeyboard.connected(config))
        assertFalse(PhysicalKeyboard.compact(false, true))
        config.keyboard = android.content.res.Configuration.KEYBOARD_NOKEYS
        assertFalse(PhysicalKeyboard.connected(config))
        assertTrue(PhysicalKeyboard.compact(true, true))
        assertFalse(PhysicalKeyboard.compact(true, false))
    }

    @Test fun languageSwitchIgnoresChordsAndCanceledShift() {
        val tap = PhysicalKeyboard.ShiftTap()
        val shift = KeyEvent.KEYCODE_SHIFT_LEFT
        tap.down(shift, true)
        assertTrue(tap.up(shift, false))
        tap.down(shift, true)
        tap.down(KeyEvent.KEYCODE_A, true)
        assertFalse(tap.up(shift, false))
        tap.down(shift, true)
        assertFalse(tap.up(shift, true))
        assertEquals(PhysicalKeyboard.Shortcut.LANGUAGE, PhysicalKeyboard.shortcut(KeyEvent.KEYCODE_SPACE, true, false, false, false))
    }

    @Test @Config(sdk = [34], qualifiers = "keysexposed-qwerty")
    fun connectedKeyboardWaitsForPhysicalTypingAndCanResumeAfterTouch() {
        val ime = service(TestEditor(context))
        enableHardware(ime)
        ime.inputMode = OpenLessImeService.InputMode.ENGLISH
        val root = ime.onCreateInputView()
        val config = ime.resources.configuration
        val previous = config.hardKeyboardHidden
        config.hardKeyboardHidden = android.content.res.Configuration.HARDKEYBOARDHIDDEN_NO
        val source = android.view.InputDevice.SOURCE_KEYBOARD
        val device = org.robolectric.shadows.InputDeviceBuilder.newBuilder()
            .setId(42).setSources(source).setExternal(true).setName("Keyboard").build()
        fun press(flags: Int) {
            val key = KeyEvent.KEYCODE_SPACE
            val event = KeyEvent(0, 1, KeyEvent.ACTION_DOWN, key, 0, 0, 42, 0, flags, source)
            org.robolectric.Shadows.shadowOf(event).setDevice(device)
            ime.onKeyDown(key, event)
        }
        try {
            assertTrue(PhysicalKeyboard.connected(config))
            assertFalse(ime.compactHardwarePanel())
            press(KeyEvent.FLAG_SOFT_KEYBOARD)
            assertFalse(ime.compactHardwarePanel())
            press(0)
            assertTrue(ime.compactHardwarePanel())
            root.findViewWithTag<View>("ime-show-soft-keyboard").performClick()
            assertFalse(ime.compactHardwarePanel())
            press(0)
            assertTrue(ime.compactHardwarePanel())
        } finally {
            config.hardKeyboardHidden = previous
        }
    }

    @Test @Config(sdk = [34], qualifiers = "keysexposed-qwerty")
    fun physicalTypingRestoresToolsFromAccessoriesAndStandaloneVoice() {
        val ime = service(TestEditor(context))
        enableHardware(ime)
        ime.inputMode = OpenLessImeService.InputMode.ENGLISH
        val root = ime.onCreateInputView()
        val shell = all(root).filterIsInstance<ImeFlexShell>().single()
        val bar = shell.findViewWithTag<HardwareCandidateBar>("ime-hardware-candidates")
        val tools = bar.getChildAt(0) as android.view.ViewGroup
        val source = android.view.InputDevice.SOURCE_KEYBOARD
        val device = org.robolectric.shadows.InputDeviceBuilder.newBuilder()
            .setId(42).setSources(source).setExternal(true).setName("Keyboard").build()
        fun press(meta: Int = 0) {
            val key = KeyEvent.KEYCODE_SPACE
            val event = KeyEvent(0, 1, KeyEvent.ACTION_DOWN, key, 0, meta, 42, 0, 0, source)
            org.robolectric.Shadows.shadowOf(event).setDevice(device)
            ime.onKeyDown(key, event)
            layout(root, 1080, 1600)
        }
        fun assertTyping() {
            assertTrue(shell.hardwareOverlay)
            assertFalse(bar.hasAccessory)
            assertEquals(View.VISIBLE, tools.visibility)
            assertEquals(View.VISIBLE, bar.visibility)
            assertEquals(View.VISIBLE, shell.getChildAt(0).visibility)
        }
        press()
        for (index in listOf(2, 3)) {
            tools.getChildAt(index).performClick()
            layout(root, 1080, 1600)
            assertTrue(shell.hardwareOverlay)
            assertTrue(bar.hasAccessory)
            assertEquals(index == 2, bar.voiceOpen)
            assertEquals(View.VISIBLE, tools.visibility)
            assertTrue(bar.measuredHeight > tools.measuredHeight)
            press(KeyEvent.META_ALT_ON)
            assertTrue(bar.hasAccessory)
            if (index == 2) ime.recording = true
            press()
            assertFalse(ime.recording)
            assertTyping()
        }
        repeat(2) {
            tools.getChildAt(2).performClick()
            assertTrue(bar.voiceOpen)
            tools.getChildAt(2).performClick()
            assertTyping()
        }
        bar.showVoice(true, {}, {})
        ime.recording = true
        ime.onFinishInputView(false)
        assertFalse(ime.recording)
        assertFalse(bar.hasAccessory)
        bar.showVoice(true, {}, {})
        bar.updateVoice("正在听写", true, true)
        assertTrue(bar.voiceOpen)
        bar.updateVoice("已完成", false, false)
        assertTyping()
        call(shell, "setVoice", true)
        assertFalse(shell.hardwareOverlay)
        press()
        assertTyping()
        val panel = all(root).filterIsInstance<ImeTypingPanel>().single()
        panel.openEmojiPanel()
        assertFalse(shell.hardwareOverlay)
        press()
        assertTyping()
    }

    @Test fun physicalInputShowsIndependentBarAndRestoresTouchHeight() {
        val ime = service(TestEditor(context))
        enableHardware(ime)
        ime.inputMode = OpenLessImeService.InputMode.ENGLISH
        val root = ime.onCreateInputView()
        val shell = OpenLessImeService::class.java.getDeclaredField("flexShell").apply { isAccessible = true }.get(ime) as ImeFlexShell
        fun height(): Int {
            root.requestLayout()
            root.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(2200, View.MeasureSpec.AT_MOST))
            return shell.getChildAt(0).measuredHeight
        }
        val full = height()
        setField(ime, "physicalInput", true)
        shell.requestLayout()
        assertEquals(ime.dp(40), height())
        val bar = shell.findViewWithTag<HardwareCandidateBar>("ime-hardware-candidates")
        assertEquals(View.VISIBLE, bar.visibility)
        assertEquals(ime.dp(40), bar.measuredHeight)
        assertTrue(full > bar.measuredHeight)
        assertTrue(bar.findViewWithTag<View>("ime-show-soft-keyboard").performClick())
        assertEquals(full, height())
        assertEquals(View.GONE, bar.visibility)
        // A touch arriving before the pending collapse layout must win.
        setField(ime, "physicalInput", true)
        val down = android.view.MotionEvent.obtain(0, 0, android.view.MotionEvent.ACTION_DOWN, 1f, 1f, 0)
        try { shell.getChildAt(0).dispatchTouchEvent(down) } finally { down.recycle() }
        assertFalse(ime.compactHardwarePanel())
        assertEquals(full, height())
    }

    @Test fun hardwareCursorTracksScreenMatrixFlipsAndFallsBackWithinBounds() {
        val editor = TestEditor(context)
        val ime = service(editor)
        enableHardware(ime)
        ime.inputMode = OpenLessImeService.InputMode.ENGLISH
        val root = ime.onCreateInputView()
        val shell = all(root).filterIsInstance<ImeFlexShell>().single()
        setField(ime, "physicalInput", true)
        call(ime, "monitorHardwareCursor")
        assertEquals(InputConnection.CURSOR_UPDATE_IMMEDIATE or InputConnection.CURSOR_UPDATE_MONITOR, editor.cursorMode)
        fun position(): android.graphics.Rect {
            layout(root, 1080, 960)
            return shell.touchBounds()
        }
        val idle = position()
        assertEquals(ime.dp(168), idle.width())
        shell.dragHardwareTools(80, -90)
        val moved = position()
        assertEquals(idle.left + 80, moved.left)
        assertEquals(idle.top - 90, moved.top)
        val bar = shell.findViewWithTag<HardwareCandidateBar>("ime-hardware-candidates")
        bar.submit("ni", emptyList(), null)
        val fallback = position()
        assertEquals(540, fallback.centerX())
        assertEquals(shell.height, fallback.bottom)
        fun anchor(x: Float, top: Float) {
            ime.onUpdateCursorAnchorInfo(android.view.inputmethod.CursorAnchorInfo.Builder()
                .setMatrix(android.graphics.Matrix().apply { setTranslate(30f, 40f) })
                .setInsertionMarkerLocation(x, top, top + 12, top + 20, 1).build())
        }
        anchor(150f, 200f)
        val below = position()
        assertEquals(180, below.left)
        assertEquals(260 + ime.dp(4), below.top)
        anchor(1040f, shell.height - 80f)
        val above = position()
        assertEquals(1080, above.right)
        assertEquals(shell.height - 40 - ime.dp(4), above.bottom)
        ime.onUpdateCursorAnchorInfo(android.view.inputmethod.CursorAnchorInfo.Builder().build())
        assertEquals(fallback, position())
        bar.submit("", emptyList(), null)
        assertEquals(moved, position())
        ime.onViewClicked(false)
        assertFalse(ime.compactHardwarePanel())
    }

    private fun enableHardware(ime: OpenLessImeService) {
        ime.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE).edit()
            .putBoolean(ImeHardwarePreferences.ENABLED, true).apply()
    }

    @Test @Config(sdk = [34]) fun voiceKeyDownRepeatAndReleaseBelongToOneShortcut() {
        val ime = service(TestEditor(context))
        enableHardware(ime)
        val key = KeyEvent.KEYCODE_F4
        val source = android.view.InputDevice.SOURCE_KEYBOARD
        val device = org.robolectric.shadows.InputDeviceBuilder.newBuilder()
            .setId(42).setSources(source).setExternal(true).setName("Keyboard").build()
        fun event(action: Int, repeat: Int = 0) = KeyEvent(0, 1, action, key, repeat, 0, 42, 0, 0, source)
            .also { shadowOf(it).setDevice(device) }
        val prefs = ime.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
        assertFalse(ime.onKeyDown(key, event(KeyEvent.ACTION_DOWN)))
        prefs.edit().putBoolean(ImeHardwarePreferences.VOICE, true).apply()
        assertTrue(ime.onKeyDown(key, event(KeyEvent.ACTION_DOWN)))
        assertTrue(ime.onKeyDown(key, event(KeyEvent.ACTION_DOWN, 1)))
        prefs.edit().putBoolean(ImeHardwarePreferences.VOICE, false).apply()
        assertTrue(ime.onKeyUp(key, event(KeyEvent.ACTION_UP)))
        assertFalse(ime.onKeyDown(key, event(KeyEvent.ACTION_DOWN)))
    }

    @Test fun voiceShortcutHonorsToggleAndHostModifiers() {
        for (key in listOf(KeyEvent.KEYCODE_F4, KeyEvent.KEYCODE_VOICE_ASSIST, KeyEvent.KEYCODE_V)) {
            val chord = key == KeyEvent.KEYCODE_V
            assertEquals(PhysicalKeyboard.Shortcut.VOICE, PhysicalKeyboard.shortcut(key, chord, chord, false, true))
            assertNull(PhysicalKeyboard.shortcut(key, chord, chord, false, false))
            assertNull(PhysicalKeyboard.shortcut(key, chord, chord, true, true))
        }
        assertNull(PhysicalKeyboard.shortcut(KeyEvent.KEYCODE_V, true, false, false, true))
    }

    @Test fun ctrlAltAndMetaHostShortcutsAreNotIntercepted() {
        val service=Robolectric.buildService(OpenLessImeService::class.java).get()
        val method=OpenLessImeService::class.java.getDeclaredMethod("handleHardwareTyping",Int::class.javaPrimitiveType,KeyEvent::class.java).apply{isAccessible=true}
        for(meta in listOf(KeyEvent.META_CTRL_ON,KeyEvent.META_ALT_ON,KeyEvent.META_META_ON)) for(code in listOf(KeyEvent.KEYCODE_A,KeyEvent.KEYCODE_ESCAPE,KeyEvent.KEYCODE_1,KeyEvent.KEYCODE_DPAD_LEFT)) {
            assertEquals(false,method.invoke(service,code,KeyEvent(0,0,KeyEvent.ACTION_DOWN,code,0,meta)))
        }
    }
    private fun withClipboard(onPaste: (String) -> Unit = {}, block:(ImeClipboardPanel)->Unit) { Robolectric.buildActivity(Activity::class.java).setup().use{owner->val p=ImeClipboardPanel(owner.get(),ImePalette.resolve(false),View(owner.get()),false,onPaste,{ _, _, _ -> })
        owner.get().setContentView(p);p.render(1,emptyList());layout(p);block(p)} }
    @Test fun longClipboardPreviewIsCompleteScrollableAndRequiresExplicitPaste() {withClipboard{p->val text="0012\nhttps://example.org/?x=%2F&n=0001\n"+"长文".repeat(5000);var pasted=""
        p.showPreview(text){pasted=text};layout(p);assertEquals("",pasted);val view=p.findViewWithTag<TextView>("ime-clipboard-preview-text");assertEquals(text,view.text.toString());assertTrue(view.parent is android.widget.ScrollView)
        p.findViewWithTag<View>("ime-clipboard-preview-confirm").performClick();assertEquals(text,pasted);assertNull(p.findViewWithTag<View>("ime-clipboard-preview"))} }
    @Test fun clipboardPreviewCancelNeverPastes() {withClipboard{p->var count=0;p.showPreview("x".repeat(1000)){count++};p.findViewWithTag<View>("ime-clipboard-preview-cancel").performClick();assertEquals(0,count)} }
    @Test fun staleClipboardConfirmCannotPasteAfterEditorChange() {withClipboard{p->var count=0;p.showPreview("x".repeat(1000)){count++};val old=p.findViewWithTag<View>("ime-clipboard-preview-confirm");p.render(2,emptyList());old.performClick();assertEquals(0,count)} }
    @Test fun clipboardConfirmIsSingleUseAndBlockedStateRevokesIt() {withClipboard{p->var count=0;p.showPreview("x".repeat(1000)){count++};val confirm=p.findViewWithTag<View>("ime-clipboard-preview-confirm");confirm.performClick();confirm.performClick();assertEquals(1,count)
        p.showPreview("y".repeat(1000)){count++};val blocked=p.findViewWithTag<View>("ime-clipboard-preview-confirm");p.setBlocked(true);blocked.performClick();assertEquals(1,count)} }
    private class TestEditor(context: Context) : android.view.inputmethod.BaseInputConnection(View(context), true) {
        var cursorMode = 0
        override fun requestCursorUpdates(cursorUpdateMode: Int): Boolean {
            cursorMode = cursorUpdateMode
            return true
        }
        var value: CharSequence = "宿主正文"
        var start = 1
        var end = 1
        var finishCalls = 0
        val commits = mutableListOf<String>()
        var composingWrites = 0
        override fun getExtractedText(request: android.view.inputmethod.ExtractedTextRequest?, flags: Int) = android.view.inputmethod.ExtractedText().apply {
            text=value;startOffset=0;partialStartOffset=-1;partialEndOffset=-1;selectionStart=start;selectionEnd=end
        }
        override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean { commits+=text.toString();return true }
        override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean { composingWrites++;return true }
        override fun finishComposingText(): Boolean { finishCalls++;return true }
    }
    private fun setField(target:Any, name:String, value:Any?) {
        var type:Class<*>?=target.javaClass
        while(type!=null){val field=runCatching{type!!.getDeclaredField(name)}.getOrNull();if(field!=null){field.isAccessible=true;field.set(target,value);return};type=type.superclass}
        error("Missing field $name")
    }
    private fun service(editor:TestEditor):OpenLessImeService = Robolectric.buildService(OpenLessImeService::class.java).get().also {
        setField(it,"mStartedInputConnection",editor);setField(it,"mInputEditorInfo",EditorInfo().apply{inputType=android.text.InputType.TYPE_CLASS_TEXT;packageName="test.editor";fieldId=1})
        setField(it,"mIsInputViewShown",true);setField(it,"mDecorViewVisible",true)
    }
    private fun call(target:Any,name:String,vararg args:Any?): Any? {
        val method=target.javaClass.declaredMethods.single{it.name==name}.apply{isAccessible=true};return method.invoke(target,*args)
    }
    private fun withPasteService(block:(OpenLessImeService,TestEditor,ImeClipboardPanel)->Unit) {
        val e = TestEditor(context)
        val s = service(e)
        withClipboard(onPaste = { call(s,"pasteClipboardHistory",it) }) { p ->
            val f=OpenLessImeService::class.java.getDeclaredField("inputMode").apply{isAccessible=true}
            f.set(s,f.type.enumConstants.single{(it as Enum<*>).name=="CLIPBOARD"});setField(s,"clipboardPanel",p)
            block(s,e,p)
        }
    }
    @Test fun serviceLongPasteIsImmediateAndPreservesPayloadExactly() = withPasteService { _, e, p ->
        val text = " 0012\nhttps://example.org/a%2Fb?q=0001#frag\n" + "abc".repeat(100)
        p.render(1, listOf(text))
        p.findViewWithTag<View>("ime-clip-item-0").performClick()
        assertEquals(listOf(text), e.commits)
        assertNull(p.findViewWithTag<View>("ime-clipboard-preview"))
    }
    @Suppress("UNCHECKED_CAST")
    private fun writeTarget(s: OpenLessImeService, p: ImeClipboardPanel) =
        (call(s,"clipboardWriteTarget",p) as () -> Boolean).also { assertTrue(it()) }
    @Test fun polishTargetRevalidatesSelection() = withPasteService { s, e, p ->
        val valid = writeTarget(s, p); e.start = 2; assertFalse(valid())
    }
    @Test fun polishTargetRevalidatesDocument() = withPasteService { s, e, p ->
        val valid = writeTarget(s, p); e.value = "changed"; assertFalse(valid())
    }
    @Test fun polishTargetRevalidatesConnectionIdentity() = withPasteService { s, _, p ->
        val valid = writeTarget(s, p); setField(s,"mStartedInputConnection",TestEditor(context)); assertFalse(valid())
    }
    @Test fun polishTargetRevalidatesEpochAndSelectionRevision() = withPasteService { s, _, p ->
        val valid = writeTarget(s, p); setField(s,"dangerousEditorRevision",99L); assertFalse(valid())
    }
    @Test fun cancellationNeverErasesAlreadyConfirmedSelectedBody() {
        val e=TestEditor(context).apply{start=0;end=value.length};val s=service(e)
        call(s,"clearPinyinEncoding");assertEquals(0,e.composingWrites);assertTrue(e.commits.isEmpty());assertEquals(0,e.finishCalls)
    }
    @Test fun cancellingKeyboardPinyinDoesNotTouchAnIndependentEditorComposingSpan() {
        val e=TestEditor(context);val composing=android.text.SpannableString("nihao")
        android.view.inputmethod.BaseInputConnection.setComposingSpans(composing)
        e.value=android.text.SpannableStringBuilder("正文").append(composing)
        val s=service(e)
        call(s,"clearPinyinEncoding");assertEquals(0,e.composingWrites);assertTrue(e.commits.isEmpty());assertEquals(0,e.finishCalls)
    }
    @Test fun editorEvidenceDetectsTextSelectionCompositionAndRevisionChanges() {
        val s=ImeClipboardEditorSnapshot("0012\n原文",0,2,-1,-1,1)
        assertNotEquals(s,s.copy(text="new"));assertNotEquals(s,s.copy(start=1));assertNotEquals(s,s.copy(end=3));assertNotEquals(s,s.copy(composingStart=0));assertNotEquals(s,s.copy(revision=2));assertEquals(s,s.copy())
    }
}
