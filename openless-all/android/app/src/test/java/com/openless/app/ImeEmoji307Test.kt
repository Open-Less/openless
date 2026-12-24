package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Scope 2 verification via the real emoji panel buttons. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], qualifiers = "xxhdpi", application = Application::class, manifest = Config.NONE)
class ImeEmoji307Test {
    private fun views(v: View): List<View> = listOf(v) + if (v is ViewGroup)
        (0 until v.childCount).flatMap { views(v.getChildAt(it)) } else emptyList()

    private fun emojiButtons(panel: ImeKaomojiPanel): List<String> =
        views(panel).filterIsInstance<TextView>()
            .filter { it.contentDescription?.startsWith("输入 ") == true }
            .map { it.contentDescription!!.removePrefix("输入 ").toString() }

    @Test fun categoriesHaveNoExactDuplicatesButCrossCategoryRepeatsSurvive() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val panel = ImeKaomojiPanel(c, ImePalette.resolve(false), { true }, {}, showBack = false)
            c.setContentView(panel)
            // 常用 (initial): no exact duplicate buttons.
            val common = emojiButtons(panel)
            assertEquals("常用 deduped", common.size, common.distinct().size)
            assertTrue(common.contains("👍"))
            // 手势 keeps its own 👍/🙏 even though 常用 also has them (per-category dedup).
            views(panel).filterIsInstance<TextView>().first { it.contentDescription == "手势" }.performClick()
            val gesture = emojiButtons(panel)
            assertEquals(gesture.size, gesture.distinct().size)
            assertTrue("cross-category 👍 preserved in 手势", gesture.contains("👍"))
            assertTrue("cross-category 🙏 preserved in 手势", gesture.contains("🙏"))
            // Variation-selector entry stays distinct from bare form if present.
            views(panel).filterIsInstance<TextView>().first { it.contentDescription == "自然" }.performClick()
            val nature = emojiButtons(panel)
            assertEquals(nature.size, nature.distinct().size)
            assertTrue(nature.contains("☀️"))
            // Skin-tone preservation is covered by dedupeEmojiCategory unit assertions
            // in ImeClipboard307Test (panel data has no toned variants to split).
        }
    }
}
