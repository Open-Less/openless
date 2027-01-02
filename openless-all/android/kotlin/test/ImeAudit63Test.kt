package com.openless.app

import android.os.Looper
import android.view.View
import android.view.KeyEvent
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
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@LooperMode(LooperMode.Mode.PAUSED)
class ImeAudit63Test {
    @Test fun appliedRetriesOnlyAckAndUnknownCannotRedispatch() {
        val write = ImePendingWrite()
        var sends = 0
        write.stage("甲")
        assertTrue(runCatching { write.flush({ sends++; ImePendingWrite.Outcome.APPLIED }) { error("ack") } }.isFailure)
        assertEquals(ImePendingWrite.Phase.NEED_ACK, write.phase)
        write.flush({ sends++; error("redispatched") })
        assertEquals(1, sends)
        write.stage("乙")
        repeat(3) { assertTrue(runCatching { write.flush({ sends++; error("ambiguous") }) }.isFailure) }
        assertEquals(2, sends); assertEquals(ImePendingWrite.Phase.UNKNOWN, write.phase)
        write.reset(); write.stage("丙")
        runCatching { write.flush({ ImePendingWrite.Outcome.NOT_SENT }) }
        write.flush({ sends++; ImePendingWrite.Outcome.APPLIED })
        assertEquals(3, sends); assertEquals("",write.text)
    }

    private fun drain() {
        RimeTaskQueue.executor.submit {}.get(5,TimeUnit.SECONDS)
        shadowOf(Looper.getMainLooper()).idle()
    }
    @Test fun workerAckFaultAndUnknownNeverReplayCommittedText() {
        for (unknown in listOf(false,true)) {
            var sends = 0; var acks = 0; var keys = 0; var pending = ""
            val model = RimePinyinController(RuntimeEnvironment.getApplication(),request = { op, _, _ ->
                when (op) {
                    "key" -> { keys++; if (keys == 1) pending = "字" }
                    "ack" -> { if (++acks == 1) error("ack failed"); pending = "" }
                }
                JSONObject().put("session","s").put("revision",1).put("input","").put("commit",pending).put("candidates",JSONArray())
            }, initialize = {},ready = {true},engineGeneration = {1L})
            model.bindDelivery { sends++; if (unknown) ImePendingWrite.Outcome.UNKNOWN else ImePendingWrite.Outcome.APPLIED }
            fun input() {
                model.appendLetter('z') {}
                val gate = RimeTaskQueue.executor.submit {}
                val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(3)
                while (!gate.isDone && System.nanoTime() < deadline) { shadowOf(Looper.getMainLooper()).idle(); Thread.yield() }
                assertTrue(gate.isDone); drain()
            }
            try {
                input(); input(); assertEquals(1,sends)
                if (unknown) {
                    assertEquals(1,keys); assertEquals(0,acks); assertTrue(model.outcomeUnknown())
                    model.discardAction {}.invoke(); drain(); assertFalse(model.outcomeUnknown())
                } else { assertEquals(2,keys); assertEquals(2,acks) }
            } finally { model.shutdown(); drain() }
        }
    }
    @Test fun nativeRangesAreSingleFlightAndForgetUsesSecondOccurrence() {
        val ranges = mutableListOf<String>(); var deleted = ""
        val controller = RimePinyinController(RuntimeEnvironment.getApplication(), request = { op, _, arg ->
            if (op == "delete_candidate") deleted = arg
            val offset = if (op == "candidates" && arg.isNotEmpty()) { ranges += arg; arg.substringBefore('@').toInt() } else 0
            val rows = List(if (offset == 0) 64 else 32) { if (it == 0) "同" else "${offset + it}" }
            JSONObject().put("session","s").put("revision",7).put("input","tong").put("candidates",JSONArray(rows))
                .put("candidateOffset",offset).put("candidateHasNext",offset < 96)
        }, initialize = {}, ready = { true }, engineGeneration = { 3L })
        try {
            var shown = emptyList<String>()
            val update: (List<String>) -> Unit = { shown = it }
            controller.refresh(update); drain()
            val first = shown
            val page = controller.nextPageLoader(update)!!
            page(); page(); drain(); page(); drain()
            assertEquals(96, shown.size)
            // jgrid跨页重排: whole menu re-sorted long-to-short; page<=64 rows are all len1 (同 han=1, digits han=0), 同 from later pages (stub repeats it) is a second copy, first-page items all present
            assertEquals("同", shown.first()); assertEquals(2, shown.count { it == "同" }) // page2 stub 同 at offset64 only once in displayed 96 (page at 96 not yet loaded at this assert)
            assertTrue(first.all { it in shown })
            controller.nextPageLoader(update)!!(); drain()
            assertEquals(listOf("64@7","96@7"),ranges); assertNull(controller.nextPageLoader(update))
            controller.candidateDeletion(controller.candidateIdentity("同",1),update) {}.invoke(); drain()
            assertEquals("64@7",deleted)
            controller.clear(); page(); drain(); assertEquals(2,ranges.size)
        } finally { controller.shutdown() }
    }
    @Test fun legalPrefixesAndBoundedGlide() {
        assertTrue('g' in ImePinyinPrior.after("nizhuan")); assertTrue('h' in ImePinyinPrior.after("ni'z"))
        assertTrue(ImePinyinPrior.after("xyz!").isEmpty())
        val path = ImeGlideBuffer(); repeat(300) { path.add(.1f,.2f,'q') }
        assertFalse(path.isGlide); assertEquals(1,path.finish().size)
        repeat(512) { path.add(if (it % 2 == 0) .8f else .5f,.5f,'h') }
        assertTrue(path.isGlide); assertTrue(path.finish().size in 2..256)
        assertEquals(.1f to .2f,path.finish().first()); assertEquals(.5f to .5f,path.finish().last())
    }
    @Test fun menuReopensOnZeroAndFloatingBodyExcludesPill() {
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
            val c = owner.get(); val palette = ImePalette.resolve(false)
            c.getSharedPreferences("openless_ime_ui",0).edit().clear().putString("ime_keyboard_form","Floating")
                .putInt("ime_floating_width_dp",100).putInt("ime_floating_height_dp",100).commit()
            val header = ImeKeyboardHeader(c,palette,View(c),null,{},{},{},{})
            val panel = ImeTypingPanel(c,palette,header,{},{},{false},{})
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
            panel.useFlexShell()
            val shell = ImeFlexShell(c,panel); shell.attachOverlay(panel.preeditHeadroom); c.setContentView(shell)
            fun layout() {
                shell.measure(View.MeasureSpec.makeMeasureSpec(420,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(720,View.MeasureSpec.EXACTLY))
                shell.layout(0,0,420,720)
            }
            layout(); val bounds = shell.touchBounds()
            assertTrue(bounds.width() >= 316); assertTrue(bounds.height() >= 260)
            val slotHeight = panel.preeditHeadroom.height
            assertTrue(slotHeight > 0)
            panel.submitCandidates(emptyList(),"ni",displayFrame=true); layout()
            assertEquals(bounds,shell.touchBounds())
            assertEquals(View.GONE, shell.controls.rail.visibility)
            assertEquals(0, shell.controls.rail.height)
            assertEquals(bounds.top, shell.controls.rail.bottom)
            assertEquals(shell.controls.rail.top, panel.preeditHeadroom.bottom)
            assertEquals(slotHeight,panel.preeditHeadroom.height)
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你", {})),null,displayFrame=true); layout()
            assertEquals(View.GONE, shell.controls.rail.visibility)
            panel.submitCandidates(emptyList(),null,displayFrame=true); layout()
            assertEquals(View.VISIBLE, shell.controls.rail.visibility)
            assertEquals(bounds,shell.touchBounds()); assertEquals(slotHeight,panel.preeditHeadroom.height)
            header.onTools!!(); layout()
            val pager = panel.findViewWithTag<ImeToolPager>("ime-tool-pager")
            pager.showPage(1,false); layout(); assertEquals(1,pager.selectedPage)
            val tile = pager.findViewWithTag<android.view.ViewGroup>("ime-toolbar-floating")
            val label = tile.getChildAt(1) as android.widget.TextView
            assertEquals("悬浮键盘", label.text.toString()); assertTrue(label.width > 0)
            assertEquals(0,label.layout.getEllipsisCount(0))
            header.onTools!!(); header.onTools!!(); layout()
            assertEquals(0,pager.selectedPage); assertEquals(0,pager.scroll.scrollX)
        }
    }
    @Test fun expandedHardwareUsesFilteredOrderAndSkipsRevokedSlots() {
        Robolectric.buildActivity(android.app.Activity::class.java).setup().use { owner ->
            val c = owner.get(); val strip = ImeCandidateStrip(c,ImePalette.resolve(false),false)
            val host = android.widget.LinearLayout(c).apply {
                orientation = android.widget.LinearLayout.VERTICAL
                addView(strip,android.widget.LinearLayout.LayoutParams(-1,60))
                addView(strip.expandedView,android.widget.LinearLayout.LayoutParams(-1,180))
            }
            c.setContentView(host)
            var selected = -1
            val rows = List(100) { i -> ImeCandidateStrip.Item(if (i == 0) "多字" else (0x4e00+i).toChar().toString(),{selected=i}) }
            strip.submit(rows,composition="same",displayFrame=true)
            strip.findViewWithTag<View>("ime-cand-expand").performClick()
            val scroll = strip.expandedView.findViewWithTag<android.widget.ScrollView>("ime-candidate-expanded-scroll")
            strip.expandedView.findViewWithTag<View>("ime-expanded-mode").performClick()
            host.measure(View.MeasureSpec.makeMeasureSpec(420,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(260,View.MeasureSpec.EXACTLY))
            host.layout(0,0,420,260)
            assertTrue(strip.handleHardwareKey(KeyEvent.KEYCODE_1)); assertEquals(1,selected)
            strip.submit(rows.filterIndexed { index, _ -> index != 1 },composition="same",displayFrame=true)
            strip.handleHardwareKey(KeyEvent.KEYCODE_1); assertEquals(2,selected)
            repeat(8) { strip.handleHardwareKey(KeyEvent.KEYCODE_DPAD_DOWN) }
            assertTrue(scroll.scrollY > 0)
            strip.handleHardwareKey(KeyEvent.KEYCODE_ENTER); assertEquals(34,selected)
        }
    }
    @Test fun sharedReplayVectors() {
        val fixtures = JSONArray(javaClass.getResourceAsStream("/ime/gesture-replay.json")!!.bufferedReader().use { it.readText() })
        for (n in 0 until fixtures.length()) {
            val fixture = fixtures.getJSONObject(n); val events = fixture.getJSONArray("events")
            val effects = mutableListOf<ImeTouchArbiter.Action>()
            val arbiter = ImeTouchArbiter(false) { effects += it.action }
            val policy = ImeTouchArbiter.Policy(6f,20f,18f,28f,40f,10f,300,40)
            val published = mutableListOf<Int>(); val frames = mutableListOf<() -> Unit>()
            val mailbox = ImeFrameMailbox<Int>({frames += it},{published += it})
            var ticket = ImeRangeTicket(1,"s",1,2,64,3)
            for (i in 0 until events.length()) {
                val op = events.getString(i).substringBefore(':'); val arg = events.getString(i).substringAfter(':').toIntOrNull() ?: 0
                when (op) {
                    "down","delete" -> arbiter.down(arg,ImeTouchArbiter.Behavior(if(op=="delete") ImeTouchArbiter.Kind.DELETE else ImeTouchArbiter.Kind.TEXT),policy,1f,1f,0)
                    "up" -> arbiter.up(arg)
                    "cancel" -> arbiter.cancel()
                    "switch" -> { arbiter.cancel(); mailbox.cancel() }
                    "tick" -> arbiter.tick(arg.toLong())
                    "offer" -> mailbox.offer(arg)
                    "frame" -> frames.removeAt(0).invoke()
                    "page" -> if (ticket.accepts(JSONObject().put("revision",2).put("candidateOffset",arg))) ticket = ticket.copy(offset=arg+32)
                    else -> error(op)
                }
            }
            assertEquals(fixture.optInt("taps"),effects.count { it == ImeTouchArbiter.Action.TAP })
            assertEquals(fixture.optInt("deletes"),effects.count { it == ImeTouchArbiter.Action.DELETE_ONE })
            assertEquals(fixture.optInt("offset",64),ticket.offset)
            assertEquals(fixture.optJSONArray("published")?.toString() ?: "[]",JSONArray(published).toString())
        }
    }
}
