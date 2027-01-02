package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.view.View
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], manifest=Config.NONE, application=Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImeA3FocusedTest {
    @Test fun numericDecimalIsExplicitlyLiteralInBothLanguages() {
        ImeTypingLanguage.entries.forEach { language ->
            val keys = ImeKeyboardLayouts.rows(ImeKeyboardLayer.NUMBERS, language, ImeLetterCase.LOWER, "回车").flatten()
            val key = keys.single { it.id == "numeric_symbol_." }
            assertEquals(".", key.label)
            assertEquals(ImeKeyAction.Text(".", literalDecimal=true), key.action)
        }
    }

    @Test fun chinesePunctuationInkIsHorizontallyCenteredAndLoweredFourDp() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c = owner.get()
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), onAction={}, onFeedback={}, onVoiceStart={false}, onVoiceEnd={})
            c.setContentView(panel)
            for (width in listOf(720,1080)) {
                panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"回车",false)
                panel.measure(View.MeasureSpec.makeMeasureSpec(width,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY))
                panel.layout(0,0,width,900)
                for ((id,glyph) in listOf("bottom_comma" to "，", "bottom_period" to "。")) {
                    val key = panel.findViewWithTag<View>("ime-key-$id")
                    val bitmap = Bitmap.createBitmap(key.width,key.height,Bitmap.Config.ARGB_8888)
                    key.draw(Canvas(bitmap)); bitmap.recycle()
                    fun field(name:String):Any = key.javaClass.getDeclaredField(name).apply { isAccessible=true }.get(key)
                    val paint = field("primaryPaint") as Paint
                    val bounds = Rect().also { paint.getTextBounds(glyph,0,1,it) }
                    val x = key.width/2f + (field("primaryXOffset") as Float)
                    val baseline = field("primaryBaseline") as Float
                    assertEquals(Paint.Align.LEFT, paint.textAlign)
                    assertEquals(key.width/2f, x + bounds.exactCenterX(), .6f)
                    assertEquals(key.height/2f + 4f * c.resources.displayMetrics.density, baseline + bounds.exactCenterY(), .6f)
                }
            }
        }
    }
}
