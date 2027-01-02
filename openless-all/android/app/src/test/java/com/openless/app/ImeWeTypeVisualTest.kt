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
        assertEquals(0xFFFFFFFF.toInt(), light.key); assertEquals(0xFF626268.toInt(), dark.key)
        assertEquals(0xFFA5AAB3.toInt(), light.pressed); assertEquals(0xFF343438.toInt(), dark.pressed)
        assertEquals(0xFFB2B6BD.toInt(), light.auxiliary); assertEquals(0xFF3A3A3F.toInt(), dark.auxiliary)
        assertEquals(0xFFD3D5DA.toInt(), light.surface)
        assertEquals(0xFF2B5EED.toInt(), light.accent); assertEquals(0xFF0A84FF.toInt(), dark.accent)
        assertEquals(0xFFC9CCD1.toInt(), light.gradientEnd); assertEquals(0xFF1D1D20.toInt(), dark.gradientEnd)
        assertEquals(0x4D000000, light.secondaryLabel); assertEquals(0x4DFFFFFF, dark.secondaryLabel)
        assertEquals(16f, light.keyRadius(1080f, 628f), 0f)
        assertEquals(8f, light.keyRadius(540f, 628f), 0f)
        assertEquals(8f, light.keyRadius(1080f, 314f), 0f)
        assertEquals(0x4DFFFFFF, dark.shadow(false, true))
    }
    @Test fun voiceHasNoPaintedSurfaceAroundItsButtons() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            val prefs = context.getSharedPreferences("openless_ime_ui", 0)
            prefs.edit().clear().putString("ime_keyboard_form", "Floating").commit()
            val body = View(context).apply { setBackgroundColor(android.graphics.Color.WHITE) }
            val shell = ImeFlexShell(context, body)
            context.setContentView(shell)
            shell.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(1200, View.MeasureSpec.EXACTLY))
            shell.layout(0, 0, 1080, 1200)
            shell.controls.rail.getChildAt(0).performClick()
            shell.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(1200, View.MeasureSpec.EXACTLY))
            shell.layout(0, 0, 1080, 1200)
            val bitmap = Bitmap.createBitmap(1080, 1200, Bitmap.Config.ARGB_8888)
            shell.draw(Canvas(bitmap))
            val voice = shell.controls.voice
            assertEquals(View.GONE, shell.controls.rail.visibility)
            for (x in voice.left until voice.right) {
                assertEquals(0, bitmap.getPixel(x, voice.top))
                assertEquals(0, bitmap.getPixel(x, voice.top - 1))
            }
            val actions = voice.getChildAt(0) as android.view.ViewGroup
            val mic = (0 until actions.childCount).map { actions.getChildAt(it) }.filterIsInstance<ImeVoiceButton>().single()
            assertTrue(mic.elevation > 0)
            assertEquals(mic.width, mic.height)
            val bounds = android.graphics.Rect(0, 0, mic.width, mic.height)
            shell.offsetDescendantRectToMyCoords(mic, bounds)
            assertTrue(bitmap.getPixel(bounds.centerX(), bounds.centerY()) != 0)
            prefs.edit().clear().commit()
        }
    }

    @Test fun editingDrawsTheCaretWithoutChangingTextOrGlyphPositions() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), {}, {}, { false }, {})
            context.setContentView(panel)
            panel.submitCandidates(emptyList(), "nihao", displayFrame = true, formatted = "ni hao")
            val label = panel.findViewWithTag<TextView>("ime-cand-preedit")
            label.performClick()
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY))
            panel.layout(0, 0, 1080, 900)
            val line = label.layout
            for (position in listOf(0, 5)) {
                panel.setDraftCursor(position)
                assertEquals("ni'hao", label.text.toString())
                assertSame(line, label.layout)
                val bitmap = Bitmap.createBitmap(label.width, label.height, Bitmap.Config.ARGB_8888)
                label.draw(Canvas(bitmap))
                val x = label.totalPaddingLeft + line.getPrimaryHorizontal(if (position == 0) 0 else label.length()).toInt()
                val y = (label.baseline + label.paint.ascent() + 1).toInt()
                val width = (0 until bitmap.width).sumOf { android.graphics.Color.alpha(bitmap.getPixel(it, y)) } / 255f
                assertTrue(android.graphics.Color.alpha(bitmap.getPixel(x, y)) > 0)
                assertEquals(1.5f * context.resources.displayMetrics.density, width, .15f)
            }
        }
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
