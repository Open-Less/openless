package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.json.JSONObject
import java.util.concurrent.CompletableFuture

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImeUiBatchTwoTest {
    private fun views(v: View): List<View> = listOf(v) + if(v is ViewGroup) (0 until v.childCount).flatMap { views(v.getChildAt(it)) } else emptyList()
    private fun layout(v: View, w: Int = 420, h: Int = 600) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY)); v.layout(0,0,w,h)
    }
    @Test fun staleToolbarPhraseAndExpandedSymbolsAreGone() {
        val a=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val p=a.get().getSharedPreferences("stale-toolbar-b2",0)
            p.edit().clear().putString("ime_toolbar_order","phrases,symbols,translation,polish").putString("ime_toolbar_hidden","").commit()
            assertFalse(ImeToolbarConfig.order(p).contains("phrases")); assertFalse(ImeToolbarConfig.visible(p).contains("phrases"))
            assertFalse(ImeToolbarConfig.tools.containsKey("symbols")); assertFalse(ImeToolbarConfig.tools.containsKey("phrases"))
            assertTrue(ImeToolbarConfig.labels.containsKey("symbols"))
        } finally { a.pause().stop().destroy() }
    }
    @Test fun translationEditorSeparatesSourcePreviewSendAndClose() {
        val a=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var text=""; var sends=0; var closes=0; var generates=0
            val editor=ImeToolEditor(a.get(),ImePalette.resolve(false),false,{text=it},{generates++},{sends++},{closes++},{},{})
            a.get().setContentView(editor); layout(editor)
            val source=editor.findViewWithTag<EditText>("ime-tool-source")
            val send=editor.findViewWithTag<Button>("ime-tool-send")
            source.setText("你好"); assertEquals("你好",text); assertEquals(0,sends); assertFalse(send.isEnabled)
            assertNull(editor.findViewWithTag<View>("ime-tool-generate")); assertEquals(0,generates)
            assertNull(editor.findViewWithTag<View>("ime-tool-source-language"))
            assertNull(editor.findViewWithTag<View>("ime-tool-preview"))
            editor.render(ImeStudioState("你好","zh","en","Hello","仅预览",emptyList()),false)
            assertEquals(0,sends); assertTrue(send.isEnabled); assertEquals("发送",send.contentDescription.toString())
            send.performClick(); assertEquals(1,sends)
            source.setText("修改"); assertFalse(send.isEnabled)
            editor.render(ImeStudioState("你好","zh","en","stale","",emptyList()),false)
            assertEquals("修改",source.text.toString());assertFalse(send.isEnabled)
            editor.render(ImeStudioState("修改","zh","en",null,"",emptyList()),false)
            assertEquals("修改",source.text.toString())
            editor.findViewWithTag<Button>("ime-tool-close").performClick(); assertEquals(1,closes)
            assertNull(editor.findViewWithTag<View>("ime-tool-styles"))
        } finally { a.pause().stop().destroy() }
    }
    @Test fun polishStyleEntryIsLeftOfCloseAndPreviewIsScrollableAndUntruncated() {
        val a=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var styles=0; var edits=0
            val editor=ImeToolEditor(a.get(),ImePalette.resolve(true),true,{edits++},{},{},{},{styles++},{})
            a.get().setContentView(editor); layout(editor)
            val full="润色结果".repeat(512)
            editor.render(ImeStudioState("草稿","zh","en",null,"",emptyList(),aiPreview=full),false)
            assertEquals(0,edits)
            assertNull(editor.findViewWithTag<View>("ime-tool-preview"))
            assertNull(editor.findViewWithTag<View>("ime-tool-generate"))
            val style=editor.findViewWithTag<Button>("ime-tool-styles");val close=editor.findViewWithTag<Button>("ime-tool-close")
            assertTrue(style.right<=close.left);style.performClick();assertEquals(1,styles)
            editor.render(ImeStudioState("草稿","zh","en",null,"",emptyList(),aiPreview=full,aiBusy=true),false)
            assertFalse(editor.findViewWithTag<Button>("ime-tool-send").isEnabled)
            editor.render(ImeStudioState("草稿","zh","en",null,"",emptyList(),aiPreview=full),true)
            assertFalse(editor.findViewWithTag<Button>("ime-tool-send").isEnabled); assertFalse(editor.source.isEnabled)
        } finally { a.pause().stop().destroy() }
    }
    @Test fun polishSendClearsToCancelAndTypingRestoresSend() {
        val a=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var sends=0; var cancels=0
            val editor=ImeToolEditor(a.get(),ImePalette.resolve(false),true,{},{sends++},{cancels++},{},{},{})
            a.get().setContentView(editor)
            val button=editor.findViewWithTag<Button>("ime-tool-send")
            editor.render(ImeStudioState("草稿","zh","en",null,"",emptyList()),false)
            button.performClick(); assertEquals(1,sends)
            editor.render(ImeStudioState("草稿","zh","en",null,"",emptyList(),aiPreview="润色结果"),false)
            assertEquals("取消",button.contentDescription); assertEquals("草稿",editor.source.text.toString())
            button.performClick(); assertEquals(1,cancels)
            editor.render(ImeStudioState("","zh","en",null,"",emptyList()),false)
            assertEquals("",editor.source.text.toString()); assertFalse(button.isEnabled)
            editor.source.setText("新草稿")
            editor.render(ImeStudioState("新草稿","zh","en",null,"",emptyList()),false)
            assertEquals("发送",button.contentDescription); button.performClick(); assertEquals(2,sends)
        } finally { a.pause().stop().destroy() }
    }
    private fun model() = ImeLiveSession({_,_,_->"{\"ok\":true,\"response\":\"{\\\"events\\\":[]}\"}"},object:ImeLivePort {
        override fun capture()=CompletableFuture.completedFuture<ImeLiveSnapshot?>(null)
        override fun execute(grant:JSONObject,claim:(ImeLiveSnapshot)->Boolean)=CompletableFuture.completedFuture(ImeLiveReceipt("not_applied",null,""))
        override fun legacyBackspace()=CompletableFuture.completedFuture(Unit)
    },object:ImeLiveDecoder { override fun decode(raw:String)=CompletableFuture.completedFuture(emptyList<String>()) },{_,_,_->},{},proConfig="{\"ai_panel\":true,\"translation\":true,\"tool_editor\":true}")
    @Test fun revokedRowsDisappearImmediatelyAndStayGoneAcrossFrames() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val strip = ImeCandidateStrip(activity.get(), ImePalette.resolve(false), false)
            activity.get().setContentView(strip)
            val old = ImeCandidateStrip.Item("旧", { fail("revoked selection") })
            var selected = false
            val fresh = ImeCandidateStrip.Item("新", { selected = true })
            fun offer(item: ImeCandidateStrip.Item) {
                strip.submit(listOf(item), "x", displayFrame = true)
                layout(strip)
            }
            fun chip(label: String) = views(strip).filterIsInstance<android.widget.TextView>()
                .firstOrNull { it.text.toString() == label && it.visibility == View.VISIBLE }
            val main = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper())
            offer(old)
            offer(fresh)
            assertNull(chip("旧"))
            assertTrue(chip("新")!!.isEnabled)
            main.idleFor(150, java.util.concurrent.TimeUnit.MILLISECONDS)
            offer(fresh)
            main.idleFor(110, java.util.concurrent.TimeUnit.MILLISECONDS)
            layout(strip)
            assertNull(chip("旧"))
            chip("新")!!.performClick()
            assertTrue(selected)
        } finally { activity.pause().stop().destroy() }
    }

    @Test fun dockHeightAndKeyPositionStayFixedAcrossToolToggles() {
        val activity = Robolectric.buildActivity(Activity::class.java).setup()
        val owner = model()
        try {
            val c = activity.get()
            val host = object : android.widget.FrameLayout(c) {
                var extra = 0
                override fun onMeasure(w: Int, h: Int) = super.onMeasure(w,
                    View.MeasureSpec.makeMeasureSpec(350 + extra, View.MeasureSpec.EXACTLY))
            }
            val panel = ImeTypingPanel(c, ImePalette.resolve(false), View(c), {}, {}, {false}, {},
                onRequestFeature = { owner }, onExtensionHeightChanged = { host.extra = it; host.requestLayout() })
            panel.useFlexShell()
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
            host.addView(panel)
            val shell = ImeFlexShell(c, host)
            c.setContentView(shell)
            fun geometry(): Pair<Int, Int> {
                shell.measure(View.MeasureSpec.makeMeasureSpec(420, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.AT_MOST))
                shell.layout(0, 0, 420, shell.measuredHeight)
                val key = panel.findViewWithTag<View>("ime-key-space")
                val rect = android.graphics.Rect()
                key.getDrawingRect(rect)
                shell.offsetDescendantRectToMyCoords(key, rect)
                return shell.height to rect.top
            }
            val initial = geometry()
            for (tool in listOf("translation", "polish")) {
                panel.openTool(tool)
                assertTrue(host.extra > 0)
                assertEquals(initial, geometry())
                panel.closeTransientUi()
                assertEquals(0, host.extra)
                assertEquals(initial, geometry())
            }
            val voice = shell.findViewWithTag<View>("ime-floating-voice")
            assertTrue(voice.background is android.graphics.drawable.ColorDrawable)
        } finally { owner.close(); activity.pause().stop().destroy() }
    }

    @Test fun bothExtensionsStayAboveVisibleKeyboardAndRestoreAfterRendererReplacement() {
        val a=Robolectric.buildActivity(Activity::class.java).setup(); val model=model()
        try {
            var extra=0
            fun panel()=ImeTypingPanel(a.get(),ImePalette.resolve(false),View(a.get()),{},{},{false},{},onRequestFeature={model},onExtensionHeightChanged={extra=it}).apply {
                renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
            }
            for(tool in listOf("translation","polish")) {
                val p=panel(); a.get().setContentView(p); p.openTool(tool);layout(p)
                val editor=p.findViewWithTag<View>("ime-${tool}-extension")
                val key=p.findViewWithTag<View>("ime-key-space")
                assertTrue(editor.isShown); assertTrue(key.isShown); assertTrue(extra>0)
                val e=android.graphics.Rect();val k=android.graphics.Rect()
                editor.getDrawingRect(e);key.getDrawingRect(k);p.offsetDescendantRectToMyCoords(editor,e);p.offsetDescendantRectToMyCoords(key,k)
                assertTrue(e.bottom<=k.top)
                val density = p.resources.displayMetrics.density
                assertTrue(extra <= 150 * density)
                assertEquals(extra, p.toolExtensionHeightPx)
                assertEquals(extra, (editor.parent as View).height)
                assertTrue(e.top >= p.findViewWithTag<View>("ime-preedit-headroom").bottom)
                // The raised extension shares the keyboard surface. Only the source
                // and arrow sit together in a rounded row, not a second floating card.
                assertEquals(0f, editor.elevation, 0f)
                val send = editor.findViewWithTag<View>("ime-tool-send")
                val source = editor.findViewWithTag<View>("ime-tool-source")
                assertSame(source.parent, send.parent)
                assertTrue(((source.parent as View).background as android.graphics.drawable.GradientDrawable).cornerRadius >= 20 * density)
                assertTrue(source.height > 0 && source.right <= send.left)
                assertTrue(editor.findViewWithTag<View>("ime-tool-source").height > 0)
                val state=p.presentation();p.detachRenderer()
                val next=panel();a.get().setContentView(next);next.setStudioOwner(model);next.restorePresentation(state);layout(next)
                assertTrue(next.findViewWithTag<View>("ime-${tool}-extension").isShown)
                next.findViewWithTag<Button>("ime-tool-close").performClick();assertEquals(0,extra)
                assertTrue(next.findViewWithTag<View>("ime-key-space").isShown)
            }
        } finally { model.close();a.pause().stop().destroy() }
    }
    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE) fun oneHandGutterIsOpaqueForBothHandsAndFloatingResizeTargetsHaveNoGlyphs() {
        val a=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val p=a.get().getSharedPreferences("openless_ime_ui",0);p.edit().clear().putString("theme_mode","light").commit()
            val surface=View(a.get()).apply { setBackgroundColor(Color.RED); minimumHeight=300 }
            val shell=ImeFlexShell(a.get(),surface);a.get().setContentView(shell)
            val overlay = android.widget.FrameLayout(a.get()).apply { addView(View(context)) }
            shell.attachOverlay(overlay)
            for(form in listOf("Left","Right")) {
                p.edit().putString("ime_keyboard_form",form).commit();layout(shell)
                val body = shell.touchBounds()
                val x = if (form == "Right") 2 else shell.width - 2
                val bitmap = Bitmap.createBitmap(shell.width,shell.height,Bitmap.Config.ARGB_8888)
                shell.draw(Canvas(bitmap))
                assertTrue(body.top > 0)
                assertEquals(Color.TRANSPARENT, bitmap.getPixel(x,body.top-1))
                assertEquals(ImePalette.resolve(false).surface, bitmap.getPixel(x,body.top+1))
            }
            p.edit().putString("ime_keyboard_form","Floating").commit();layout(shell)
            for(corner in listOf("top-left","top-right","bottom-left","bottom-right")) {
                val grip=shell.findViewWithTag<TextView>("ime-resize-$corner")
                assertTrue(grip.text.isEmpty()); assertEquals(0f, grip.alpha, 0f)
                assertTrue(grip.isShown); assertTrue(grip.width > 0 && grip.height > 0)
                assertTrue(grip.contentDescription.contains("调整键盘大小"))
            }
            assertNull(shell.background)
        } finally { a.pause().stop().destroy() }
    }
    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE) fun floatingSurfaceClipsAllFourCornersEqually() {
        val a=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val p=a.get().getSharedPreferences("openless_ime_ui",0)
            p.edit().clear().putString("ime_keyboard_form","Floating").commit()
            val shell=ImeFlexShell(a.get(),View(a.get()).apply {setBackgroundColor(Color.RED);minimumHeight=300})
            a.get().setContentView(shell);layout(shell)
            val b=shell.touchBounds();val bitmap=Bitmap.createBitmap(shell.width,shell.height,Bitmap.Config.ARGB_8888)
            shell.draw(Canvas(bitmap))
            for (x in listOf(b.left, b.right - 1)) {
                assertEquals(0, Color.alpha(bitmap.getPixel(x, shell.controls.rail.top)))
                assertEquals(255, Color.alpha(bitmap.getPixel(x, b.top - 1)))
                assertEquals(Color.RED, bitmap.getPixel(x, b.top))
                assertEquals(0, Color.alpha(bitmap.getPixel(x, b.bottom - 1)))
            }
            assertEquals(Color.RED,bitmap.getPixel(b.centerX(),b.centerY()))
        } finally { a.pause().stop().destroy() }
    }
    @Test fun resizedFloatingKeyboardAddsExtensionWithoutShrinkingKeys() {
        val a=Robolectric.buildActivity(Activity::class.java).setup();val model=model()
        try {
            val prefs=a.get().getSharedPreferences("openless_ime_ui",0)
            prefs.edit().clear().putString("ime_keyboard_form","Floating").putInt("ime_floating_height_dp",300).commit()
            val panel=ImeTypingPanel(a.get(),ImePalette.resolve(false),View(a.get()),{},{},{false},{},onRequestFeature={model})
            panel.useFlexShell();panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
            val shell=ImeFlexShell(a.get(),panel);a.get().setContentView(shell);layout(shell,420,900)
            val initial=shell.touchBounds().height()
            val keyHeight=panel.findViewWithTag<View>("ime-key-space").height
            panel.openTool("translation");layout(shell,420,900)
            assertEquals(initial+panel.toolExtensionHeightPx,shell.touchBounds().height())
            assertEquals(keyHeight,panel.findViewWithTag<View>("ime-key-space").height)
            panel.findViewWithTag<Button>("ime-tool-close").performClick();layout(shell,420,900)
            assertEquals(initial,shell.touchBounds().height());assertEquals(300,prefs.getInt("ime_floating_height_dp",0))
        } finally { model.close();a.pause().stop().destroy() }
    }
    @Test fun chinesePreeditNoLongerCreatesSeparatorTool() {
        val a=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val panel=ImeTypingPanel(a.get(),ImePalette.resolve(false),View(a.get()),{},{},{false},{})
            assertNull(panel.findViewWithTag<View>("ime-preedit-action-2"))
        } finally { a.pause().stop().destroy() }
    }
}
