package com.openless.app.mainui.screens

import java.net.URI

/** Presentation vocabulary only. Never echo internal IDs, localization keys or backend diagnostics. */
internal class NativeSettingsCopy(private val copy: MainUiCopy = MainUiCopy()) {
    fun provider(id: String): String {
        val name = when (id) {
            "openai" -> "OpenAI"
            "gemini" -> "Gemini"
            "ark" -> copy.text("火山方舟", "Volcano Ark")
            "volcengine" -> copy.text("火山引擎", "Volcengine")
            "deepseek" -> "DeepSeek"
            "siliconflow" -> copy.text("硅基流动", "SiliconFlow")
            "atlascloud" -> "Atlas Cloud"
            "bailian", "bailian-qwen3-realtime", "bailian-fun-asr-flash", "dashscope-omni" -> copy.text("阿里云百炼", "Alibaba Cloud")
            "iflytek" -> copy.text("讯飞语音", "iFlytek")
            "tencent-cloud", "tencentTokenHub" -> copy.text("腾讯云", "Tencent Cloud")
            "elevenlabs" -> "ElevenLabs"
            "stepfun" -> copy.text("阶跃星辰", "StepFun")
            "zhipu" -> copy.text("智谱", "Zhipu")
            "minimax" -> "MiniMax"
            "groq" -> "Groq"
            "whisper" -> "Whisper"
            "openrouter", "openrouterFree" -> "OpenRouter"
            "orcarouter" -> "OrcaRouter"
            "zenmux" -> "ZenMux"
            "openai-compatible", "custom" -> copy.text("自定义兼容接口", "Custom compatible API")
            "custom_responses" -> "OpenAI Responses"
            "custom_messages" -> copy.text("Anthropic 兼容接口", "Anthropic-compatible API")
            "xiaomi-mimo-asr", "mimo" -> copy.text("小米 MiMo", "Xiaomi MiMo")
            "codex_oauth" -> "Codex"
            "chatgpt_siwc" -> "ChatGPT"
            "cometapi" -> "CometAPI"
            "requesty" -> "Requesty"
            "api-route" -> "API Route"
            "alibabaCoding" -> copy.text("阿里云编程服务", "Alibaba Coding")
            "codingPlanX" -> "Coding Plan X"
            "opencode" -> "OpenCode"
            "lmstudio" -> "LM Studio"
            "sherpa-onnx", "sherpa-onnx-local" -> copy.text("本地语音模型", "Local speech model")
            "foundry-local-whisper", "foundry-local", "foundry-whisper" -> "Foundry Whisper"
            "local-whisper", "apple-whisper" -> copy.text("本地 Whisper", "Local Whisper")
            "apple-speech" -> copy.text("系统语音识别", "System speech recognition")
            "local-qwen3", "local-qwen3-mlx", "local-qwen3-c" -> copy.text("本地通义语音", "Local Qwen speech")
            else -> copy.text("其他提供商", "Other provider")
        }
        return name
    }
    fun runtime(id: String) = when (id) {
        "sherpa_onnx" -> copy.text("本地语音模型", "Local speech model")
        "foundry" -> copy.text("Foundry 本地模型", "Foundry local model")
        "generic" -> copy.text("本地模型", "Local model")
        else -> copy.text("模型类型未确认", "Model type not confirmed")
    }
    fun historyCount(count: Int) = when (java.util.Locale.getDefault().language) {
        "zh" -> "$count 次"
        "ja" -> "$count 件"
        else -> "$count entries"
    }
    fun retention(days: Int) = if (days == 0) copy.text("不限天数", "No time limit")
        else if (java.util.Locale.getDefault().language == "ja") "${days}日" else copy.text("$days 天", "$days days")
    fun pipeline(id: String) = when (id) {
        "traditional" -> copy.text("语音转写与文字处理", "Transcription and text processing")
        "multimodal" -> copy.text("多模态音频模型", "Multimodal audio model")
        "deepseek" -> copy.text("DeepSeek 独立模式", "DeepSeek mode")
        else -> copy.text("其他已保存模式", "Another saved mode")
    }
    fun shizuku(state: String, operational: Boolean): String = when (state) {
        "NotInstalled" -> copy.text("未安装 Shizuku", "Shizuku is not installed")
        "NotRunning" -> copy.text("Shizuku 尚未启动", "Shizuku is not running")
        "NotAuthorized" -> copy.text("Shizuku 等待授权", "Shizuku authorization required")
        "Authorized" -> if (operational) copy.text("Shizuku 已授权，输入连接正常", "Shizuku authorized; input connection ready")
            else copy.text("Shizuku 已授权，无障碍连接尚未就绪", "Shizuku authorized; accessibility connection not ready")
        else -> copy.text("Shizuku 状态暂不可用，请重新检查", "Shizuku status is unavailable; check again")
    }
    fun field(account: String, fallback: String): String = when (account) {
        "asr.endpoint", "ark.endpoint", "omni.endpoint" -> copy.text("接口地址", "Base URL")
        "asr.model", "ark.model_id", "omni.model" -> copy.text("模型名称", "Model")
        "asr.api_key", "ark.api_key", "omni.api_key" -> copy.text("API 密钥", "API Key")
        "volcengine.app_key" -> copy.text("应用密钥", "App Key")
        "volcengine.access_key" -> copy.text("访问密钥", "Access Key")
        "xfyun.app_id", "tencent_cloud.app_id" -> copy.text("应用编号", "App ID")
        "xfyun.api_key" -> copy.text("API 密钥", "API Key")
        "tencent_cloud.secret_id" -> copy.text("密钥编号", "Secret ID")
        "tencent_cloud.secret_key" -> copy.text("访问密钥", "Secret Key")
        else -> fallback
    }
    fun server(origin: String): String = runCatching {
        val uri = URI(origin)
        if (!uri.scheme.equals("https", true) || uri.host.isNullOrBlank() || uri.userInfo != null || uri.query != null || uri.fragment != null) return@runCatching copy.text("服务器地址未确认", "Server address not confirmed")
        if (uri.host.equals("apic.openless.top", true) && uri.port in listOf(-1, 9443)) copy.text("官方同步服务", "Official sync service")
        else copy.text("自建同步服务", "Custom sync service")
    }.getOrDefault(copy.text("服务器地址未确认", "Server address not confirmed"))
}
