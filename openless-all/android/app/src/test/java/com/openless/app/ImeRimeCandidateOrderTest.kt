package com.openless.app

import android.os.Looper
import java.util.concurrent.TimeUnit
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [28])
@LooperMode(LooperMode.Mode.PAUSED)
class ImeRimeCandidateOrderTest {
    private fun drain() {
        RimeTaskQueue.executor.submit {}.get(5, TimeUnit.SECONDS)
        shadowOf(Looper.getMainLooper()).idle()
    }

    @Test fun exactCodeStaysFirstAndPagedDuplicatesRetainAbsoluteHandles() {
        // Native expanded menus read 64 rows initially, then at most 32 per range.
        val phrases = List(61) { "同${'一' + it}" }
        val first = listOf("同", "同学", "铜") + phrases
        val firstShown = listOf("同", "铜", "同学") + phrases
        val native = (first + listOf("同学们", "同", "通", "同")).toMutableList()
        val calls = mutableListOf<String>()
        var revision = 7
        val controller = RimePinyinController(RuntimeEnvironment.getApplication(), request = { op, _, arg ->
            if (op == "select_absolute" || op == "delete_candidate") calls += "$op:$arg"
            if (op == "delete_candidate") native.removeAt(arg.substringBefore('@').toInt())
            if (op == "delete_candidate" || op == "select_absolute") revision++
            val page = op == "candidates" && arg.isNotEmpty()
            if (page) calls += "page:$arg"
            val offset = if (page) arg.substringBefore('@').toInt() else 0
            val rows = native.drop(offset).take(if (page) 32 else 64)
            JSONObject().put("session", "s").put("revision", revision).put("input", "tong")
                .put("candidates", JSONArray(rows))
                .put("candidateOffset", offset).put("candidateHasNext", offset + rows.size < native.size)
        }, initialize = {}, ready = { true }, engineGeneration = { 3L })
        try {
            var shown = emptyList<String>()
            val update: (List<String>) -> Unit = { shown = it }
            controller.refresh(update); drain()
            // Single-syllable matches precede completions, preserving native frequency order.
            assertEquals(firstShown, shown)
            val firstHandle = controller.candidateIdentity("同", 0).commitHandle
            controller.nextPageLoader(update)!!.invoke(); drain()
            assertEquals(firstShown + listOf("同", "通", "同", "同学们"), shown)
            assertEquals(firstHandle, controller.candidateIdentity("同", 0).commitHandle)
            assertEquals(null, controller.nextPageLoader(update))
            controller.deleteCandidateAt("同", update, {}, 1); drain()
            assertEquals(firstShown, shown)
            controller.nextPageLoader(update)!!.invoke(); drain()
            assertEquals(firstShown + listOf("通", "同", "同学们"), shown)
            controller.selectCandidateAt("同", update, 1); drain()
            assertEquals(listOf("page:64@7", "delete_candidate:65@7", "page:64@8", "select_absolute:66@8"), calls)
        } finally { controller.shutdown(); drain() }
    }
}
