package com.openless.app

import android.app.Application
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class)
class ImeHandwritingRecognizerTest {
    @Test fun strokeV3EncodesPenLiftsAndLengthWeightedDeltas() {
        val ink = listOf(listOf(0f to 0f, 1f to 0f), listOf(0f to 0f, 0f to 1f))
        val encoded = ImeStrokeEncoder.encode(ink)!!
        assertEquals(384, encoded.size)
        assertArrayEquals(floatArrayOf(0f,0f,0f,1f), encoded.copyOfRange(0,4), 0f)
        assertArrayEquals(floatArrayOf(1f/47,0f,1f,0f), encoded.copyOfRange(4,8), 1e-6f)
        assertArrayEquals(floatArrayOf(-1f,0f,0f,1f), encoded.copyOfRange(192,196), 1e-6f)
        assertArrayEquals(floatArrayOf(0f,1f/47,1f,0f), encoded.copyOfRange(380,384), 1e-6f)
        assertNull(ImeStrokeEncoder.encode(listOf(listOf(0f to 0f))))
        assertNull(ImeStrokeEncoder.encode(List(41) { ink.first() }))
    }
    @Test fun realBundledCorpusRecognizesCommonCharactersAndRejectsInvalidInk() {
        val engine = ImeHandwritingRecognizer.get(RuntimeEnvironment.getApplication())
        for ((word, ink) in fixtures) {
            val result = engine.recognize(ink)
            assertTrue("$word -> $result", result.take(3).any { it.text == word })
            // Letterbox/translation and denser touch sampling must not change recognition.
            val resized = ink.map { stroke -> stroke.zipWithNext().flatMap { (a,b) -> listOf(a, (a.first+b.first)/2 to (a.second+b.second)/2) }.plus(stroke.last()).map { .15f + it.first * .7f to .12f + it.second * .7f } }
            assertTrue(engine.recognize(resized).take(3).any { it.text == word })
        }
        assertTrue(engine.recognize(emptyList()).isEmpty())
        assertTrue(engine.recognize(listOf(listOf(.5f to .5f))).isEmpty())
        assertTrue(engine.recognize(listOf(listOf(Float.NaN to 0f))).isEmpty())
        assertTrue(engine.recognize(List(33) { listOf(0f to 0f) }).isEmpty())
    }
    @Test fun stackedAndHorizontalInkUseTheSameTemplatesAndLabelsStaySeparate() {
        val context = RuntimeEnvironment.getApplication()
        val first = fixtures[0].second
        val last = fixtures[1].second
        val prefix = ImeHandwritingRecognizer.get(context).recognize(first).first().text
        context.imeOptions().edit().putBoolean(ImeInkOptions.STACK, true)
            .putBoolean(ImeInkOptions.PINYIN, true).apply()
        val stacked = ImeInkReader.recognize(context, TimedInk(first + last, setOf(first.size)))
        assertTrue(stacked.any { it.text == prefix + "好" })
        assertEquals("爨(cuàn)好", ImeInkReader.label("爨好"))
        context.imeOptions().edit().putBoolean(ImeInkOptions.STACK, false)
            .putBoolean(ImeInkOptions.HORIZONTAL, true).apply()
        fun position(ink: InkStrokes, left: Float) = ink.map { stroke ->
            stroke.map { (x, y) -> left + x * .4f to y * .4f }
        }
        val horizontal = ImeInkReader.recognize(context, position(first, 0f) + position(last, .6f))
        assertTrue(horizontal.any { it.text == prefix + "好" })
    }

    companion object {
        // Human-like simplified pen trajectories, not an exact resampled corpus record.
        val fixtures = listOf(
            "你" to listOf(
                listOf(.32f to .12f,.34f to .18f,.27f to .33f,.17f to .46f,.07f to .53f),
                listOf(.27f to .36f,.28f to .46f,.26f to .68f,.25f to .83f),
                listOf(.55f to .10f,.58f to .15f,.53f to .28f,.46f to .40f,.40f to .46f),
                listOf(.50f to .36f,.69f to .31f,.79f to .30f,.81f to .33f,.73f to .44f),
                listOf(.58f to .43f,.62f to .48f,.62f to .81f,.60f to .85f,.49f to .80f),
                listOf(.45f to .57f,.43f to .65f,.39f to .73f),
                listOf(.73f to .56f,.80f to .62f,.85f to .69f,.86f to .73f)),
            "好" to listOf(
                listOf(.28f to .11f,.31f to .16f,.26f to .42f,.21f to .57f,.37f to .69f,.41f to .75f),
                listOf(.38f to .34f,.41f to .38f,.38f to .52f,.33f to .63f,.25f to .72f,.13f to .79f),
                listOf(.06f to .43f,.10f to .45f,.37f to .39f),
                listOf(.48f to .24f,.54f to .25f,.69f to .20f,.75f to .22f,.66f to .34f),
                listOf(.60f to .36f,.65f to .40f,.69f to .55f,.69f to .72f,.66f to .81f,.63f to .84f,.54f to .80f),
                listOf(.44f to .51f,.50f to .52f,.84f to .47f,.94f to .48f))
        )
    }
}
