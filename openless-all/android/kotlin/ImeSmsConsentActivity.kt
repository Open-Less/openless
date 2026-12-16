package com.openless.app

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.content.ContextCompat
import com.google.android.gms.auth.api.phone.SmsRetriever
import com.google.android.gms.common.api.CommonStatusCodes
import com.google.android.gms.common.api.Status

/** Single-message consent remains available without the optional incoming SMS permission. */
class ImeSmsConsentActivity:Activity(){
    private val handler=Handler(Looper.getMainLooper())
    private var registered=false
    private var consentStarted=false
    private var deadline=0L
    private lateinit var status:TextView
    private val timeout=Runnable{ImeSystemCode.clear();finish()}
    private val receiver=object:BroadcastReceiver(){override fun onReceive(context:Context,intent:Intent){
        if(intent.action!=SmsRetriever.SMS_RETRIEVED_ACTION||consentStarted||isFinishing)return
        val result=intent.extras?.get(SmsRetriever.EXTRA_STATUS) as? Status?:return
        if(result.statusCode!=CommonStatusCodes.SUCCESS){status.text="未收到可授权验证码或已超时。可取消后重试。";return}
        val consent=intent.extras?.get(SmsRetriever.EXTRA_CONSENT_INTENT) as? Intent?:return
        consentStarted=true
        if(registered){runCatching{unregisterReceiver(this)};registered=false}
        try{startActivityForResult(consent,73)}catch(_:Exception){status.text="系统授权界面不可用；未读取短信。";consentStarted=false}
    }}
    override fun onCreate(state:Bundle?){super.onCreate(state);ImeSystemCode.clear();deadline=android.os.SystemClock.elapsedRealtime()+300_000
        val layout=LinearLayout(this).apply{orientation=LinearLayout.VERTICAL;setPadding(24,24,24,24)}
        layout.addView(TextView(this).apply { text = "只提取新短信中唯一的 4–8 位数字验证码，在内存中保留最多 120 秒。返回键盘后点击提示填入，不读取历史短信。" })
        val permission = android.Manifest.permission.RECEIVE_SMS
        if (checkSelfPermission(permission) == android.content.pm.PackageManager.PERMISSION_GRANTED) {
            finish()
            return
        }
        layout.addView(Button(this).apply {
            text = "允许接收新短信，自动提示验证码"
            setOnClickListener { requestPermissions(arrayOf(permission), 74) }
        })
        status=TextView(this).apply{text="也可不授予短信权限，等待 Google 系统在 5 分钟内对一条新短信请求单次授权。"};layout.addView(status)
        layout.addView(Button(this).apply{text="取消并清除";setOnClickListener{ImeSystemCode.clear();finish()}});setContentView(layout)
        try{
            ContextCompat.registerReceiver(this,receiver,IntentFilter(SmsRetriever.SMS_RETRIEVED_ACTION),SmsRetriever.SEND_PERMISSION,null,ContextCompat.RECEIVER_EXPORTED)
            registered=true;handler.postDelayed(timeout,300_000)
            SmsRetriever.getClient(this).startSmsUserConsent(null).addOnFailureListener{if(!isFinishing&&!isDestroyed)status.text="Google Play 系统短信授权通道不可用；未读取短信。请取消并手动输入。"}
        }catch(_:Exception){status.text="系统短信授权通道不可用；不回退到全量短信权限。请手动输入。"}
    }
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == 74 && grantResults.firstOrNull() == android.content.pm.PackageManager.PERMISSION_GRANTED) finish()
    }
    override fun onActivityResult(request:Int,result:Int,data:Intent?){super.onActivityResult(request,result,data)
        if(request==73&&consentStarted&&!isFinishing&&!isDestroyed){consentStarted=false;if(result==RESULT_OK&&android.os.SystemClock.elapsedRealtime()<deadline)ImeSystemCode.publish(data?.getStringExtra(SmsRetriever.EXTRA_SMS_MESSAGE)?:"")else ImeSystemCode.clear();finish()}
    }
    override fun onStop(){super.onStop();if(!consentStarted&&!isFinishing){ImeSystemCode.clear();finish()}}
    override fun onDestroy(){handler.removeCallbacks(timeout);if(registered)runCatching{unregisterReceiver(receiver)};super.onDestroy()}
}
