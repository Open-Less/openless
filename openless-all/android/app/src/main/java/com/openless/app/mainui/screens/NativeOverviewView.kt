package com.openless.app.mainui.screens

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import com.openless.app.mainui.components.*
import java.text.NumberFormat

/** Pure native dashboard. Binds completed snapshots only; no JNI, clocks, timers or date parsing. */
class NativeOverviewView(
    context: Context,
    private val onHistory: () -> Unit,
    private val onRecent: (NativeHistoryRecord) -> Unit,
    private val theme: MainUiTheme = MainUiTheme.from(context)
) : LinearLayout(context) {
    private val copy = MainUiCopy()
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val numbers = NumberFormat.getIntegerInstance()
    private val characters = metricValue()
    private val duration = metricValue()
    private val average = metricValue()
    private val retained = metricValue()
    private val chart = NativeActivityChart(context, theme)
    private val trendSummary = MainUiViews.text(context, "—", 14f, theme.secondaryText)
    private val rangeLabels = LinearLayout(context).apply { orientation = HORIZONTAL }
    private val firstDate = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val lastDate = MainUiViews.text(context, "", 13f, theme.secondaryText)
    private val recentRows = MainUiViews.column(context)
    private val range = NativeSegmentedControl(context, listOf(t("近 7 天", "Last 7 days"), t("近 30 天", "Last 30 days")), theme) {
        selectPeriod(if (it == 0) 7 else 30)
    }
    private val historyFormatting = NativeHistoryFormatting()
    private var cachedActivity: NativeOverviewActivity? = null
    private var period = 7
    val activityStatus = MainUiViews.column(context)
    val retainedStatus = MainUiViews.column(context)
    val recentStatus = MainUiViews.column(context)

    init {
        orientation = VERTICAL
        sectionTitle(t("概览", "Overview"))
        val metrics = MainUiViews.card(context, theme, padding = 0).apply { clipToOutline = true }
        fun rule(): View = View(context).apply {
            setBackgroundColor(theme.outline)
            importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val tiles = listOf(
            tile(t("今日字数", "Characters today"), characters),
            tile(t("今日录音时长", "Recorded duration today"), duration),
            tile(t("段均时长", "Average session duration"), average),
            tile(t("当前保留记录", "Retained records"), retained, onHistory)
        )
        if (context.resources.configuration.fontScale >= 1.3f) {
            tiles.forEachIndexed { index, tile ->
                if (index > 0) metrics.addView(rule(), LayoutParams(-1, 1))
                metrics.addView(tile, LayoutParams(-1, -2))
            }
        } else {
            tiles.chunked(2).forEachIndexed { index, pair ->
                if (index > 0) metrics.addView(rule(), LayoutParams(-1, 1))
                metrics.addView(LinearLayout(context).apply {
                    orientation = HORIZONTAL
                    addView(pair[0], LayoutParams(0, -2, 1f))
                    addView(rule(), LayoutParams(1, -1))
                    addView(pair[1], LayoutParams(0, -2, 1f))
                }, LayoutParams(-1, -2))
            }
        }
        metrics.addView(retainedStatus)
        addSection(metrics)
        val trend = MainUiViews.card(context, theme)
        addCardTitle(trend, t("输入趋势", "Input trend"))
        trend.addView(range, LayoutParams(-1, -2))
        trend.addView(trendSummary, LayoutParams(-1, -2).apply { topMargin = context.dp(12) })
        trend.addView(chart, LayoutParams(-1, context.dp(132)))
        rangeLabels.addView(firstDate, LayoutParams(0, -2, 1f))
        lastDate.gravity = Gravity.END
        rangeLabels.addView(lastDate, LayoutParams(0, -2, 1f))
        trend.addView(rangeLabels)
        trend.addView(activityStatus)
        addSection(trend)
        range.setControlsEnabled(false)
        val recent = MainUiViews.card(context, theme)
        addCardTitle(recent, t("最近记录", "Recent history"))
        recent.addView(recentRows)
        recent.addView(recentStatus)
        recent.addView(MainUiViews.action(context, t("查看全部历史", "View all history"), theme, false, onHistory).apply {
            background = ripple(theme.accentSoft, context.dp(28f), null, theme.accent)
        }, LayoutParams(-2, -2))
        addSection(recent)
    }

    private fun metricValue() = MainUiViews.text(context, "—", 20f, theme.text, true).apply {
        fontFeatureSettings = "tnum"
    }
    private fun tile(label: String, value: TextView, onTap: (() -> Unit)? = null): LinearLayout =
        MainUiViews.column(context, 16).apply {
            minimumHeight = context.dp(86)
            addView(MainUiViews.text(context, label, 12f, theme.secondaryText))
            addView(value, LayoutParams(-1, -2).apply { topMargin = context.dp(4) })
            if (onTap != null) {
                isFocusable = true
                background = ripple(android.graphics.Color.TRANSPARENT, context.dp(4f), null, theme.accent)
                setOnClickListener { onTap() }
            }
        }
    private fun sectionTitle(title: String) {
        addView(MainUiViews.text(context, title, 20f, theme.text, true).apply {
            if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
        }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(12) })
    }
    private fun addCardTitle(card: LinearLayout, title: String) {
        card.addView(MainUiViews.text(context, title, 16f, theme.text, true).apply {
            if (android.os.Build.VERSION.SDK_INT >= 28) isAccessibilityHeading = true
        }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(10) })
    }
    private fun addSection(view: View) {
        addView(view, LayoutParams(-1, -2).apply { bottomMargin = context.dp(16) })
    }
    private fun durationText(ms: Long): String {
        val seconds = ms / 1000
        return if (seconds < 60) t("${numbers.format(seconds)} 秒", "${numbers.format(seconds)} s")
        else t("${numbers.format(seconds / 60)} 分 ${seconds % 60} 秒", "${numbers.format(seconds / 60)} min ${seconds % 60} s")
    }
    fun bindActivity(snapshot: NativeOverviewActivity) {
        cachedActivity = snapshot
        characters.text = numbers.format(snapshot.today.chars)
        duration.text = durationText(snapshot.today.durationMs)
        average.text = durationText(snapshot.averageDurationMs)
        range.setControlsEnabled(true)
        selectPeriod(period)
    }
    fun bindRetained(count: Long) {
        require(count >= 0)
        retained.text = numbers.format(count)
    }
    private fun selectPeriod(days: Int) {
        val snapshot = cachedActivity ?: return
        period = days
        val trend = if (days == 7) snapshot.week else snapshot.month
        trendSummary.text = t("近 $days 天 · ${numbers.format(trend.totalCount)} 次记录", "Last $days days · ${numbers.format(trend.totalCount)} sessions")
        firstDate.text = trend.points.first().label
        lastDate.text = trend.points.last().label
        chart.bind(trend.points, trend.points.joinToString("; ") { "${it.date}: ${numbers.format(it.count)}" })
    }
    fun bindRecent(records: List<NativeHistoryRecord>) {
        recentRows.removeAllViews()
        if (records.isEmpty()) recentRows.addView(MainUiViews.text(context, t("暂无保留记录", "No retained records"), 16f, theme.secondaryText))
        records.take(3).forEach { record ->
            recentRows.addView(MainProductRow(context, theme).apply {
                bind(NativeScreenData.preview(record.finalText.ifBlank { record.raw }.ifBlank { t("空记录", "Empty record") }),
                    historyFormatting.date(record.createdAt) ?: t("时间未知", "Time unknown"), onClick = { onRecent(record) })
            }, LayoutParams(-1, -2).apply { bottomMargin = context.dp(8) })
        }
    }
}

/** Geometry is cached on bind/resize; draw only paints rectangles. Zero recurring work while idle. */
internal class NativeActivityChart(context: Context, theme: MainUiTheme) : View(context) {
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = theme.accent }
    private val baseline = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = theme.outline; strokeWidth = context.dp(1f) }
    private var points: List<NativeTrendPoint> = emptyList()
    private var bars: List<RectF> = emptyList()
    init { importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES }
    fun bind(points: List<NativeTrendPoint>, description: String) {
        this.points = points
        contentDescription = description
        geometry()
        invalidate()
    }
    private fun geometry() {
        val step = if (points.isEmpty()) 0f else width.toFloat() / points.size
        val bottom = (height - context.dp(8)).coerceAtLeast(0).toFloat()
        val usable = (bottom - context.dp(8)).coerceAtLeast(0f)
        bars = points.mapIndexedNotNull { index, point ->
            if (point.count == 0L) null else RectF(index * step + step * 0.2f,
                bottom - (usable * point.fraction).coerceAtLeast(context.dp(1f)),
                (index + 1) * step - step * 0.2f, bottom)
        }
    }
    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) { geometry() }
    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val bottom = (height - context.dp(8)).coerceAtLeast(0).toFloat()
        canvas.drawLine(0f, bottom, width.toFloat(), bottom, baseline)
        for (bar in bars) canvas.drawRoundRect(bar, context.dp(2f), context.dp(2f), paint)
    }
}
