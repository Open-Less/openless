package com.openless.app

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration
import java.util.concurrent.CompletableFuture

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeBatchOneLifecycleTest {
    private fun layout(v:View) {
        v.layoutParams?.let{it.width=1080;it.height=900}
        v.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY))
        v.layout(0,0,1080,900)
    }
    private fun touch(v:View,action:Int) {
        val grid=if(v.tag=="ime-key-backspace")v.parent as View else null
        val target=grid ?: v
        MotionEvent.obtain(0,0,action,if(grid!=null)v.left+v.width/2f else 10f,if(grid!=null)v.top+v.height/2f else 10f,0).also{target.dispatchTouchEvent(it);it.recycle()}
    }
    private fun tick(ms:Long=1000) {shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ms))}
    @Test fun realHeaderSessionCancelRevokesPendingAndActiveVoiceAndLateRelease() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();var starts=0;var clicks=0;val ends=mutableListOf<Boolean>()
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{},{clicks++})
            c.setContentView(header);layout(header)
            header.bindVoiceHold({starts++;true},{ends+=it})
            val key=header.findViewWithTag<View>("ime-toolbar-voice")
            touch(key,MotionEvent.ACTION_DOWN);header.cancelInteractions();tick();touch(key,MotionEvent.ACTION_UP)
            assertEquals(0,starts);assertEquals(0,clicks)
            touch(key,MotionEvent.ACTION_DOWN);tick();assertEquals(1,starts)
            header.cancelInteractions();touch(key,MotionEvent.ACTION_UP);tick()
            assertEquals(listOf(true),ends);assertEquals(0,clicks)
            touch(key,MotionEvent.ACTION_DOWN);header.refreshToolbar();tick();assertEquals(1,starts)
        }
    }
    @Test fun realHeaderMultiPointerInterruptCannotStartOrCommitVoice() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();var starts=0;val ends=mutableListOf<Boolean>()
            val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            c.setContentView(header);layout(header);header.bindVoiceHold({starts++;true},{ends+=it})
            val key=header.findViewWithTag<View>("ime-toolbar-voice")
            touch(key,MotionEvent.ACTION_DOWN);touch(key,MotionEvent.ACTION_POINTER_DOWN);tick();touch(key,MotionEvent.ACTION_UP)
            assertEquals(0,starts)
            touch(key,MotionEvent.ACTION_DOWN);tick();touch(key,MotionEvent.ACTION_POINTER_DOWN);touch(key,MotionEvent.ACTION_UP)
            assertEquals(listOf(true),ends)
        }
    }
    @Test fun closeAndWindowHideStopBothDeleteLayoutsEvenWhileAttached() {
        for(t9 in listOf(false,true)) Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();var deletes=0
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{if(it==ImeKeyAction.Backspace)deletes++},{},{false},{})
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
            if(t9)panel.setExperimentalT9(true,emptyList())
            layout(panel)
            val key=panel.findViewWithTag<View>(if(t9)"ime-t9-delete" else "ime-key-backspace")
            touch(key,MotionEvent.ACTION_DOWN);tick();assertTrue("repeat t9=$t9 shown=${key.isShown} size=${key.width}x${key.height}",deletes>0)
            panel.closeTransientUi();val stopped=deletes;tick();touch(key,MotionEvent.ACTION_UP);assertEquals(stopped,deletes)
            touch(key,MotionEvent.ACTION_DOWN);tick();val beforeHide=deletes
            val service=Robolectric.buildService(OpenLessImeService::class.java).get()
            OpenLessImeService::class.java.getDeclaredField("typingPanel").apply{isAccessible=true}.set(service,panel)
            OpenLessImeService::class.java.getDeclaredMethod("hideKeyboardPanel").apply{isAccessible=true}.invoke(service)
            tick();touch(key,MotionEvent.ACTION_UP);assertEquals(beforeHide,deletes)
            touch(key,MotionEvent.ACTION_DOWN);tick();val beforeWindowHide=deletes
            panel.dispatchWindowVisibilityChanged(View.GONE);tick();touch(key,MotionEvent.ACTION_UP)
            assertEquals(beforeWindowHide,deletes)
        }
    }
    @Test fun realPanelLogoCloseExitsTranslationAndDoesNotWriteEnginePreferences() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val prefs=c.getSharedPreferences("openless_ime_ui",0);prefs.edit().clear().commit()
            val before=prefs.all.toMap()
            val model=ImeLiveSession({_,_,_->"{\"ok\":true,\"response\":\"{\\\"events\\\":[]}\"}"},object:ImeLivePort {
                override fun capture()=CompletableFuture.completedFuture<ImeLiveSnapshot?>(null)
                override fun execute(grant:org.json.JSONObject,claim:(ImeLiveSnapshot)->Boolean)=CompletableFuture.completedFuture(ImeLiveReceipt("not_applied",null,""))
                override fun legacyBackspace()=CompletableFuture.completedFuture(Unit)
            },object:ImeLiveDecoder {override fun decode(raw:String)=CompletableFuture.completedFuture(emptyList<String>())},{_,_,_->},{},proConfig="{\"translation\":true}")
            try {
                val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
                var exits=0
                val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{},onRequestFeature={model},onExitFeature={exits++;model.leaveTool(false)})
                c.setContentView(panel);layout(panel)
                header.findViewWithTag<View>("ime-toolbar-translation").performClick()
                assertTrue(model.translationEnabled)
                header.findViewWithTag<View>("ime-toolbar-more").performClick()
                assertEquals(1,exits);assertFalse(model.translationEnabled)
                assertEquals(before,prefs.all)
            } finally { model.close() }
        }
    }
    @Test fun inputErrorRemainsVisibleWithNoCandidatesAndWithAToolPanel() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val header=ImeKeyboardHeader(c,ImePalette.resolve(false),View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),header,{},{},{false},{})
            c.setContentView(panel);layout(panel)
            header.findViewWithTag<View>("ime-toolbar-more").performClick()
            panel.submitCandidates(emptyList(),null,"结果未知，请重新聚焦；不会自动重试");imePresentationFrame()
            assertTrue(panel.findViewWithTag<View>("ime-input-status").isShown)
        }
    }
}
