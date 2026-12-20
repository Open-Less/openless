package com.openless.app

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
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
import android.widget.ScrollView
import android.widget.TextView
import kotlin.math.abs

/** IME-only, viewport-sized pages. Wide surfaces prefer 2 x 8; phones fall back to 2 x 4. */
internal const val IME_TILE_DP = 62
private const val IME_PAGE_PADDING_DP = 10
private const val IME_TOOLBAR_ROW_DP = 44
private const val IME_MIN_WIDE_TILE_DP = 44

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
    internal val createdTileCount get() = created.sumOf { minOf(capacity, itemCount - it * capacity) }
    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private val pages = LinearLayout(context)
    private val indicators = LinearLayout(context)
    // Unmeasured pages keep the compact 2 x 4 contract; wide measurement promotes to 2 x 8.
    private var columns = 4
    private val capacity get() = columns * 2
    internal val pageCount get() = if (itemCount <= 0) 0 else (itemCount + capacity - 1) / capacity
    internal var selectedPage = 0
        private set
    private val tabLabels = listOf("常用功能", "输入方式", "键盘模式")
    private val tabViews = mutableListOf<TextView>()
    private var selectedTab = 0
    private val tabContent = FrameLayout(context).apply {
        tag = "ime-tools-tab-content"
        visibility = GONE
    }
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
            gravity = Gravity.CENTER
        }
        addView(indicators, LayoutParams(LayoutParams.MATCH_PARENT, dp(24)))
        addView(tabContent, LayoutParams(LayoutParams.MATCH_PARENT, 0, 1f))
        rebuildPages()
        showPage(0, false)
    }

    private fun buildHeaderRow(): View = FrameLayout(context).apply {
        tag = "ime-tools-header"
        val circleColor = if (palette.dark) palette.auxiliary else 0xFFE2E4E8.toInt()
        val collapse = object : View(context) {
            private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
            override fun onDraw(canvas: Canvas) {
                paint.style = Paint.Style.STROKE
                paint.strokeWidth = dp(2).coerceAtLeast(1).toFloat()
                paint.strokeCap = Paint.Cap.ROUND
                paint.strokeJoin = Paint.Join.ROUND
                paint.color = palette.text
                val cx = width / 2f
                val cy = height / 2f
                val reach = width * .26f
                val lift = reach * .62f
                canvas.drawLine(cx - reach, cy + lift * .45f, cx, cy - lift * .55f, paint)
                canvas.drawLine(cx, cy - lift * .55f, cx + reach, cy + lift * .45f, paint)
            }
        }.apply {
            tag = "ime-tools-collapse"
            contentDescription = "收起面板"
            isClickable = true
            isFocusable = true
            background = GradientDrawable().apply {
                shape = GradientDrawable.OVAL
                setColor(circleColor)
            }
            setOnClickListener { collapsePanel() }
        }
        addView(collapse, FrameLayout.LayoutParams(dp(32), dp(32), Gravity.START or Gravity.CENTER_VERTICAL).apply {
            marginStart = dp(12)
        })
        val tabs = buildTabs()
        addView(tabs, FrameLayout.LayoutParams(LayoutParams.WRAP_CONTENT, dp(32), Gravity.CENTER))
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
        if (index !in tabLabels.indices || index == selectedTab) return
        selectedTab = index
        paintTabs(if (palette.dark) palette.key else Color.WHITE)
        showTab(index)
    }

    private fun showTab(index: Int) {
        pageAnimator?.cancel(); pageAnimator = null
        gatedStream = false; touchActive = false
        tracker?.recycle(); tracker = null
        tabContent.removeAllViews()
        if (index == 0) {
            tabContent.visibility = GONE
            scroll.visibility = VISIBLE
            indicators.visibility = VISIBLE
            showPage(selectedPage, false)
            requestLayout()
            return
        }
        scroll.visibility = GONE
        indicators.visibility = GONE
        tabContent.addView(
            if (index == 1) buildInputModes() else buildKeyboardModes(),
            FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT),
        )
        tabContent.visibility = VISIBLE
        requestLayout()
    }

    /** 输入方式页：复用服务既有的笔画 / 剪贴板 / 键盘切换入口。 */
    private fun buildInputModes(): View {
        val current = (context as? OpenLessImeService)?.inputMode
        val modes = listOf(
            Triple("stroke", "笔画", OpenLessImeService.InputMode.STROKE),
            Triple("clipboard", "剪贴板", OpenLessImeService.InputMode.CLIPBOARD),
            Triple("english", "键盘", OpenLessImeService.InputMode.ENGLISH),
        )
        val options: List<Triple<String, String, () -> Unit>> = modes.map { (id, label, mode) ->
            Triple(id, label, { selectInputMode(mode) })
        }
        return optionGrid("ime-tools-input", options) { id ->
            modes.any { it.first == id && it.third == current }
        }
    }

    /** 键盘模式页：上方切换键盘方案，下方切换键盘形态。 */
    private fun buildKeyboardModes(): View {
        val selectedChoice = (context as? OpenLessImeService)?.selectedKeyboardChoice()
        val selectedForm = context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            .getString("ime_keyboard_form", null)
            ?.let { name -> ImeKeyboardForm.entries.firstOrNull { it.name == name } }
            ?: ImeKeyboardForm.Normal
        val choices: List<Triple<String, String, () -> Unit>> = ImeKeyboardChoices.all.map { choice ->
            Triple(choice.id, choice.label, { selectKeyboardChoice(choice.id) })
        }
        val forms: List<Triple<String, String, () -> Unit>> = ImeKeyboardForm.entries.map { form ->
            Triple(form.name, form.title, { selectKeyboardForm(form) })
        }
        val column = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(dp(10), dp(6), dp(10), dp(6))
        }
        column.addView(
            optionGrid("ime-tools-keyboard-mode", choices) { it == selectedChoice },
            LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT),
        )
        column.addView(
            optionGrid("ime-tools-keyboard-form", forms) { it == selectedForm.name },
            LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT),
        )
        return ScrollView(context).apply {
            isFillViewport = true
            isVerticalScrollBarEnabled = false
            overScrollMode = View.OVER_SCROLL_NEVER
            addView(column, FrameLayout.LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        }
    }

    private fun optionGrid(
        tagPrefix: String,
        options: List<Triple<String, String, () -> Unit>>,
        isActive: (String) -> Boolean,
    ): LinearLayout {
        val grid = LinearLayout(context).apply {
            orientation = VERTICAL
            gravity = Gravity.CENTER
            setPadding(dp(10), dp(6), dp(10), dp(6))
        }
        options.chunked(3).forEach { rowItems ->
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
                    setTypeface(Typeface.DEFAULT, if (active) Typeface.BOLD else Typeface.NORMAL)
                    isSelected = active
                    isFocusable = true
                    isClickable = true
                    contentDescription = "$label，${if (active) "已选中" else "点击切换"}"
                    background = GradientDrawable().apply {
                        cornerRadius = dp(14).toFloat()
                        setColor(if (active) (palette.accent and 0x00ffffff) or 0x22000000 else palette.key)
                    }
                    setOnClickListener { action() }
                }
                row.addView(card, LayoutParams(0, dp(48), 1f).apply { setMargins(dp(4), dp(4), dp(4), dp(4)) })
            }
            repeat(3 - rowItems.size) {
                row.addView(View(context), LayoutParams(0, 1, 1f))
            }
            grid.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        }
        return grid
    }

    private fun selectInputMode(target: OpenLessImeService.InputMode) {
        val service = context as? OpenLessImeService ?: return
        closeToolsAndResetTab()
        val order = listOf(
            OpenLessImeService.InputMode.STROKE,
            OpenLessImeService.InputMode.CLIPBOARD,
            OpenLessImeService.InputMode.ENGLISH,
        )
        val goal = order.indexOf(target)
        if (goal < 0) return
        var steps = order.size
        while (steps-- > 0) {
            val current = order.indexOf(service.inputMode)
            if (current < 0 || current == goal) break
            service.swipeInputMode(if (goal > current) 1 else -1)
        }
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

    private fun collapsePanel() {
        val root = rootView
        root?.findViewWithTag<View>("ime-toolbar-more")?.let { if (it !== this) { it.performClick(); return } }
        var parent: android.view.ViewParent? = this.parent
        while (parent is View) {
            parent.findViewWithTag<View>("ime-toolbar-more")?.let { if (it !== this) { it.performClick(); return } }
            parent = parent.parent
        }
    }

    /** Rebuild page placeholders and carousel dots after a column breakpoint change. */
    private fun rebuildPages() {
        pageAnimator?.cancel(); pageAnimator = null
        pages.removeAllViews()
        indicators.removeAllViews()
        created.clear()
        val count = pageCount
        repeat(count) {
            // Cheap viewport placeholders only: rows and tiles are created on entry.
            pages.addView(FrameLayout(context), LayoutParams(0, LayoutParams.MATCH_PARENT))
        }
        repeat(count) { index ->
            val active = index == selectedPage
            val dot = FrameLayout(context).apply {
                tag = "ime-tool-page-dot-$index"
                isFocusable = true
                isSelected = active
                contentDescription = "第 ${index + 1} 页，共 $count 页"
                setOnClickListener { showPage(index) }
                addView(View(context).apply {
                    alpha = if (active) 1f else .25f
                    background = GradientDrawable().apply {
                        cornerRadius = dp(3).toFloat()
                        setColor(if (active) palette.accent else palette.secondaryText)
                    }
                }, FrameLayout.LayoutParams(if (active) dp(16) else dp(5), dp(5), Gravity.CENTER))
            }
            indicators.addView(dot, LayoutParams(dp(24), dp(24)))
        }
    }

    private fun ensurePage(index: Int) {
        if (index !in 0 until pageCount || !created.add(index)) return
        val cols = columns
        val cap = capacity
        val viewport = pages.getChildAt(index) as FrameLayout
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
        item.elevation = dp(1).toFloat()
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

    private fun fitsWideGrid(width: Int): Boolean {
        val gap = dp(ImeKeyGeometry.TILE_GAP_DP)
        val available = width - 2 * dp(IME_PAGE_PADDING_DP)
        return available >= 8 * dp(IME_MIN_WIDE_TILE_DP) + 7 * gap
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val pageWidth = View.MeasureSpec.getSize(widthMeasureSpec)
        val desiredColumns = if (fitsWideGrid(pageWidth)) 8 else 4
        if (desiredColumns != columns) {
            columns = desiredColumns
            rebuildPages()
            val maxPage = (pageCount - 1).coerceAtLeast(0)
            selectedPage = selectedPage.coerceIn(0, maxPage)
            ensurePage(selectedPage)
        }
        val gap = dp(ImeKeyGeometry.TILE_GAP_DP)
        val chromeHeight = dp(IME_TOOLBAR_ROW_DP) + dp(24)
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
            val dot = indicators.getChildAt(i)
            dot.isSelected = i == selectedPage
            val marker = (dot as ViewGroup).getChildAt(0)
            marker.alpha = if (i == selectedPage) 1f else .25f
            val markerParams = marker.layoutParams
            val width = dp(if (i == selectedPage) 16 else 5)
            val height = dp(5)
            if (markerParams.width != width || markerParams.height != height) {
                markerParams.width = width
                markerParams.height = height
                marker.layoutParams = markerParams
            }
            (marker.background as? GradientDrawable)?.setColor(
                if (i == selectedPage) palette.accent else palette.secondaryText,
            )
        }
    }

    override fun onDetachedFromWindow() {
        pageAnimator?.cancel(); pageAnimator = null; gatedStream = false; touchActive = false
        tracker?.recycle(); tracker = null
        super.onDetachedFromWindow()
    }
}
