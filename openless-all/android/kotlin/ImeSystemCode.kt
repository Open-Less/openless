package com.openless.app

import android.os.SystemClock

/** Consent result only, memory-only, single-use. Never accepts external broadcasts or Intent text. */
internal object ImeSystemCode {
    private var code:String?=null
    private var expires=0L
    private var generation=0L
    private var expiryTask:Runnable?=null
    private val handler by lazy{android.os.Handler(android.os.Looper.getMainLooper())}
    fun extract(message:String):String? {
        if(message.length>4096||!Regex("验证码|校验码|verification|\\botp\\b|\\bcode\\b",RegexOption.IGNORE_CASE).containsMatchIn(message))return null
        val values=Regex("(?<![0-9])[0-9]{4,8}(?![0-9])").findAll(message).map{it.value}.distinct().take(2).toList()
        return values.singleOrNull()
    }
    @Synchronized fun clear(){generation++;code=null;expires=0;expiryTask?.let{handler.removeCallbacks(it)};expiryTask=null}
    @Synchronized fun publish(message:String){clear();code=extract(message);if(code==null)return;expires=SystemClock.elapsedRealtime()+120_000
        val current=generation;val task=Runnable{synchronized(this){if(current==generation)clear()}};expiryTask=task;handler.postDelayed(task,120_000)
    }
    @Synchronized fun take():String? {val value=code.takeIf{SystemClock.elapsedRealtime()<expires};clear();return value}
}
