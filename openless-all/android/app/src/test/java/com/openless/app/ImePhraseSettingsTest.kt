package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
class ImePhraseSettingsTest {
    @Test fun wubiSelectorsPersistOnlyExperimentalSchemeAndKeepDefaultGateOff(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup().get()
        val prefs=activity.getSharedPreferences("wubi-selector-test",0)
        prefs.edit().clear().putString("rime_schema","legacy-private").commit()
        val content=LinearLayout(activity)
        ImeProSettings.add(activity,content,prefs)
        val spinner=views(content).filterIsInstance<android.widget.Spinner>().single()
        for((position,scheme) in listOf(5 to "wubi86",6 to "wubi98",7 to "abc",8 to "pyjj",9 to "ziguang",0 to "full")){
            spinner.setSelection(position)
            spinner.onItemSelectedListener!!.onItemSelected(spinner,null,position,position.toLong())
            assertEquals(scheme,JSONObject(prefs.getString("ime_actor_pro","{}")!!).getString("scheme"))
            assertFalse(prefs.getBoolean("ime_actor_enabled",false))
            assertEquals("legacy-private",prefs.getString("rime_schema",null))
        }
    }
    private fun views(root:View):List<View> = listOf(root)+(if(root is ViewGroup)(0 until root.childCount).flatMap{views(root.getChildAt(it))}else emptyList())
    @Test fun nativeManagerPreservesMetadataAcrossSearchEditPinAndDelete(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup().get()
        val content=LinearLayout(activity).apply{orientation=LinearLayout.VERTICAL}
        val config=JSONObject("""{"snippets":[{"trigger":"addr","template":"旧正文","category":"地址","pinned":true}]}""")
        var saves=0
        ImePhraseSettings.add(activity,content,config){saves++}
        fun button(text:String)=views(content).filterIsInstance<Button>().first{it.text.toString()==text}
        fun field(hint:String)=views(content).filterIsInstance<EditText>().first{it.hint.toString().startsWith(hint)}
        button("编辑").performClick()
        assertEquals("地址",field("分类").text.toString())
        assertTrue(views(content).filterIsInstance<CheckBox>().single().isChecked)
        field("正文").setText("新正文 {date}")
        button("保存常用语").performClick()
        var row=config.getJSONArray("snippets").getJSONObject(0)
        assertEquals("新正文 {date}",row.getString("template"));assertEquals("地址",row.getString("category"));assertTrue(row.getBoolean("pinned"))
        field("搜索").setText("不存在")
        assertFalse(views(content).filterIsInstance<Button>().any{it.text.toString()=="编辑"})
        field("搜索").setText("地址")
        button("取消置顶").performClick();row=config.getJSONArray("snippets").getJSONObject(0);assertFalse(row.getBoolean("pinned"))
        button("删除").performClick();assertEquals(0,config.getJSONArray("snippets").length());assertEquals(3,saves)
        // A form save never silently replaces another phrase with the same trigger.
        field("搜索").setText("");field("缩写").setText("new");field("正文").setText("新常用语");button("保存常用语").performClick()
        field("缩写").setText("new");field("正文").setText("冲突正文");button("保存常用语").performClick()
        assertEquals(4,saves);assertEquals("新常用语",config.getJSONArray("snippets").getJSONObject(0).getString("template"))
    }
    @Test fun rejectedPersistenceRollsBackPhraseModelAndDoesNotReportSuccess(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup().get()
        val content=LinearLayout(activity)
        val config=JSONObject("""{"snippets":[{"trigger":"a","template":"original"}]}""")
        ImePhraseSettings.add(activity,content,config,saveAccepted={false}){fail("Rejected commit must not invoke legacy save")}
        fun button(label:String)=views(content).filterIsInstance<Button>().first{it.text.toString()==label}
        button("编辑").performClick()
        views(content).filterIsInstance<EditText>().first{it.hint.toString().startsWith("正文")}.setText("changed")
        button("保存常用语").performClick()
        assertEquals("original",config.getJSONArray("snippets").getJSONObject(0).getString("template"))
        assertFalse(org.robolectric.shadows.ShadowToast.getTextOfLatestToast().toString().startsWith("已保存"))
        button("删除").performClick()
        assertEquals(1,config.getJSONArray("snippets").length())
        assertTrue(views(content).filterIsInstance<Button>().any{it.text.toString()=="编辑"})
    }
    @Test fun localCatalogValidatesLegacyAndMetadataWithUnicodeScalarLimits(){
        val old=ImePhraseCatalog.read(JSONArray("""[{"trigger":"a","template":"旧格式"}]"""))[0]
        assertEquals("",old.category);assertFalse(old.pinned)
        assertTrue(ImePhraseCatalog.valid(old.copy(category="😀".repeat(32))))
        assertFalse(ImePhraseCatalog.valid(old.copy(category="😀".repeat(33))))
        assertFalse(ImePhraseCatalog.valid(old.copy(category="分类\n")))
        for(body in listOf("","{other}","\u0000","x".repeat(513)))assertFalse(ImePhraseCatalog.valid(old.copy(template=body)))
        for(json in listOf("""[{"trigger":"a","template":"x","pinned":"true"}]""","""[{"trigger":"a","template":"x","category":3}]""","""[{"trigger":"a","template":"x"},{"trigger":"a","template":"y"}]""")){
            assertTrue(runCatching{ImePhraseCatalog.read(JSONArray(json))}.isFailure)
        }
        val rows=listOf(old.copy(trigger="b",category="地址"),old.copy(template="HELLO",pinned=true))
        assertEquals("a",ImePhraseCatalog.filter(rows,"hello").single().trigger)
        assertEquals("a",ImePhraseCatalog.filter(rows,"").first().trigger)
        assertEquals("b",ImePhraseCatalog.filter(rows,"","地址").single().trigger)
        assertEquals(rows,ImePhraseCatalog.read(ImePhraseCatalog.array(rows)))
    }
}
