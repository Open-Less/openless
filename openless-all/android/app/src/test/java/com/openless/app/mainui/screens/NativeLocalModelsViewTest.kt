package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.content.DialogInterface
import android.os.Looper
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.TextView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeCommandQueue
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Before
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.util.ArrayDeque
import java.util.Locale
import java.util.concurrent.Executor

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],manifest=Config.NONE)
class NativeLocalModelsViewTest {
    private lateinit var locale:Locale
    @Before fun setup(){locale=Locale.getDefault();Locale.setDefault(Locale.US)}
    @After fun cleanup(){Locale.setDefault(locale)}
    private class Host:NativeUiGateway {
        val requests=mutableListOf<Pair<String,JSONObject>>()
        val work=ArrayDeque<Runnable>()
        var failLegacy=false
        private fun model(id:String,name:String,sources:List<String>,installed:Boolean=false,size:Long=1024)=JSONObject()
            .put("target",JSONObject().put("runtime","sherpa_onnx").put("modelId",id)).put("displayName",name)
            .put("family","sense_voice").put("installed",installed).put("downloadedBytes",0).put("sizeBytes",size)
            .put("supportedMirrors",JSONArray(sources))
        private val queue=NativeCommandQueue(Executor{work.addLast(it)},Executor{it.run()}){command,raw->
            requests+=command to JSONObject(raw)
            val value:Any=when(command){
                "get_native_local_models"->JSONObject().put("models",JSONArray()
                    .put(model("sense-voice-small-zh","SenseVoice",listOf("huggingface","hf-mirror","modelscope")))
                    .put(model("archive-model","Archive model",listOf("github-release"))))
                    .put("activeModel",JSONObject.NULL).put("fallbackEnabled",false).put("fallbackModel","sense-voice-small-zh")
                    .put("download",JSONObject.NULL)
                "start_native_model_download"->JSONObject.NULL
                "list_local_models"->{check(!failLegacy);JSONArray().put(model("legacy-a","Legacy installed",emptyList(),true,1024))
                    .put(model("legacy-b","Legacy missing",emptyList(),false,1048576))}
                else->error("Unexpected command: $command")
            }
            JSONObject().put("value",value).toString()
        }
        override fun openScope()=queue.openScope()
        override fun initialize(context:Context,scope:NativeCommandQueue.Scope,onResult:(Result<JSONObject>)->Unit):NativeCommandQueue.Call=error("not used")
        override fun <T> invoke(scope:NativeCommandQueue.Scope,command:String,args:JSONObject,decode:(Any)->T,onResult:(Result<T>)->Unit)=
            queue.submitDecoded(scope,command,args.toString(),{decode(JSONObject(it).get("value"))},onResult)
        fun pump(){repeat(8){while(work.isNotEmpty())work.removeFirst().run();shadowOf(Looper.getMainLooper()).idle()}}
    }
    private fun all(v:View):List<View> = listOf(v)+if(v is ViewGroup)(0 until v.childCount).flatMap{all(v.getChildAt(it))}else emptyList()
    private fun texts(v:View)=all(v).filterIsInstance<TextView>().map{it.text.toString()}
    private fun button(v:View,label:String)=all(v).filterIsInstance<Button>().single{it.text==label}
    @Test fun downloadSourcesBelongToTheirModelAndUnsupportedGithubIsNeverOfferedForRepositoryModels(){
        Robolectric.buildActivity(Activity::class.java).setup().visible().use{owner->
            val activity=owner.get();val host=Host()
            val view=NativeLocalModelsView(activity,host,NativeMainCapabilities(setOf("get_native_local_models","start_native_model_download"),false,false,false),MainUiTheme.light())
            activity.setContentView(view);host.pump()
            fun card(name:String)=all(view).filterIsInstance<TextView>().single{it.text==name}.parent as View
            fun pick(name:String,index:Int):List<String>{
                all(card(name)).filterIsInstance<NativeOptionPicker>().single().performClick()
                val dialog=ShadowDialog.getLatestDialog() as NativeSheetDialog
                shadowOf(Looper.getMainLooper()).idle()
                val options=(0 until dialog.listView.adapter.count).map{dialog.listView.adapter.getItem(it).toString()}
                dialog.listView.performItemClick(dialog.listView.getChildAt(index),index,index.toLong())
                dialog.getButton(DialogInterface.BUTTON_POSITIVE).performClick()
                return options
            }
            val repository=pick("SenseVoice",2)
            assertEquals(listOf("Recommended source","Hugging Face","HF Mirror","ModelScope"),repository)
            val archive=pick("Archive model",1)
            assertEquals(listOf("Recommended source","GitHub Releases"),archive)
            button(card("SenseVoice"),"Download").performClick();host.pump()
            button(card("Archive model"),"Download").performClick();host.pump()
            val downloads=host.requests.filter{it.first=="start_native_model_download"}.map{it.second}
            assertEquals(listOf("sense-voice-small-zh","archive-model"),downloads.map{it.getString("modelId")})
            assertEquals(listOf("hf-mirror","github-release"),downloads.map{it.getString("mirror")})
            view.close()
        }
    }
    @Test fun legacyOnlyRouteShowsRealReadOnlyCatalogCorrectSizesAndRetryWithoutManagementCommands(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val host=Host().apply{failLegacy=true}
            val view=NativeLocalModelsView(owner.get(),host,NativeMainCapabilities(setOf("list_local_models"),false,false,false),MainUiTheme.light())
            host.pump();assertTrue(texts(view).any{it.contains("Could not read model catalog")})
            host.failLegacy=false;button(view,"Refresh status").performClick();host.pump()
            assertTrue(texts(view).contains("Legacy installed"));assertTrue(texts(view).contains("Legacy missing"))
            assertTrue(texts(view).any{it.contains("1.0 KiB")});assertTrue(texts(view).any{it.contains("1.0 MiB")})
            assertTrue(texts(view).any{it.contains("read-only catalog")})
            assertFalse(texts(view).any{it.contains("Could not read model catalog")})
            assertTrue(all(view).filterIsInstance<MainSettingsRow>().none{it.isClickable})
            assertTrue(all(view).filterIsInstance<NativeOptionPicker>().isEmpty())
            assertEquals(listOf("Refresh status"),all(view).filterIsInstance<Button>().map{it.text.toString()})
            assertTrue(host.requests.all{it.first=="list_local_models"})
            view.close()
        }
    }
    @Test fun nativeReadOnlyCapabilitiesDisableDownloadActionsWithoutPretendOperations(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val host=Host()
            val view=NativeLocalModelsView(owner.get(),host,NativeMainCapabilities(setOf("get_native_local_models"),false,false,false),MainUiTheme.light())
            owner.get().setContentView(view);host.pump()
            val downloads=all(view).filterIsInstance<Button>().filter{it.text=="Download"}
            assertEquals(2,downloads.size)
            assertTrue(downloads.none{it.isEnabled})
            assertTrue(all(view).filterIsInstance<NativeOptionPicker>().none{it.isEnabled})
            downloads.forEach{it.performClick()};host.pump()
            assertTrue(host.requests.all{it.first=="get_native_local_models"})
            view.close()
        }
    }
    @Test fun closingLegacyPageCancelsItsQueuedRead(){
        Robolectric.buildActivity(Activity::class.java).setup().use{owner->
            val host=Host();val view=NativeLocalModelsView(owner.get(),host,NativeMainCapabilities(setOf("list_local_models"),false,false,false),MainUiTheme.light())
            val before=texts(view);view.close();host.pump()
            assertTrue(host.requests.isEmpty());assertEquals(before,texts(view))
        }
    }
}
