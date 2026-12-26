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

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImeIdleToolbarTest {
    @Test fun statusOnlyNeverHidesToolbarIncludingRefreshAndError() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{})
            c.setContentView(panel)
            fun shortcutsVisible(visible:Boolean) {
                assertEquals(if (visible) View.VISIBLE else View.GONE, header.findViewWithTag<View>("ime-toolbar-hide").visibility)
                assertEquals(visible,header.findViewWithTag<View>("ime-toolbar-polish").parent.let { (it as View).visibility==View.VISIBLE })
            }
            for(hint in listOf("事务输入就绪","下一词建议","输入失败，请重试", "", null)) {
                panel.submitCandidates(emptyList(),null,hint);imePresentationFrame()
                panel.renderVoice("",false,false)
                panel.setClipboardSuggestion(null,{},{})
                shortcutsVisible(true)
                assertEquals(if(hint?.contains("失败")==true) View.VISIBLE else View.GONE,panel.findViewWithTag<TextView>("ime-input-status").visibility)
            }
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好",{})),"ni");imePresentationFrame()
            shortcutsVisible(false)
            panel.submitCandidates(emptyList(),null,"事务输入就绪");imePresentationFrame()
            shortcutsVisible(true)
            var pasted = 0
            panel.setClipboardSuggestion("可读的剪贴板内容",{ pasted++ },{})
            assertEquals(View.VISIBLE, header.findViewWithTag<View>("ime-toolbar-hide").visibility)
            assertEquals(View.VISIBLE, header.findViewWithTag<View>("ime-toolbar-more").visibility)
            assertEquals(View.GONE, (header.findViewWithTag<View>("ime-toolbar-polish").parent as View).visibility)
            val capsule = header.findViewWithTag<TextView>("ime-toolbar-clipboard-capsule")
            assertEquals("可读的剪贴板内容", capsule.text.toString())
            capsule.performClick()
            assertEquals(1, pasted)
            assertNull(header.findViewWithTag<View>("ime-toolbar-clipboard-capsule"))
            shortcutsVisible(true)
            panel.setClipboardSuggestion(null,{},{})
            shortcutsVisible(true)
            val logo=header.findViewWithTag<TextView>("ime-toolbar-more")
            // 44dcd5f51 made toolbar icons background-free.
            assertNull(logo.background)
            assertTrue(logo.isShown)
            assertTrue(logo.isEnabled && logo.isClickable && logo.isFocusable)
            assertFalse(logo.contentDescription.isNullOrBlank())
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY))
            panel.layout(0,0,1080,900)
            assertTrue(logo.width > 0)
            assertEquals(logo.width,logo.height)
            val bounds = android.graphics.Rect(0, 0, logo.width, logo.height)
            panel.offsetDescendantRectToMyCoords(logo, bounds)
            assertTrue(bounds.left >= 0 && bounds.top >= 0 && bounds.right <= panel.width && bounds.bottom <= panel.height)
            var toolsOpened = 0
            header.onTools = { toolsOpened++ }
            assertTrue(logo.performClick())
            assertEquals(1, toolsOpened)
            logo.draw(Canvas(Bitmap.createBitmap(logo.width,logo.height,Bitmap.Config.ARGB_8888)))
        }
    }
    @Test fun shortAudioAndSilenceHaveDistinctConciseSafeFeedback() {
        val cases=mapOf(
            "recording is too short (less than 100 ms of audio)" to "RecordingTooShort",
            "未收到有效音频，请检查麦克风输入设备后重试" to "NoAudio",
            "transcription provider returned an empty transcript" to "NoSpeech"
        )
        cases.forEach { (message,category) ->
            assertEquals(category,CaptureFailureNotice.category(IllegalStateException(message),"CaptureFinishFailed"))
            assertTrue(CaptureFailureNotice.imeMessage(category,false).length<=10)
            assertNotEquals(CaptureFailureNotice.imeMessage(category,false),CaptureFailureNotice.imeMessage(category,true))
        }
        assertEquals("CaptureFinishFailed",CaptureFailureNotice.category(IllegalStateException("SECRET private speech"),"CaptureFinishFailed"))
        assertEquals("听写失败",CaptureFailureNotice.imeMessage("SECRET private speech",false))
    }
}
