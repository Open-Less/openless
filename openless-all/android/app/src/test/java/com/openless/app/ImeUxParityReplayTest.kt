package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Rect
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeUxParityReplayTest {
    private fun descendants(view:View):List<View> = listOf(view)+if(view is ViewGroup)(0 until view.childCount).flatMap{descendants(view.getChildAt(it))}else emptyList()
    @Test fun popupAndSwipePreferencesReallyChangeNativeTouchBehavior() {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val prefs=activity.get().getSharedPreferences("openless_ime_ui",0)
            val actions=mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(activity.get(),ImePalette.resolve(false),View(activity.get()),onAction={actions.add(it)},onFeedback={},onVoiceStart={false},onVoiceEnd={})
            activity.get().setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));panel.layout(0,0,1080,900)
            val key=panel.findViewWithTag<View>("ime-key-letters_r1_c1");val rect=Rect(0,0,key.width,key.height);panel.offsetDescendantRectToMyCoords(key,rect)
            var clock=10L
            fun touch(action:Int,dy:Float=0f) {clock+=10;val event=MotionEvent.obtain(10,clock,action,rect.exactCenterX(),rect.exactCenterY()+dy,0);panel.dispatchTouchEvent(event);event.recycle()}
            prefs.edit().putBoolean("ime_key_popup",true).putBoolean("ime_swipe_symbols",true).commit()
            touch(MotionEvent.ACTION_DOWN);assertEquals(View.VISIBLE,panel.findViewWithTag<View>("ime-key-popup").visibility)
            touch(MotionEvent.ACTION_MOVE,-65f);touch(MotionEvent.ACTION_UP,-65f);assertEquals(ImeKeyAction.Text("1"),actions.last())
            prefs.edit().putBoolean("ime_key_popup",false).putBoolean("ime_swipe_symbols",false).commit()
            touch(MotionEvent.ACTION_DOWN);assertNotEquals(View.VISIBLE,panel.findViewWithTag<View>("ime-key-popup").visibility)
            touch(MotionEvent.ACTION_UP);assertEquals(ImeKeyAction.Text("q"),actions.last())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun minimumSwipeDelayIsWiredAndDoesNotChangeDefaultTap() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val context = owner.get()
            context.getSharedPreferences("openless_ime_ui", 0).edit().putInt("ime_swipe_delay", 100).apply()
            val actions = mutableListOf<ImeKeyAction>()
            val panel = ImeTypingPanel(context, ImePalette.resolve(false), View(context), onAction = { actions += it }, onFeedback = {}, onVoiceStart = { false }, onVoiceEnd = {})
            context.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS, ImeTypingLanguage.ENGLISH, ImeLetterCase.LOWER, "Enter", false)
            panel.measure(View.MeasureSpec.makeMeasureSpec(1080, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(900, View.MeasureSpec.EXACTLY)); panel.layout(0, 0, 1080, 900)
            val key = panel.findViewWithTag<View>("ime-key-letters_r1_c1")
            val rect = Rect(0, 0, key.width, key.height); panel.offsetDescendantRectToMyCoords(key, rect)
            fun event(action: Int, elapsed: Long, dy: Float = 0f) {
                MotionEvent.obtain(1000, 1000 + elapsed, action, rect.exactCenterX(), rect.exactCenterY() + dy, 0).also { panel.dispatchTouchEvent(it); it.recycle() }
            }
            event(MotionEvent.ACTION_DOWN, 0)
            event(MotionEvent.ACTION_MOVE, 30, -65f)
            assertNull(org.robolectric.util.ReflectionHelpers.getField<String?>(key, "activeOverride"))
            event(MotionEvent.ACTION_MOVE, 120, -65f)
            assertEquals("1", org.robolectric.util.ReflectionHelpers.getField<String?>(key, "activeOverride"))
            event(MotionEvent.ACTION_UP, 130, -65f)
            assertEquals(ImeKeyAction.Text("1"), actions.last())
        }
    }
    @Test fun candidateFontUpdatesOnReusedNativeTextView() {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val context=activity.get();val strip=ImeCandidateStrip(context,ImePalette.resolve(false),false)
            context.setContentView(strip);val prefs=context.getSharedPreferences("openless_ime_ui",0)
            prefs.edit().putInt("ime_candidate_size",0).commit();strip.submit(listOf(ImeCandidateStrip.Item("你好",{})))
            val old=strip.findViewWithTag<TextView>("ime-cand-0");val small=old.textSize
            prefs.edit().putInt("ime_candidate_size",2).commit();strip.submit(listOf(ImeCandidateStrip.Item("你好",{})))
            assertSame(old,strip.findViewWithTag<TextView>("ime-cand-0"));assertTrue(old.textSize>small)
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun systemPickerEntryNeverCallsInternalLanguageActionAndKaomojiHasRealCategories() {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var picker=0;val actions=mutableListOf<ImeKeyAction>();val inserted=mutableListOf<String>()
            val panel=ImeTypingPanel(activity.get(),ImePalette.resolve(false),View(activity.get()),onAction={actions.add(it)},onFeedback={},onVoiceStart={false},onVoiceEnd={},onSystemInputMethod={picker++},onLiteral={inserted.add(it)})
            activity.get().setContentView(panel)
            panel.findViewWithTag<View>("ime-toolbar-system").performClick()
            assertEquals(1,picker);assertTrue(actions.isEmpty())
            panel.findViewWithTag<View>("ime-toolbar-kaomoji").performClick()
            assertNotNull(panel.findViewWithTag<View>("ime-kaomoji-panel"))
            descendants(panel).filterIsInstance<TextView>().first{it.text=="(＾▽＾)"}.performClick()
            assertEquals(listOf("(＾▽＾)"),inserted)
            descendants(panel).filterIsInstance<TextView>().first{it.text=="最近"}.performClick()
            assertTrue(descendants(panel).filterIsInstance<TextView>().any{it.text=="(＾▽＾)"})
            descendants(panel).filterIsInstance<TextView>().first{it.text=="惊讶"}.performClick()
            assertTrue(descendants(panel).filterIsInstance<TextView>().any{it.text=="Σ(°ロ°)"})
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun preeditIsEditableAndPositionPreferenceMovesItOutOfHeader() {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var cursor=-1;val context=activity.get()
            val panel=ImeTypingPanel(context,ImePalette.resolve(false),View(context),onAction={},onFeedback={},onVoiceStart={false},onVoiceEnd={},onPreeditCursor={cursor=it;true})
            context.setContentView(panel);panel.submitCandidates(emptyList(),"nihao",null);panel.setDraftCursor(2)
            val preedit=panel.findViewWithTag<TextView>("ime-cand-preedit");assertEquals("ni│hao",preedit.text.toString());preedit.performClick();assertEquals(3,cursor)
            context.getSharedPreferences("openless_ime_ui",0).edit().putBoolean("ime_preedit_candidates",true).commit();panel.submitCandidates(emptyList(),"nihao",null)
            assertEquals(View.GONE,(preedit.parent.parent as View).visibility)
            assertTrue(descendants(panel).filterIsInstance<TextView>().any{it!==preedit&&it.text=="ni│hao"})
        }finally{activity.pause().stop().destroy()}
    }
}
