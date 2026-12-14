package com.openless.app

import android.content.Context
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import kotlin.math.abs

/** IME-only, viewport-sized pages. Empty slots preserve the final page's 4 × 2 grid. */
internal const val IME_TILE_DP = 62

internal class ImeToolPager(
    context: Context,
    private val palette: ImePalette,
    private val itemCount: Int,
    private val createItem: (Int) -> View,
    private val trace: ImeUiTrace? = null,
) : LinearLayout(context) {
    constructor(context: Context, palette: ImePalette, items: List<View>) :
        this(context, palette, items.size, { items[it] }) {
        repeat(pageCount) { ensurePage(it) }
    }
    private val created = mutableSetOf<Int>()
    internal val createdPageCount get() = created.size
    internal val createdTileCount get() = created.sumOf { minOf(8, itemCount - it * 8) }
    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private val pages = LinearLayout(context)
    private val indicators = LinearLayout(context)
    internal val pageCount = (itemCount + 7) / 8
    internal var selectedPage = 0
        private set
    private var downX = 0f
    private var startPage = 0
    private var tracker: VelocityTracker? = null
    private var pageAnimator: android.animation.ValueAnimator? = null
    private var gatedStream = false
    private var touchActive = false
    private val configuration = ViewConfiguration.get(context)
    internal val scroll = object : HorizontalScrollView(context) {
        // Never leave a free-running fling between pages.
        override fun fling(velocityX: Int) = Unit
        override fun dispatchTouchEvent(event: MotionEvent): Boolean {
            if (event.actionMasked == MotionEvent.ACTION_DOWN) gatedStream = ImeMotionGate.blocked(this@ImeToolPager)
            if (gatedStream || ImeMotionGate.blocked(this@ImeToolPager)) {
                gatedStream = event.actionMasked != MotionEvent.ACTION_UP && event.actionMasked != MotionEvent.ACTION_CANCEL
                return true
            }
            if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                touchActive = true
                tracker?.recycle()
                tracker = VelocityTracker.obtain()
                downX = event.x
                startPage = selectedPage
                scrollTo(startPage * width, 0)
            }
            tracker?.addMovement(event)
            val handled = super.dispatchTouchEvent(event)
            if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
                touchActive = false
                tracker?.computeCurrentVelocity(1000)
                val distance = downX - event.x
                val velocity = -(tracker?.xVelocity ?: 0f)
                val target = when {
                    event.actionMasked == MotionEvent.ACTION_CANCEL -> startPage
                    abs(distance) > configuration.scaledTouchSlop &&
                        (abs(distance) > width * .2f || abs(velocity) > configuration.scaledMinimumFlingVelocity) ->
                        startPage + if (distance > 0) 1 else -1
                    else -> startPage
                }
                showPage(target)
                tracker?.recycle(); tracker = null
            }
            return handled
        }
    }

    init {
        orientation = VERTICAL
        tag = "ime-tool-pager"
        repeat(pageCount) { pageIndex ->
            // Cheap viewport placeholders only: rows and tiles are created on entry.
            pages.addView(android.widget.FrameLayout(context), LayoutParams(0, LayoutParams.MATCH_PARENT))
        }
        scroll.apply {
            tag = "ime-tool-page-scroll"
            isHorizontalScrollBarEnabled = false
            overScrollMode = View.OVER_SCROLL_NEVER
            isFillViewport = true
            addView(pages, android.widget.FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        }
        addView(scroll, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        indicators.apply {
            tag = "ime-tool-page-indicators"
            gravity = Gravity.CENTER
            repeat(pageCount) { index ->
                addView(android.widget.FrameLayout(context).apply {
                    tag = "ime-tool-page-dot-$index"
                    isFocusable = true
                    contentDescription = "第 ${index + 1} 页，共 $pageCount 页"
                    addView(View(context).apply {
                        background = GradientDrawable().apply { shape = GradientDrawable.OVAL; setColor(palette.accent) }
                    }, android.widget.FrameLayout.LayoutParams(dp(5), dp(5), Gravity.CENTER))
                    setOnClickListener { showPage(index) }
                }, LayoutParams(dp(24), dp(24)))
            }
        }
        addView(indicators, LayoutParams(LayoutParams.MATCH_PARENT, dp(24)))
        showPage(0, false)
    }

    private fun ensurePage(index: Int) {
        if (index !in 0 until pageCount || !created.add(index)) return
        val viewport = pages.getChildAt(index) as android.widget.FrameLayout
        val page = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
            tag = "ime-tool-page-$index"
            setPadding(dp(10), dp(4), dp(10), dp(4))
        }
        viewport.addView(page, android.widget.FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        repeat(2) { rowIndex ->
            page.addView(LinearLayout(context).apply {
                gravity = Gravity.CENTER
                repeat(4) { column ->
                    addView(android.widget.FrameLayout(context).apply {
                        val item = index * 8 + rowIndex * 4 + column
                        if (item < itemCount) addView(createItem(item),
                            android.widget.FrameLayout.LayoutParams(dp(IME_TILE_DP), dp(IME_TILE_DP), Gravity.CENTER))
                    }, LayoutParams(dp(IME_TILE_DP + ImeKeyGeometry.TILE_GAP_DP), LayoutParams.MATCH_PARENT))
                }
            }, LayoutParams(LayoutParams.MATCH_PARENT, dp(IME_TILE_DP + ImeKeyGeometry.TILE_GAP_DP)))
        }
        fun viewCount(view: View): Long = 1L + if (view is android.view.ViewGroup)
            (0 until view.childCount).sumOf { viewCount(view.getChildAt(it)) } else 0L
        trace?.record(ImeUiTrace.Event.VIEW_CREATE, viewCount(page))
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val pageWidth = View.MeasureSpec.getSize(widthMeasureSpec)
        val gap = dp(ImeKeyGeometry.TILE_GAP_DP)
        val pitch = ImeKeyGeometry.tilePitch(pageWidth - 2 * dp(10),
            View.MeasureSpec.getSize(heightMeasureSpec) - dp(24) - 2 * dp(4), dp(IME_TILE_DP), gap)
        val side = (pitch - gap).coerceAtLeast(1)
        for (index in 0 until pages.childCount) {
            val viewport = pages.getChildAt(index) as android.widget.FrameLayout
            viewport.layoutParams.width = pageWidth
            val page = viewport.getChildAt(0) as? LinearLayout ?: continue
            repeat(page.childCount) { rowIndex ->
                val row = page.getChildAt(rowIndex) as LinearLayout
                row.layoutParams.height = pitch
                repeat(4) { column ->
                    val slot = row.getChildAt(column) as android.widget.FrameLayout
                    slot.layoutParams.width = pitch
                    slot.getChildAt(0)?.layoutParams?.apply { width = side; height = side }
                }
            }
        }
        pages.layoutParams.width = pageWidth * pageCount
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        post { showPage(selectedPage, false) }
    }

    internal fun showPage(index: Int, animate: Boolean = true) {
        val next = index.coerceIn(0, (pageCount - 1).coerceAtLeast(0))
        if (next != selectedPage || scroll.scrollX != next * scroll.width) {
            if (touchActive) {
                gatedStream = true; touchActive = false
                tracker?.recycle(); tracker = null
            }
            // Revoke the old child target before geometry changes, including instant/reduced motion.
            val now = android.os.SystemClock.uptimeMillis()
            val cancel = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0f, 0f, 0)
            try { pages.dispatchTouchEvent(cancel) } finally { cancel.recycle() }
            pages.cancelPendingInputEvents()
            trace?.cancel(ImeUiTrace.CancelReason.MOTION)
        }
        selectedPage = next
        ensurePage(selectedPage)
        pageAnimator?.cancel(); pageAnimator = null
        val target = selectedPage * scroll.width
        val recipe = ImeSemanticTokens(palette).motion(!android.animation.ValueAnimator.areAnimatorsEnabled())
        if (animate && !recipe.reduced && target != scroll.scrollX) {
            val ticket = ImeMotionGate.begin(this)
            pageAnimator = android.animation.ValueAnimator.ofInt(scroll.scrollX, target).apply {
                duration = recipe.durationMs
                addUpdateListener { scroll.scrollTo(it.animatedValue as Int, 0) }
                addListener(object : android.animation.AnimatorListenerAdapter() {
                    override fun onAnimationEnd(animation: android.animation.Animator) { ImeMotionGate.end(this@ImeToolPager, ticket) }
                    override fun onAnimationCancel(animation: android.animation.Animator) { ImeMotionGate.end(this@ImeToolPager, ticket) }
                })
                start()
            }
        } else scroll.scrollTo(target, 0)
        for (i in 0 until indicators.childCount) {
            indicators.getChildAt(i).apply {
                isSelected = i == selectedPage
                (this as android.view.ViewGroup).getChildAt(0).alpha = if (isSelected) 1f else .25f
            }
        }
    }

    override fun onDetachedFromWindow() {
        pageAnimator?.cancel(); pageAnimator = null; gatedStream = false; touchActive = false
        tracker?.recycle(); tracker = null
        super.onDetachedFromWindow()
    }
}
