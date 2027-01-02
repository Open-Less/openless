package com.openless.app

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.pm.PackageManager
import android.os.Bundle
import android.widget.TextView
import java.util.concurrent.Executors

/** Exported=false. All contact access starts at a fresh, explicit native consent UI. */
class ImeContactsActivity:Activity() {
    private var token=0L
    private val worker=Executors.newSingleThreadExecutor()
    override fun onCreate(state:Bundle?){super.onCreate(state);token=ImeContactNames.cancelImports()
        setContentView(TextView(this).apply{text="联系人仅保存在本机输入法独立来源组；不会自动上传到云 ASR。";setPadding(24,24,24,24)})
        AlertDialog.Builder(this).setTitle("联系人本地词库")
            .setMessage("仅导入最多256个姓名，不读取号码、邮箱或照片。不自动更新；重新导入会整组替换。删除会撤销本组在途导入。本组非空时暂停实验会话学习，避免复制到其他学习库；删除后下次聚焦恢复原学习偏好。新聚焦后生效。")
            .setNegativeButton("取消"){_,_->finish()}
            .setNeutralButton("删除整组"){_,_->ImeContactNames.clear(this);finish()}
            .setPositiveButton("授权并导入姓名"){_,_->if(ImeContactNames.permitted(this))read()else requestPermissions(arrayOf(Manifest.permission.READ_CONTACTS),71)}
            .setOnCancelListener{finish()}.show()
    }
    override fun onRequestPermissionsResult(requestCode:Int,permissions:Array<out String>,results:IntArray){super.onRequestPermissionsResult(requestCode,permissions,results)
        if(requestCode==71&&results.isNotEmpty()&&results[0]==PackageManager.PERMISSION_GRANTED)read()else finish()
    }
    private fun read(){if(isFinishing||isDestroyed)return;val app=applicationContext;val current=token
        worker.execute {
            val result = runCatching {
                check(ImeContactNames.isCurrent(current))
                val names = ImeContactNames.query(app)
                if (names.isNotEmpty()) check(ImeContactNames.save(app, current, names))
                names.size
            }
            val message = when (val count = result.getOrNull()) {
                null -> "未能确认导入，请检查权限或联系人服务。"
                0 -> "没有可导入的有效姓名，原联系人词库未更改。"
                else -> "已导入 $count 个本机姓名；可在此整组删除。"
            }
            runOnUiThread {
                if (isFinishing || isDestroyed) return@runOnUiThread
                if (!ImeContactNames.isCurrent(current)) { finish(); return@runOnUiThread }
                AlertDialog.Builder(this).setMessage(message)
                .setPositiveButton("完成"){_,_->finish()}.setOnCancelListener{finish()}.show()}
        }
    }
    override fun onDestroy(){ImeContactNames.cancelImport(token);worker.shutdownNow();super.onDestroy()}
}
