package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [29], application = Application::class, manifest = Config.NONE)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeWeTypeVisualTest {
    @Test fun evidencePaletteAndGeometryAreIndependentOfDensity() {
        val light = ImePalette.resolve(false); val dark = ImePalette.resolve(true)
        assertEquals(0xFFFCFDFD.toInt(), light.key); assertEquals(0xFF5F5F5F.toInt(), dark.key)
        assertEquals(0xFFB5BAC2.toInt(), light.pressed); assertEquals(0xFF414141.toInt(), dark.pressed)
        assertEquals(0xFFBEC1C6.toInt(), light.auxiliary); assertEquals(dark.pressed, dark.auxiliary)
        assertEquals(0xFFDADCE0.toInt(), light.surface)
        assertEquals(0xFF1CC58E.toInt(), light.accent); assertEquals(0xFF23C891.toInt(), dark.accent)
        assertEquals(0xFFD7D9DD.toInt(), light.gradientEnd); assertEquals(0xFF202020.toInt(), dark.gradientEnd)
        assertEquals(0x4D000000, light.secondaryLabel); assertEquals(0x4DFFFFFF, dark.secondaryLabel)
        assertEquals(16f, light.keyRadius(1080f, 628f), 0f)
        assertEquals(8f, light.keyRadius(540f, 628f), 0f)
        assertEquals(8f, light.keyRadius(1080f, 314f), 0f)
        assertEquals(0x3FFFFFFF, dark.shadow(false, true))
    }
    @Test fun realKeyDrawingUsesExactFacesAndDoesNotHighlightOrdinaryReturn() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            for (dark in listOf(false, true)) {
                val palette = ImePalette.resolve(dark)
                val panel = ImeTypingPanel(context, palette, View(context), onAction = {}, onFeedback = {}, onVoiceStart = { false }, onVoiceEnd = {})
                context.setContentView(panel)
                fun render(label: String) {
                    panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, label, false)
                    panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
                    panel.layout(0, 0, 1080, 900)
                }
                fun pixel(key: View, pressed: Boolean = false): Int {
                    key.isPressed = pressed
                    val bitmap = Bitmap.createBitmap(key.width, key.height, Bitmap.Config.ARGB_8888)
                    key.draw(Canvas(bitmap))
                    return bitmap.getPixel(key.width / 2, 8).also { bitmap.recycle() }
                }
                render("Return")
                val letter = panel.findViewWithTag<View>("ime-key-letters_r1_c1")
                assertEquals(palette.key, pixel(letter)); assertEquals(palette.pressed, pixel(letter, true))
                fun enter(): View {
                    fun all(v: View): List<View> = listOf(v) + if (v is android.view.ViewGroup) (0 until v.childCount).flatMap { all(v.getChildAt(it)) } else emptyList()
                    return all(panel).filterIsInstance<TextView>().single { it.text.toString() in setOf("Return", "Send") }
                }
                assertEquals(palette.auxiliary, pixel(enter()))
                render("Send"); assertEquals(palette.accent, pixel(enter()))
                assertEquals(palette.key, pixel(enter(), true))
            }
        }
    }
}
