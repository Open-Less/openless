package com.openless.app

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs

/** IME-only, two-row, four-column pages in one horizontal carousel. */
internal const val IME_TILE_DP = 62
private const val IME_PAGE_PADDING_DP = 10
private const val IME_TOOLBAR_ROW_DP = 36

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
    internal val createdTileCount get() = created.filter { it < commonPageCount }.sumOf { minOf(capacity, itemCount - it * capacity).coerceAtLeast(0) }
    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private val pages = LinearLayout(context)
    private val indicators: View = object : View(context) {
        private val paint = android.graphics.Paint(android.graphics.Paint.ANTI_ALIAS_FLAG)
        override fun onDraw(canvas: android.graphics.Canvas) {
            val left = dp(16).toFloat()
            val trackWidth = (width - 2f * left).coerceAtLeast(1f)
            val top = (height - dp(4)) / 2f
            val radius = dp(2).toFloat()
            paint.color = (palette.accent and 0x00ffffff) or 0x33000000
            canvas.drawRoundRect(left, top, left + trackWidth, top + dp(4), radius, radius, paint)
            val thumbWidth = trackWidth / pageCount
            val progress = if (scroll.width > 0 && pageCount > 1)
                scroll.scrollX.toFloat() / (scroll.width * (pageCount - 1)) else 0f
            val thumbLeft = left + (trackWidth - thumbWidth) * progress.coerceIn(0f, 1f)
            paint.color = palette.accent
            canvas.drawRoundRect(thumbLeft, top, thumbLeft + thumbWidth, top + dp(4), radius, radius, paint)
        }
        override fun onTouchEvent(event: MotionEvent): Boolean {
            if (ImeMotionGate.blocked(this@ImeToolPager)) return true
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> parent?.requestDisallowInterceptTouchEvent(true)
                MotionEvent.ACTION_UP -> {
                    val fraction = ((event.x - dp(16)) / (width - dp(32)).coerceAtLeast(1)).coerceIn(0f, 1f)
                    showPage((fraction * (pageCount - 1) + .5f).toInt())
                    performClick()
                    parent?.requestDisallowInterceptTouchEvent(false)
                }
                MotionEvent.ACTION_MOVE -> {
                    val fraction = ((event.x - dp(16)) / (width - dp(32)).coerceAtLeast(1)).coerceIn(0f, 1f)
                    showPage((fraction * (pageCount - 1) + .5f).toInt(), false)
                }
                MotionEvent.ACTION_CANCEL -> parent?.requestDisallowInterceptTouchEvent(false)
            }
            return true
        }
        override fun performClick(): Boolean { super.performClick(); return true }
    }
    private val columns = 4
    private val capacity get() = columns * 2
    private val commonPageCount get() = ((itemCount + capacity - 1) / capacity).coerceAtLeast(1)
    internal val pageCount get() = commonPageCount + 2
    internal var selectedPage = 0
        private set
    private val tabLabels = listOf("常用功能", "输入方式", "键盘模式")
    private val tabViews = mutableListOf<TextView>()
    private var selectedTab = 0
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
        override fun onScrollChanged(l: Int, t: Int, oldl: Int, oldt: Int) {
            super.onScrollChanged(l, t, oldl, oldt)
            this@ImeToolPager.indicators.invalidate()
        }
        override fun dispatchTouchEvent(event: MotionEvent): Boolean {
            if (event.actionMasked == MotionEvent.ACTION_DOWN) gatedStream = ImeMotionGate.blocked(this@ImeToolPager)
            if (gatedStream || ImeMotionGate.blocked(this@ImeToolPager)) {
                gatedStream = event.actionMasked != MotionEvent.ACTION_UP && event.actionMasked != MotionEvent.ACTION_CANCEL
                return true
            }
            if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                pageAnimator?.cancel(); pageAnimator = null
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
                val nearestPage = (scrollX + width / 2) / width.coerceAtLeast(1)
                val target = when {
                    event.actionMasked == MotionEvent.ACTION_CANCEL -> startPage
                    abs(distance) > configuration.scaledTouchSlop &&
                        (abs(distance) > width * .2f || abs(velocity) > configuration.scaledMinimumFlingVelocity) ->
                        if (distance > 0) maxOf(nearestPage, startPage + 1) else minOf(nearestPage, startPage - 1)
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
        addView(buildHeaderRow(), LayoutParams(LayoutParams.MATCH_PARENT, dp(IME_TOOLBAR_ROW_DP)))
        scroll.apply {
            tag = "ime-tool-page-scroll"
            isHorizontalScrollBarEnabled = false
            overScrollMode = View.OVER_SCROLL_NEVER
            isFillViewport = true
            addView(pages, FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        }
        addView(scroll, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        indicators.apply {
            tag = "ime-tool-page-indicators"
            isFocusable = true
            contentDescription = "功能菜单横向滑条"
        }
        addView(indicators, LayoutParams(LayoutParams.MATCH_PARENT, dp(24)))
        rebuildPages()
        showPage(0, false)
    }

    private var sharedHeader = false
    fun attachTabs(slot: FrameLayout) {
        val header = getChildAt(0) as FrameLayout
        val tabs = header.getChildAt(0)
        header.removeView(tabs)
        header.visibility = GONE
        sharedHeader = true
        slot.addView(tabs, FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, dp(32), Gravity.CENTER))
    }

    private fun buildHeaderRow(): View = FrameLayout(context).apply {
        tag = "ime-tools-header"
        val tabs = buildTabs()
        addView(tabs, FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, dp(32), Gravity.CENTER_HORIZONTAL or Gravity.TOP))
    }

    private fun buildTabs(): LinearLayout {
        val trackColor = if (palette.dark) palette.auxiliary else 0xFFE6E8EC.toInt()
        val selectedBg = if (palette.dark) palette.key else Color.WHITE
        val track = LinearLayout(context).apply {
            tag = "ime-tools-tabs"
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(3), dp(3), dp(3), dp(3))
            background = GradientDrawable().apply {
                cornerRadius = dp(16).toFloat()
                setColor(trackColor)
            }
            setOnClickListener { }
        }
        tabLabels.forEachIndexed { index, label ->
            val tab = TextView(context).apply {
                tag = "ime-tools-tab-$index"
                text = label
                textSize = 12f
                gravity = Gravity.CENTER
                includeFontPadding = false
                isSingleLine = true
                setAutoSizeTextTypeUniformWithConfiguration(9, 12, 1, TypedValue.COMPLEX_UNIT_SP)
                setPadding(dp(8), 0, dp(8), 0)
                background = GradientDrawable().apply {
                    cornerRadius = dp(13).toFloat()
                    setColor(Color.TRANSPARENT)
                }
                isFocusable = true
                isClickable = true
                setOnClickListener { selectTab(index) }
            }
            tabViews += tab
            track.addView(tab, LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.MATCH_PARENT))
        }
        paintTabs(selectedBg)
        return track
    }

    private fun paintTabs(selectedBg: Int) {
        tabViews.forEachIndexed { index, tab ->
            val active = index == selectedTab
            tab.isSelected = active
            tab.setTextColor(if (active) palette.text else palette.secondaryText)
            tab.setTypeface(Typeface.DEFAULT, if (active) Typeface.BOLD else Typeface.NORMAL)
            (tab.background as? GradientDrawable)?.setColor(if (active) selectedBg else Color.TRANSPARENT)
            tab.contentDescription = if (active) "${
                tabLabels[index]
            }，已选中" else tabLabels[index]
        }
    }

    private fun selectTab(index: Int) {
        if (index !in tabLabels.indices) return
        showPage(when (index) { 1 -> commonPageCount; 2 -> commonPageCount + 1; else -> 0 })
    }

    internal fun openDefaultPage() {
        showPage(0, false)
    }

    /** 输入方式页：仅六种输入方式（拼音九键 / 拼音二十六键 / 手写 / 五笔键盘 / 双拼键盘 / 笔画键盘）。 */
    private fun buildInputModes(): View {
        val selectedChoice = (context as? OpenLessImeService)?.selectedKeyboardChoice()
        val options: List<Triple<String, String, () -> Unit>> = ImeKeyboardChoices.all.map { choice ->
            Triple(choice.id, choice.label, { selectKeyboardChoice(choice.id) })
        }
        return optionGrid("ime-tools-input", options) { it == selectedChoice }
    }

    /** 键盘模式页：仅普通 / 单手 / 悬浮 / 拇指四种形态。 */
    private fun buildKeyboardModes(): View {
        val selectedForm = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            .getString("ime_keyboard_form", null)
            ?.let { name -> ImeKeyboardForm.entries.firstOrNull { it.name == name } }
            ?: ImeKeyboardForm.Normal
        val modes = listOf(
            Triple("normal", "普通模式", ImeKeyboardForm.Normal),
            Triple("onehand", "单手模式", ImeKeyboardForm.Right),
            Triple("floating", "悬浮模式", ImeKeyboardForm.Floating),
            Triple("thumb", "拇指模式", ImeKeyboardForm.Split),
        )
        val options: List<Triple<String, String, () -> Unit>> = modes.map { (id, label, form) ->
            Triple(id, label, { selectKeyboardForm(form) })
        }
        val activeId = when (selectedForm) {
            ImeKeyboardForm.Left, ImeKeyboardForm.Right -> "onehand"
            else -> modes.firstOrNull { it.third == selectedForm }?.first
        }
        return optionGrid("ime-tools-keyboard-form", options) { it == activeId }
    }

    private fun optionGrid(
        tagPrefix: String,
        options: List<Triple<String, String, () -> Unit>>,
        isActive: (String) -> Boolean,
    ): LinearLayout {
        val grid = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(IME_PAGE_PADDING_DP), dp(4), dp(IME_PAGE_PADDING_DP), dp(4))
        }
        repeat(2) { rowIndex ->
            val rowItems = options.drop(rowIndex * 4).take(4)
            val row = LinearLayout(context).apply {
                orientation = HORIZONTAL
                gravity = Gravity.CENTER
            }
            rowItems.forEach { (id, label, action) ->
                val active = isActive(id)
                val card = TextView(context).apply {
                    tag = "$tagPrefix-$id"
                    text = label
                    textSize = 14f
                    gravity = Gravity.CENTER
                    includeFontPadding = false
                    isSingleLine = true
                    setTextColor(if (active) palette.accent else palette.text)
                    val glyphColor = currentTextColor
                    val glyph = object : android.graphics.drawable.ShapeDrawable() {
                        override fun draw(canvas: android.graphics.Canvas) {
                            this.paint.color = glyphColor
                            ImeIcons.tool(canvas, this.paint, id, bounds.exactCenterX(), bounds.exactCenterY(), bounds.width().toFloat())
                        }
                    }.apply { setBounds(0, 0, dp(22), dp(22)) }
                    setCompoundDrawables(null, glyph, null, null)
                    compoundDrawablePadding = dp(4)
                    setAutoSizeTextTypeUniformWithConfiguration(9, 14, 1, TypedValue.COMPLEX_UNIT_SP)
                    setTypeface(Typeface.DEFAULT, if (active) Typeface.BOLD else Typeface.NORMAL)
                    isSelected = active
                    isFocusable = true
                    isClickable = true
                    contentDescription = "$label，${if (active) "已选中" else "点击切换"}"
                    background = GradientDrawable().apply {
                        cornerRadius = dp(14).toFloat()
                        setColor(if (active) (palette.accent and 0x00ffffff) or 0x22000000 else palette.key)
                    }
                    setOnClickListener { if (!ImeMotionGate.blocked(this@ImeToolPager) && isAttachedToWindow && isShown) action() }
                }
                row.addView(FrameLayout(context).apply {
                    addView(card, FrameLayout.LayoutParams(dp(IME_TILE_DP), dp(IME_TILE_DP), Gravity.CENTER))
                }, LayoutParams(dp(IME_TILE_DP + ImeKeyGeometry.TILE_GAP_DP), LayoutParams.MATCH_PARENT))
            }
            repeat(4 - rowItems.size) {
                row.addView(FrameLayout(context), LayoutParams(dp(IME_TILE_DP + ImeKeyGeometry.TILE_GAP_DP), LayoutParams.MATCH_PARENT))
            }
            grid.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, dp(IME_TILE_DP + ImeKeyGeometry.TILE_GAP_DP)))
        }
        return grid
    }

    private fun selectKeyboardChoice(choice: String) {
        val service = context as? OpenLessImeService ?: return
        closeToolsAndResetTab()
        service.selectKeyboardChoice(choice)
    }

    private fun selectKeyboardForm(form: ImeKeyboardForm) {
        val host = hostPanel()
        closeToolsAndResetTab()
        context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE).edit()
            .putString("ime_keyboard_form", form.name).apply()
        host?.setKeyboardForm(form)
    }

    private fun closeToolsAndResetTab() {
        hostPanel()?.closeTransientUi()
        if (selectedTab != 0) selectTab(0)
    }

    private fun hostPanel(): ImeTypingPanel? {
        var node: android.view.ViewParent? = parent
        while (node is View) {
            if (node is ImeTypingPanel) return node
            node = node.parent
        }
        return null
    }

    /** Keep all categories and common-function overflow in one carousel. */
    private fun rebuildPages() {
        pageAnimator?.cancel(); pageAnimator = null
        pages.removeAllViews()
        created.clear()
        repeat(pageCount) {
            pages.addView(FrameLayout(context), LayoutParams(0, LayoutParams.MATCH_PARENT))
        }
        indicators.invalidate()
    }

    private fun ensurePage(index: Int) {
        if (index !in 0 until pageCount || !created.add(index)) return
        val cols = columns
        val cap = capacity
        val viewport = pages.getChildAt(index) as FrameLayout
        if (index >= commonPageCount) {
            viewport.addView(if (index == commonPageCount) buildInputModes() else buildKeyboardModes(),
                FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
            return
        }
        val page = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
            tag = "ime-tool-page-$index"
            setPadding(dp(IME_PAGE_PADDING_DP), dp(4), dp(IME_PAGE_PADDING_DP), dp(4))
        }
        viewport.addView(page, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        repeat(2) { rowIndex ->
            page.addView(LinearLayout(context).apply {
                gravity = Gravity.CENTER
                repeat(cols) { column ->
                    addView(FrameLayout(context).apply {
                        val item = index * cap + rowIndex * cols + column
                        if (item < itemCount) addView(styleTile(createItem(item)),
                            FrameLayout.LayoutParams(dp(IME_TILE_DP), dp(IME_TILE_DP), Gravity.CENTER))
                    }, LayoutParams(dp(IME_TILE_DP + ImeKeyGeometry.TILE_GAP_DP), LayoutParams.MATCH_PARENT))
                }
            }, LayoutParams(LayoutParams.MATCH_PARENT, dp(IME_TILE_DP + ImeKeyGeometry.TILE_GAP_DP)))
        }
        fun viewCount(view: View): Long = 1L + if (view is ViewGroup)
            (0 until view.childCount).sumOf { viewCount(view.getChildAt(it)) } else 0L
        trace?.record(ImeUiTrace.Event.VIEW_CREATE, viewCount(page))
    }

    private fun styleTile(item: View): View {
        // Round white card on the grey panel surface; keep the caller's icon + label children.
        item.background = GradientDrawable().apply {
            cornerRadius = dp(16).toFloat()
            setColor(if (palette.dark) palette.key else Color.WHITE)
        }
        item.elevation = 0f
        (item as? ViewGroup)?.let { group ->
            for (childIndex in 0 until group.childCount) {
                val child = group.getChildAt(childIndex)
                if (child is TextView) {
                    child.setTextColor(palette.secondaryText)
                    child.includeFontPadding = false
                    child.gravity = Gravity.CENTER
                }
            }
        }
        return item
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val pageWidth = View.MeasureSpec.getSize(widthMeasureSpec)
        val gap = dp(ImeKeyGeometry.TILE_GAP_DP)
        val chromeHeight = (if (sharedHeader) 0 else dp(IME_TOOLBAR_ROW_DP)) + dp(24)
        val availableWidth = (pageWidth - 2 * dp(IME_PAGE_PADDING_DP)).coerceAtLeast(1)
        val availableHeight = (View.MeasureSpec.getSize(heightMeasureSpec) - chromeHeight - 2 * dp(4)).coerceAtLeast(1)
        val pitch = minOf(dp(IME_TILE_DP) + gap, availableWidth / columns, availableHeight / 2).coerceAtLeast(1)
        val side = (pitch - gap).coerceAtLeast(1)
        for (index in 0 until pages.childCount) {
            val viewport = pages.getChildAt(index) as FrameLayout
            viewport.layoutParams.width = pageWidth
            val page = viewport.getChildAt(0) as? LinearLayout ?: continue
            repeat(page.childCount) { rowIndex ->
                val row = page.getChildAt(rowIndex) as LinearLayout
                row.layoutParams.height = pitch
                repeat(row.childCount) { column ->
                    val slot = row.getChildAt(column) as FrameLayout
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
        // Snap synchronously to the new page pitch so the viewport never
        // sits at the old width's offset after a resize.
        scroll.scrollTo(selectedPage * w, 0)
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
        selectedTab = when {
            next < commonPageCount -> 0
            next == commonPageCount -> 1
            else -> 2
        }
        paintTabs(if (palette.dark) palette.key else Color.WHITE)
        // Re-read the active input choice and form when returning to the menu.
        for (optionPage in commonPageCount until pageCount) {
            (pages.getChildAt(optionPage) as FrameLayout).removeAllViews()
            created.remove(optionPage)
        }
        // Prepare every crossed page so long swipes and tab jumps never expose an empty viewport.
        repeat(pageCount) { ensurePage(it) }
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
        indicators.contentDescription = "${tabLabels[selectedTab]}，第 ${selectedPage + 1} 页，共 $pageCount 页"
        indicators.invalidate()
    }

    override fun onDetachedFromWindow() {
        pageAnimator?.cancel(); pageAnimator = null; gatedStream = false; touchActive = false
        tracker?.recycle(); tracker = null
        super.onDetachedFromWindow()
    }
}
