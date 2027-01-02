package com.openless.app.mainui.screens

import android.content.Context
import android.text.TextUtils
import android.view.Gravity
import android.widget.Button
import android.widget.LinearLayout
import androidx.core.view.ViewCompat
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import androidx.core.view.AccessibilityDelegateCompat
import com.openless.app.mainui.components.*
import java.time.OffsetDateTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

internal class NativeHistoryFormatting(locale: Locale = Locale.getDefault(), private val zone: ZoneId = ZoneId.systemDefault()) {
    private val timestamp = DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT).withLocale(locale)
    fun date(value: String): String? = runCatching { timestamp.format(OffsetDateTime.parse(value).atZoneSameInstant(zone)) }.getOrNull()
    fun localDate(value: String): java.time.LocalDate? = runCatching {
        OffsetDateTime.parse(value).atZoneSameInstant(zone).toLocalDate()
    }.getOrNull()
    fun group(day: java.time.LocalDate?, today: java.time.LocalDate, copy: MainUiCopy): String = when (day) {
        null -> copy.text("时间未知", "Time unknown")
        today -> copy.text("今天", "Today")
        today.minusDays(1) -> copy.text("昨天", "Yesterday")
        else -> DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM).withLocale(Locale.getDefault()).format(day)
    }
    fun duration(ms: Long, copy: MainUiCopy): String {
        val sec = ms / 1000L
        val minutes = sec / 60
        return if (minutes == 0L) copy.text("${sec}秒", "${sec} s")
        else copy.text("${minutes}分${sec % 60}秒", "${minutes} min ${sec % 60} s")
    }
    fun error(code: String, copy: MainUiCopy): String = when (code) {
        "recording", "recordingFailed", "interrupted" -> copy.text("录音未完成", "Recording incomplete")
        "cancelled" -> copy.text("已取消", "Cancelled")
        "transcribeFailed" -> copy.text("识别未完成", "Transcription incomplete")
        "emptyTranscript" -> copy.text("未识别到文字", "No text recognized")
        "polishFailed" -> copy.text("润色未完成，原文已保留", "Polishing incomplete; original retained")
        "insertFailed" -> copy.text("文字已保留，输入未完成", "Text retained; insertion incomplete")
        else -> copy.text("未完成", "Incomplete")
    }
}

/** Metadata is visually quiet and precedes the three-line transcript preview. */
internal class NativeHistoryCard(context: Context, record: NativeHistoryRecord, formatting: NativeHistoryFormatting,
                                 theme: MainUiTheme, copy: MainUiCopy, open: () -> Unit) : LinearLayout(context) {
    val recordId = record.id
    init {
        orientation = VERTICAL
        minimumHeight = context.dp(48)
        val pad = context.dp(16)
        setPadding(pad, pad, pad, pad)
        background = ripple(theme.surface, context.dp(24f), theme.outline, theme.accent)
        val date = formatting.date(record.createdAt) ?: copy.text("时间未知", "Time unknown")
        val duration = record.durationMs?.let { formatting.duration(it, copy) }
        val transcript = record.finalText.ifBlank { record.raw }.ifBlank { copy.text("暂无文字", "No text") }
        val excerpt = NativeScreenData.preview(transcript)
        val preview = if (excerpt.length < transcript.length) "$excerpt…" else excerpt
        val warning = record.errorCode?.let { formatting.error(it, copy) }
        val metadata = LinearLayout(context).apply {
            orientation = if (context.resources.configuration.fontScale >= 1.3f) VERTICAL else HORIZONTAL
            gravity = Gravity.TOP
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            addView(MainUiViews.text(context, date, 12f, theme.secondaryText),
                if (orientation == HORIZONTAL) LayoutParams(0, -2, 1f) else LayoutParams(-1, -2))
            if (duration != null) addView(MainUiViews.text(context, duration, 12f, theme.secondaryText),
                LayoutParams(-2, -2).apply { marginStart = context.dp(8) })
        }
        addView(metadata, LayoutParams(-1, -2))
        addView(MainUiViews.text(context, preview, 17f, theme.text).apply {
            maxLines = 3
            ellipsize = TextUtils.TruncateAt.END
            setLineSpacing(context.dp(4f), 1f)
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LayoutParams(-1, -2).apply { topMargin = context.dp(6) })
        if (record.hasAudio == true) addView(MainUiViews.text(context, copy.text("录音已保留", "Audio retained"), 12f, theme.secondaryText),
            LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        if (warning != null) addView(MainUiViews.text(context, "ⓘ $warning", 12f, theme.danger).apply {
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LayoutParams(-1, -2).apply { topMargin = context.dp(8) })
        contentDescription = listOfNotNull(date, duration, preview, warning).joinToString(", ")
        isFocusable = true
        setOnClickListener { open() }
        ViewCompat.setAccessibilityDelegate(this, object : AccessibilityDelegateCompat() {
            override fun onInitializeAccessibilityNodeInfo(host: android.view.View, info: AccessibilityNodeInfoCompat) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.className = Button::class.java.name
            }
        })
    }
}
