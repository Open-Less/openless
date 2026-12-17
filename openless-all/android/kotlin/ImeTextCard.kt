package com.openless.app

import android.app.AlertDialog
import android.content.ClipData
import android.content.ClipDescription
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.os.Build
import android.provider.MediaStore
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.view.View
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputContentInfo
import android.widget.ImageView
import android.widget.Toast
import androidx.core.content.FileProvider
import androidx.core.view.inputmethod.EditorInfoCompat
import java.io.File

/** Fixed local template, bounded input and layout. No model, network, date or random decoration. */
internal object ImeTextCard {
    fun render(text: String): Bitmap {
        require(text.isNotBlank() && text.codePointCount(0,text.length)<=1024)
        val paint=TextPaint(Paint.ANTI_ALIAS_FLAG).apply { color=Color.rgb(34,45,61);textSize=40f;typeface=Typeface.create("sans-serif",Typeface.NORMAL) }
        val layout=StaticLayout.Builder.obtain(text,0,text.length,paint,896)
            .setAlignment(Layout.Alignment.ALIGN_NORMAL).setIncludePad(false)
            .setLineSpacing(12f,1f).setBreakStrategy(Layout.BREAK_STRATEGY_SIMPLE).build()
        require(layout.height<=2800) { "文字过长，请减少内容" }
        val bitmap=Bitmap.createBitmap(1080,(layout.height+320).coerceAtLeast(640),Bitmap.Config.ARGB_8888)
        Canvas(bitmap).apply {
            drawColor(Color.rgb(238,242,249))
            val surface=Paint(Paint.ANTI_ALIAS_FLAG).apply{color=Color.WHITE}
            drawRoundRect(48f,48f,1032f,bitmap.height-48f,32f,32f,surface)
            surface.color=Color.rgb(49,100,174);drawRoundRect(92f,100f,172f,108f,4f,4f,surface)
            save();translate(92f,160f);layout.draw(this);restore()
        }
        return bitmap
    }
    fun accepts(info:EditorInfo):Boolean=EditorInfoCompat.getContentMimeTypes(info).any { ClipDescription.compareMimeTypes("image/png",it) }
    /** null return / exception is Unknown, never fall back to a second insertion. */
    fun insert(context:Context,connection:InputConnection,info:EditorInfo,file:File):Boolean {
        require(Build.VERSION.SDK_INT>=25 && accepts(info))
        val uri=FileProvider.getUriForFile(context,"${context.packageName}.fileprovider",file)
        return connection.commitContent(InputContentInfo(uri,ClipDescription("本地文字卡片",arrayOf("image/png")),null),InputConnection.INPUT_CONTENT_GRANT_READ_URI_PERMISSION,null)
    }
    fun preview(anchor:View,text:String,alive:()->Boolean,insert:((File)->String)?) {
        if(!alive())return
        val context=anchor.context
        val bitmap=runCatching{render(text)}.getOrElse{Toast.makeText(context,it.message,Toast.LENGTH_LONG).show();return}
        val file=runCatching {
            val dir=File(context.cacheDir,"ime-cards").apply{mkdirs()}
            // Keep shared files for receivers; age cleanup never deletes a just-granted URI.
            dir.listFiles()?.filter{System.currentTimeMillis()-it.lastModified()>7*24*60*60*1000L}?.forEach{it.delete()}
            File.createTempFile("card-",".png",dir).also{file->file.outputStream().use{check(bitmap.compress(Bitmap.CompressFormat.PNG,100,it))}}
        }.getOrElse{bitmap.recycle();Toast.makeText(context,"本地图片保存失败；未插入宿主",Toast.LENGTH_LONG).show();return}
        val image=ImageView(context).apply{setImageBitmap(bitmap);adjustViewBounds=true;maxHeight=(resources.displayMetrics.heightPixels*0.55).toInt()}
        val body=android.widget.LinearLayout(context).apply{orientation=android.widget.LinearLayout.VERTICAL;addView(image);addView(android.widget.TextView(context).apply{this.text="仅本地排版。插入将消费键盘草稿；宿主不支持时请保存或分享。"})}
        var attempted=false
        listOf("保存","插入","系统分享").forEach { action->
            body.addView(android.widget.Button(context).apply{this.text=action;isEnabled=action!="插入"||insert!=null;setOnClickListener {
                if(!alive())return@setOnClickListener
                val result=runCatching { when(action) {
                    "保存"->{
                        if(Build.VERSION.SDK_INT>=29){
                            val values=android.content.ContentValues().apply{put(MediaStore.Images.Media.DISPLAY_NAME,file.name);put(MediaStore.Images.Media.MIME_TYPE,"image/png");put(MediaStore.Images.Media.RELATIVE_PATH,"Pictures/OpenLess");put(MediaStore.Images.Media.IS_PENDING,1)}
                            val uri=context.contentResolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI,values)?:error("无法保存")
                            try{context.contentResolver.openOutputStream(uri)?.use{out->file.inputStream().use{it.copyTo(out)}}?:error("无法保存");values.clear();values.put(MediaStore.Images.Media.IS_PENDING,0);context.contentResolver.update(uri,values,null,null)}catch(e:Exception){context.contentResolver.delete(uri,null,null);throw e}
                            "已保存至 Pictures/OpenLess"
                        }else{val saved=File(context.filesDir,"ime-cards").apply{mkdirs()};file.copyTo(File(saved,file.name));"已保存至应用本地目录；可系统分享"}
                    }
                    "插入"->{if(attempted)"已尝试插入，请检查宿主" else {attempted=true;isEnabled=false;insert?.invoke(file)?:"宿主不支持，请保存或分享"}}
                    else->{val uri=FileProvider.getUriForFile(context,"${context.packageName}.fileprovider",file);val intent=Intent(Intent.ACTION_SEND).setType("image/png").putExtra(Intent.EXTRA_STREAM,uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION).apply{clipData=ClipData.newRawUri("本地文字卡片",uri)};context.startActivity(Intent.createChooser(intent,"分享文字卡片").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));"已打开系统分享"}
                }}.getOrElse{"操作失败：${it.message}"}
                Toast.makeText(context,result,Toast.LENGTH_LONG).show()
            }})
        }
        val dialog=AlertDialog.Builder(context).setTitle("本地文字卡片预览").setView(body).setNegativeButton("关闭",null).create()
        dialog.window?.setType(WindowManager.LayoutParams.TYPE_APPLICATION_ATTACHED_DIALOG)
        dialog.window?.attributes=dialog.window?.attributes?.apply{token=anchor.windowToken}
        dialog.setOnDismissListener{image.setImageDrawable(null);bitmap.recycle()};runCatching{dialog.show()}.onFailure{image.setImageDrawable(null);if(!bitmap.isRecycled)bitmap.recycle();Toast.makeText(context,"无法打开预览；未插入宿主",Toast.LENGTH_LONG).show()}
    }
}
