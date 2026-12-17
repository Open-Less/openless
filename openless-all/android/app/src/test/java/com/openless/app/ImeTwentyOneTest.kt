package com.openless.app

import android.app.Activity
import android.app.Application
import android.content.pm.ProviderInfo
import android.graphics.Bitmap
import android.os.Bundle
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputContentInfo
import androidx.core.content.FileProvider
import androidx.core.view.inputmethod.EditorInfoCompat
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream
import java.io.File

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29],application=Application::class)
class ImeTwentyOneTest {
    @Test fun formsRelayoutCancelPointersKeepActionsAndMakeSplitGapNonTouchable(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val c=activity.get();val actions=mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{actions.add(it)},{},{false},{})
            c.setContentView(panel)
            panel.renderKeyboard(ImeKeyboardLayer.LETTERS,ImeTypingLanguage.ENGLISH,ImeLetterCase.LOWER,"Enter",false)
            fun layout(){panel.measure(View.MeasureSpec.makeMeasureSpec(1080,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.EXACTLY));panel.layout(0,0,1080,900)}
            layout()
            val key=panel.findViewWithTag<View>("ime-key-letters_r1_c1")
            val grid=key.parent as android.view.ViewGroup
            fun touch(action:Int,x:Float,y:Float){val e=MotionEvent.obtain(10,20,action,x,y,0);grid.dispatchTouchEvent(e);e.recycle()}
            touch(MotionEvent.ACTION_DOWN,key.left+key.width/2f,key.top+key.height/2f)
            panel.setKeyboardForm(ImeKeyboardForm.Left);layout()
            touch(MotionEvent.ACTION_UP,key.left+key.width/2f,key.top+key.height/2f)
            assertTrue(actions.isEmpty());assertEquals(0,panel.paddingLeft);assertTrue(panel.paddingRight>0)
            panel.setKeyboardForm(ImeKeyboardForm.Right);layout();assertTrue(panel.paddingLeft>0);assertEquals(0,panel.paddingRight)
            panel.setKeyboardForm(ImeKeyboardForm.Floating);layout();assertTrue(panel.isFloatingForm);assertTrue(panel.paddingLeft>0&&panel.paddingRight>0)
            panel.clearExperiment(preservePresentation=true);panel.renderVoice("语音悬浮",true,false);layout();assertTrue(panel.isFloatingForm)
            panel.renderVoice("",false,false);layout()
            panel.setKeyboardForm(ImeKeyboardForm.Split);layout();assertEquals(0,panel.paddingLeft)
            val firstRow=(0 until grid.childCount).map{grid.getChildAt(it)}.filter{it.top==grid.getChildAt(0).top}.sortedBy{it.left}
            val mid=firstRow.size/2;val left=firstRow[mid-1];val right=firstRow[mid]
            assertTrue(right.left-left.right>1080/8)
            touch(MotionEvent.ACTION_DOWN,(left.right+right.left)/2f,left.top+left.height/2f)
            touch(MotionEvent.ACTION_UP,(left.right+right.left)/2f,left.top+left.height/2f)
            assertTrue(actions.isEmpty())
            for(font in ImeLocalFont.entries){panel.setLocalFont(font);layout();panel.findViewWithTag<View>("ime-key-letters_r1_c1").performClick()}
            assertEquals(ImeLocalFont.entries.size,actions.size)
            assertTrue(actions.all{it is ImeKeyAction.Text && it.value=="q"})
            panel.clearExperiment();layout();assertFalse(panel.isFloatingForm);assertEquals(0,panel.paddingLeft+panel.paddingRight)
        } finally {activity.pause().stop().destroy()}
    }
    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun localTemplateIsBoundedAndDeterministicAndMimeNegotiationIsExact(){
        fun png(bitmap:Bitmap)=ByteArrayOutputStream().also{bitmap.compress(Bitmap.CompressFormat.PNG,100,it)}.toByteArray()
        val a=ImeTextCard.render("你好，世界！\nLocal text 👨‍👩‍👧‍👦");val b=ImeTextCard.render("你好，世界！\nLocal text 👨‍👩‍👧‍👦")
        assertEquals(1080,a.width);assertArrayEquals(png(a),png(b));val different=ImeTextCard.render("不同的文字");assertFalse(png(a).contentEquals(png(different)));different.recycle();a.recycle();b.recycle()
        assertTrue(runCatching{ImeTextCard.render("x".repeat(1025))}.isFailure)
        assertTrue(runCatching{ImeTextCard.render("\n".repeat(1000))}.isFailure)
        val info=EditorInfo();assertFalse(ImeTextCard.accepts(info))
        for(mime in listOf("image/png","image/*","*/*")){EditorInfoCompat.setContentMimeTypes(info,arrayOf(mime));assertTrue(ImeTextCard.accepts(info))}
        EditorInfoCompat.setContentMimeTypes(info,arrayOf("image/jpeg","text/plain"));assertFalse(ImeTextCard.accepts(info))
    }
    @Test fun actualFileProviderCommitContentCarriesPngMimeAndReadGrantAndDoesNotCommitText(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val c=activity.get();val authority="${c.packageName}.fileprovider"
            val info=ProviderInfo().apply{this.authority=authority;exported=false;grantUriPermissions=true;metaData=Bundle().apply{putInt("android.support.FILE_PROVIDER_PATHS",R.xml.openless_file_paths)}}
            val provider=FileProvider();provider.attachInfo(c,info)
            org.robolectric.shadows.ShadowContentResolver.registerProviderInternal(authority,provider)
            val file=File(c.cacheDir,"ime-cards/test.png").apply{parentFile!!.mkdirs();writeBytes(byteArrayOf(1,2,3))}
            var commits=0
            val connection=object:BaseInputConnection(View(c),true){
                override fun commitContent(content:InputContentInfo,flags:Int,opts:Bundle?):Boolean {
                    commits++;assertEquals("content",content.contentUri.scheme);assertEquals(authority,content.contentUri.authority)
                    assertTrue(content.description.hasMimeType("image/png"));assertEquals(1,flags);assertNull(opts)
                    assertArrayEquals(file.readBytes(),c.contentResolver.openInputStream(content.contentUri)!!.use{it.readBytes()});return false
                }
                override fun commitText(text:CharSequence?,newCursorPosition:Int):Boolean=error("image must never use text fallback")
            }
            val editor=EditorInfo();EditorInfoCompat.setContentMimeTypes(editor,arrayOf("image/png"))
            assertFalse(ImeTextCard.insert(c,connection,editor,file));assertEquals(1,commits)
            EditorInfoCompat.setContentMimeTypes(editor,arrayOf("text/plain"));assertTrue(runCatching{ImeTextCard.insert(c,connection,editor,file)}.isFailure);assertEquals(1,commits)
        } finally {activity.pause().stop().destroy()}
    }
}
