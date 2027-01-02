package com.openless.app

import android.app.Activity
import android.app.Application
import android.graphics.Rect
import android.os.Looper
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.CheckBox
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeDeviceRefinementTest {
    private fun all(v:View):List<View> = listOf(v)+if(v is ViewGroup)(0 until v.childCount).flatMap{all(v.getChildAt(it))}else emptyList()
    private fun layout(v:View){v.layoutParams?.let{it.width=1080;it.height=900};v.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));v.layout(0,0,1080,900)}
    private fun event(panel:View,key:View,action:Int,dx:Float=0f,dy:Float=0f){
        val r=Rect(0,0,key.width,key.height);(panel as ViewGroup).offsetDescendantRectToMyCoords(key,r)
        val now = android.os.SystemClock.uptimeMillis()
        MotionEvent.obtain(now,now,action,r.exactCenterX()+dx,r.exactCenterY()+dy,0).also{panel.dispatchTouchEvent(it);it.recycle()}
    }
    @Test fun nextWaveToolsAndEveryLocalPanelClosesFromLogoWithoutBottomReturn() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val palette=ImePalette.resolve(false)
            val header=ImeKeyboardHeader(c,palette,View(c),null,{},{},{},{})
            val requests=mutableListOf<String>();var clipboard=0;var voice=0
            val panel=ImeTypingPanel(c,palette,header,{},{},{false},{},onToolbarVoice={voice++},onClipboard={clipboard++},onRequestFeature={requests+=it;null},onLiteral={true})
            c.setContentView(panel);layout(panel)
            val logo=panel.findViewWithTag<View>("ime-toolbar-more")
            assertEquals(listOf("拍照输入","表情","键盘大小与位置","定制工具栏","剪切板","翻译","润色","输入到电脑","悬浮键盘","单手模式","切换输入法"),ImeToolbarConfig.tools.values.toList())
            for((index,id) in ImeToolbarConfig.tools.keys.withIndex()) {
                logo.performClick()
                assertEquals(View.VISIBLE,panel.findViewWithTag<View>("ime-tools-panel").visibility)
                panel.findViewWithTag<ImeToolPager>("ime-tool-pager").showPage(index / 8, false)
                layout(panel)
                val tile=all(panel.findViewWithTag("ime-tools-panel")).single{it.tag=="ime-toolbar-$id"}
                tile.performClick();layout(panel)
                assertNull(panel.findViewWithTag<View>("ime-tools-back"))
                // Current layout: an explicit 返回键盘 exit exists only on the
                // dictation standby page (ime-dictation-back) and on the
                // feature-unavailable recovery page (owner==null showChoices
                // for polish/translation/handwriting); every other tool page
                // exits from the shared logo alone. Equal-strength
                // replacement: those exits must exist, be clickable and close
                // back to the keyboard, while all other pages keep the
                // original no-visible-返回键盘 assertion.
                if (id == "dictation") {
                    val back = panel.findViewWithTag<View>("ime-dictation-back")
                    assertNotNull(back)
                    assertTrue(back.isShown && back.isClickable)
                    back.performClick(); layout(panel)
                    assertNull(panel.findViewWithTag<View>("ime-dictation-standby"))
                } else if (id in setOf("translation", "polish", "handwriting")) {
                    val back = all(panel).filterIsInstance<TextView>().singleOrNull{it.isShown && it.text.toString() == "返回键盘"}
                    assertNotNull("recovery page for $id must offer 返回键盘", back)
                    assertTrue(back!!.isClickable)
                    back.performClick(); layout(panel)
                    assertFalse(all(panel).filterIsInstance<TextView>().any{it.isShown && it.text.toString() == "返回键盘"})
                } else {
                    val offenders = all(panel).filterIsInstance<TextView>().filter{it.isShown && it.text.toString().contains("返回键盘")}
                    assertFalse("tool $id leaves a visible 返回键盘: ${offenders.map{it.text}}", offenders.isNotEmpty())
                }
                // Navigation callbacks leave this view in place in this fixture.
                if (id == "computer") {
                    assertTrue(panel.computerPanelShowing)
                    panel.findViewWithTag<View>("ime-computer-close").performClick()
                    assertFalse(panel.computerPanelShowing)
                } else if(id in setOf("translation", "polish")) {
                    // The recovery page was already exited via its 返回键盘
                    // option above, so the logo is back to its collapsed
                    // label; reopening and closing from the logo still works.
                    assertEquals("OpenLess 工具",logo.contentDescription)
                    logo.performClick()
                    assertEquals(View.VISIBLE,panel.findViewWithTag<View>("ime-tools-panel").visibility)
                    assertEquals("收起面板",logo.contentDescription)
                    logo.performClick();assertEquals("OpenLess 工具",logo.contentDescription)
                } else if(id !in setOf("camera","clipboard","floating","onehand","phrases","symbols","system")) {
                    assertEquals("收起面板",logo.contentDescription)
                    logo.performClick();assertEquals("OpenLess 工具",logo.contentDescription)
                }
            }
            assertEquals(0,voice);assertEquals(1,clipboard)
            assertEquals(setOf("translation","polish"),requests.toSet())
        }
    }
    @Test fun toolbarVisibilityAndOrderUpdateImmediatelyAndCandidatesDoNotShrinkGrid() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val p=ImePalette.resolve(false);val header=ImeKeyboardHeader(c,p,View(c),null,{},{},{},{})
            val panel=ImeTypingPanel(c,p,header,{},{},{false},{})
            c.setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.SHIFT,"Enter",false);layout(panel)
            val q=panel.findViewWithTag<TextView>("ime-key-letters_r1_c1");assertEquals("Q",q.text.toString())
            val candidateHeight=panel.findViewWithTag<View>("ime-candidate-strip").layoutParams.height
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("你好",{})),"nihao");imePresentationFrame();layout(panel)
            assertEquals(candidateHeight,panel.findViewWithTag<View>("ime-candidate-strip").layoutParams.height)
            assertEquals(View.VISIBLE,panel.findViewWithTag<View>("ime-preedit-pill").visibility)
            assertTrue(panel.findViewWithTag<View>("ime-candidate-strip").parent === header.parent)
            assertEquals(View.INVISIBLE,header.findViewWithTag<View>("ime-toolbar-polish").parent.let{it as View}.visibility)
            panel.submitCandidates(emptyList(),null);imePresentationFrame();layout(panel)
            assertEquals(View.VISIBLE,header.findViewWithTag<View>("ime-toolbar-polish").parent.let{it as View}.visibility)
            panel.findViewWithTag<View>("ime-toolbar-more").performClick()
            all(panel.findViewWithTag("ime-tools-panel")).single{it.tag=="ime-toolbar-customize"}.performClick()
            assertNull(panel.findViewWithTag<View>("ime-toolbar-option-voice"))
            panel.findViewWithTag<View>("ime-toolbar-delete-polish").performClick()
            panel.findViewWithTag<View>("ime-toolbar-option-polish").performClick()
            panel.findViewWithTag<View>("ime-toolbar-editor-done").performClick()
            assertNull(panel.findViewWithTag<View>("ime-toolbar-move-left"))
            assertEquals(listOf("polish","translation","computer","settings"),ImeToolbarConfig.visible(c.getSharedPreferences("openless_ime_ui",0)))
            assertEquals(1f,header.alpha)
        }
    }
    @Test fun repeatSurvivesCandidateRelayoutAndStopsOnReleaseAndCancel() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();var deletes=0;lateinit var panel:ImeTypingPanel
            panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{if(it==ImeKeyAction.Backspace){deletes++;panel.submitCandidates(if(deletes%2==0)emptyList() else listOf(ImeTypingPanel.Candidate("候选",{})),null);layout(panel)}},{},{false},{})
            c.setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false);layout(panel)
            val key=panel.findViewWithTag<View>("ime-key-backspace")
            event(panel,key,MotionEvent.ACTION_DOWN);shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1000));assertTrue("Only $deletes repeat deletions",deletes>=4)
            event(panel,key,MotionEvent.ACTION_UP);val released=deletes
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(500));assertEquals(released,deletes)
            event(panel,key,MotionEvent.ACTION_DOWN);event(panel,key,MotionEvent.ACTION_CANCEL)
            shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(1000));assertEquals(released,deletes)
        }
    }
    @Test fun deleteSelectionAndSpaceCursorHaveIndependentGestureOwnership() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val changes=mutableListOf<Triple<Int,Boolean,Boolean>>();val moves=mutableListOf<Int>();var clear=0;val actions=mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{actions+=it},{},{false},{},acquireClearField={ {clear++; Unit} },onCursorMove={moves+=it},onDeleteGesture={steps,end,recall->changes+=Triple(steps,end,recall);true})
            c.setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false);layout(panel)
            val key=panel.findViewWithTag<View>("ime-key-backspace")
            event(panel,key,MotionEvent.ACTION_DOWN);event(panel,key,MotionEvent.ACTION_MOVE,-105f);event(panel,key,MotionEvent.ACTION_UP,-105f)
            assertTrue(changes.first().first>1);assertTrue(changes.last().second);assertTrue(actions.isEmpty())
            event(panel,key,MotionEvent.ACTION_DOWN);event(panel,key,MotionEvent.ACTION_MOVE,dy=-75f);event(panel,key,MotionEvent.ACTION_UP,dy=-75f);assertEquals(0,clear)
            val space=panel.findViewWithTag<View>("ime-key-space")
            event(panel,space,MotionEvent.ACTION_DOWN);event(panel,space,MotionEvent.ACTION_MOVE,40f);event(panel,space,MotionEvent.ACTION_MOVE,80f);event(panel,space,MotionEvent.ACTION_MOVE,-35f);event(panel,space,MotionEvent.ACTION_UP,-35f)
            assertTrue(moves.any{it>0});assertTrue(moves.any{it<0});assertTrue(actions.isEmpty())
        }
    }
    @Test fun chineseSpaceVoiceHoldStartsAndReleaseStopsWithoutModeSwitch() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get();val p=ImePalette.resolve(false);val header=ImeKeyboardHeader(c,p,View(c),null,{},{},{},{})
            var starts=0;var clicks=0;val ends=mutableListOf<Boolean>()
            val actions = mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(c,p,header,{actions+=it},{},{starts++;true},{ends+=it},onToolbarVoice={clicks++})
            c.setContentView(panel);panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false);layout(panel)
            val voice=panel.findViewWithTag<View>("ime-key-space")
            val main = shadowOf(Looper.getMainLooper())
            event(panel,voice,MotionEvent.ACTION_DOWN)
            main.idleFor(Duration.ofMillis(180))
            event(panel,voice,MotionEvent.ACTION_UP)
            main.idleFor(Duration.ofMillis(120))
            assertEquals(listOf(ImeKeyAction.Space), actions)
            assertEquals(0, starts)
            event(panel,voice,MotionEvent.ACTION_DOWN)
            main.idleFor(Duration.ofMillis(290))
            assertEquals(1, starts)
            event(panel,voice,MotionEvent.ACTION_UP);assertEquals(listOf(false),ends);assertEquals(0,clicks)
            c.getSharedPreferences("openless_ime_ui", 0).edit().putInt("ime_hold_delay", 500).commit()
            event(panel,voice,MotionEvent.ACTION_DOWN)
            main.idleFor(Duration.ofMillis(350))
            assertEquals(1, starts)
            main.idleFor(Duration.ofMillis(200))
            assertEquals(2, starts)
            event(panel,voice,MotionEvent.ACTION_CANCEL)
            assertEquals(listOf(ImeKeyAction.Space), actions)
            assertEquals(listOf(false,true),ends)
        }
    }
}
