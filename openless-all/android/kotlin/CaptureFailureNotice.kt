package com.openless.app

/** Allowlisted diagnostics: never log provider bodies, dictated text, URLs or credentials. */
object CaptureFailureNotice {
    fun category(error: Throwable, fallback: String): String = when {
        error is LinkageError -> "NativeBindingUnavailable"
        error.message == "recording is too short (less than 100 ms of audio)" -> "RecordingTooShort"
        error.message == "未收到有效音频，请检查麦克风输入设备后重试" -> "NoAudio"
        error.message == "no speech in the recording" ||
            error.message == "transcription provider returned an empty transcript" -> "NoSpeech"
        error.message == "strict captured accessibility insertion unavailable" -> "InsertionUnavailable"
        error.message == "captured insertion target changed, rejected or outcome unconfirmed" -> "InsertionTargetChanged"
        error.message?.contains("Sherpa model is not downloaded") == true -> "ModelNotDownloaded"
        error.message?.startsWith("Omni provider failed:") == true -> "ProviderFailed"
        else -> fallback
    }
    fun imeMessage(reason: String, english: Boolean): String = when(reason) {
        "RecordingTooShort" -> if(english) "Recording too short" else "录音太短"
        "NoAudio" -> if(english) "No microphone audio" else "未收到麦克风音频"
        "NoSpeech" -> if(english) "No speech detected" else "未识别到语音"
        "ModelNotDownloaded" -> if(english) "Download the speech model" else "请先下载语音模型"
        "ProviderFailed" -> if(english) "Speech service unavailable" else "语音服务不可用"
        "PermissionDenied", "PERMISSION_MISSING" -> if(english) "Microphone permission required" else "需要麦克风权限"
        "Persistence" -> if(english) "Recording could not be saved" else "录音保存失败"
        "NativeBindingUnavailable" -> if(english) "Speech engine unavailable" else "语音引擎未就绪"
        else -> if(english) "Dictation failed" else "听写失败"
    }
    fun message(reason: String): String = when (reason) {
        "RecordingTooShort" -> "录音太短，请说完后再松开"
        "NoAudio" -> "未收到麦克风音频，请检查录音设备"
        "NoSpeech" -> "未检测到语音，请靠近麦克风说话后再停止录音"
        "InsertionUnavailable" -> "无法输出识别结果，请检查无障碍服务；录音保留在历史记录中"
        "InsertionTargetChanged" -> "输入框已变化，未写入其他位置；识别结果可在历史记录中查看"
        "ModelNotDownloaded" -> "本地语音模型尚未下载，请在 OpenLess 中下载模型或选择云端识别"
        "ProviderFailed" -> "语音模型请求失败，请检查网络、模型和 API 配置；录音保留在历史记录中"
        "PermissionDenied", "PERMISSION_MISSING" -> "请在 OpenLess 中授予麦克风权限后重试"
        "NativeBindingUnavailable" -> "语音库尚未就绪，请重新打开 OpenLess"
        else -> "语音输入失败，请在 OpenLess 历史记录中查看并重试"
    }
}
