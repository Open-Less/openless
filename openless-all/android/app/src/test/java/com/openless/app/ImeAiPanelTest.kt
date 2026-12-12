package com.openless.app

import android.app.Activity
import android.app.Application
import android.app.AlertDialog
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.Switch
import android.widget.TextView
import java.util.concurrent.CompletableFuture
import java.util.concurrent.atomic.AtomicInteger
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class,manifest=Config.NONE)
class ImeAiPanelTest {
    private fun views(v:View):List<View> = listOf(v)+(if(v is ViewGroup)(0 until v.childCount).flatMap{views(v.getChildAt(it))}else emptyList())
    @Test fun nativeAiPreviewIsScrollableFullTextAndWriteButtonsNeedSeparateAuthority(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        val writes=AtomicInteger(0)
        val snapshot=ImeLiveSnapshot(JSONObject("""{"editor":"1","document_revision":"1","selection":{"start":0,"end":0},"field":"normal","verified":true,"composing_region":false,"document":""}"""),"","")
        val port=object:ImeLivePort{
            override fun capture()=CompletableFuture.completedFuture<ImeLiveSnapshot?>(snapshot)
            override fun execute(grant:JSONObject,claim:(ImeLiveSnapshot)->Boolean):CompletableFuture<ImeLiveReceipt>{writes.incrementAndGet();return CompletableFuture.completedFuture(ImeLiveReceipt("not_applied",snapshot,""))}
            override fun legacyBackspace()=CompletableFuture.completedFuture(Unit)
        }
        val model=ImeLiveSession({_,_,_->"{\"ok\":true,\"response\":\"{\\\"events\\\":[]}\"}"},port,object:ImeLiveDecoder{override fun decode(raw:String)=CompletableFuture.completedFuture(emptyList<String>())},{_,_,_->},{},proConfig="{\"ai_panel\":true}")
        try{
            var extension=0
            val panel=ImeTypingPanel(activity.get(),ImePalette.resolve(false),View(activity.get()),{},{},{false},{},onExtensionHeightChanged={extension=it})
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
            activity.get().setContentView(panel);panel.setStudioOwner(model)
            fun button(text:String)=views(panel).filterIsInstance<Button>().single{it.text.toString()==text}
            assertFalse(button("插入").isEnabled);assertFalse(button("替换选区").isEnabled)
            button("润色预览").performClick()
            panel.measure(View.MeasureSpec.makeMeasureSpec(400,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(360,View.MeasureSpec.EXACTLY));panel.layout(0,0,400,360)
            assertTrue(button("Ask").isShown)
            assertTrue(extension>0)
            val key=panel.findViewWithTag<View>("ime-key-space")
            assertTrue(key.isShown)
            assertEquals(View.IMPORTANT_FOR_ACCESSIBILITY_AUTO,(key.parent as View).importantForAccessibility)
            val aiBounds=android.graphics.Rect(0,0,button("Ask").width,button("Ask").height)
            val keyBounds=android.graphics.Rect(0,0,key.width,key.height)
            panel.offsetDescendantRectToMyCoords(button("Ask"),aiBounds);panel.offsetDescendantRectToMyCoords(key,keyBounds)
            assertTrue(aiBounds.bottom<=keyBounds.top)
            button("Ask").performClick();val consent=ShadowAlertDialog.getLatestAlertDialog();assertNotNull(consent);consent.getButton(AlertDialog.BUTTON_NEGATIVE).performClick();assertEquals(0,writes.get())
            val full="结果".repeat(512)
            panel.renderStudio(ImeStudioState("","zh","en",null,"",emptyList(),aiSource="草稿",aiPreview=full,aiSelection=false))
            val preview=views(panel).filterIsInstance<TextView>().single{it.text.toString().contains(full)}
            assertEquals(Int.MAX_VALUE,preview.maxLines);assertTrue(preview.parent is android.widget.ScrollView)
            assertTrue((preview.parent as View).height>0)
            assertEquals(360,panel.height)
            assertTrue(button("插入").isEnabled);assertFalse(button("替换选区").isEnabled)
            panel.renderStudio(ImeStudioState("","zh","en",null,"",emptyList(),aiPreview="结果",aiSelection=true))
            assertTrue(button("替换选区").isEnabled);assertEquals(0,writes.get())
            panel.clearExperiment();panel.setStudioOwner(model) // Rebinding must detach/reuse preview safely.
        }finally{model.close();activity.pause().stop().destroy()}
    }
    @Test fun newSwitchesAreExplicitDefaultOffAndDoNotChangeLegacySettings(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val prefs=activity.get().getSharedPreferences("ime20b",0);prefs.edit().clear().commit()
            val content=LinearLayout(activity.get());ImeProSettings.add(activity.get(),content,prefs)
            val switches=views(content).filterIsInstance<Switch>()
            val ai=switches.single{it.text.startsWith("实验统一 AI")};val auto=switches.single{it.text.startsWith("自动推荐本机")}
            assertFalse(ai.isChecked);assertFalse(auto.isChecked);ai.isChecked=true;auto.isChecked=true
            val config=JSONObject(prefs.getString("ime_actor_pro","{}")!!);assertTrue(config.getBoolean("ai_panel"));assertTrue(config.getBoolean("clipboard_auto"));assertFalse(prefs.getBoolean("ime_actor_enabled",false))
        }finally{activity.pause().stop().destroy()}
    }
}
