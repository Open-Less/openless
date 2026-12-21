package com.openless.app

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.DashPathEffect
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PointF
import android.graphics.RectF
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.LinearLayout
import android.widget.TextView
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min

/**
 * Pure geometry for the single-card OCR result view.
 *
 * OCR blocks carry pixel bounds inside the recognised bitmap. The view draws
 * the original photo fit-centred in its own bounds and maps every block box
 * into view coordinates so a tap or a rubber-band drag hits the same region
 * the user sees. Blocks with degenerate bounds (a loader that omitted them)
 * get a stable synthetic box instead of becoming untouchable.
 */
internal object ImeOcrSelectionGeometry {
    fun fitCenter(
        imageWidth: Int,
        imageHeight: Int,
        left: Float = 0f,
        top: Float = 0f,
        width: Float = 0f,
        height: Float = 0f,
    ): RectF {
        if (imageWidth <= 0 || imageHeight <= 0 || width <= 0f || height <= 0f) return RectF()
        val scale = min(width / imageWidth.toFloat(), height / imageHeight.toFloat())
        val drawnWidth = imageWidth * scale
        val drawnHeight = imageHeight * scale
        val x = left + (width - drawnWidth) / 2f
        val y = top + (height - drawnHeight) / 2f
        return RectF(x, y, x + drawnWidth, y + drawnHeight)
    }

    /** Pixel-space boxes for [blocks] in [imageWidth] x [imageHeight]. */
    fun resolvedBoxes(blocks: List<ImeOcrBlock>, imageWidth: Int, imageHeight: Int): List<RectF> {
        val width = imageWidth.toFloat().coerceAtLeast(1f)
        val height = imageHeight.toFloat().coerceAtLeast(1f)
        return blocks.mapIndexed { index, block ->
            val left = block.effectiveLeft.coerceIn(0f, width)
            val top = block.effectiveTop.coerceIn(0f, height)
            val right = block.effectiveRight.coerceIn(0f, width)
            val bottom = block.effectiveBottom.coerceIn(0f, height)
            if (right - left > .5f && bottom - top > .5f) {
                RectF(left, top, right, bottom)
            } else {
                syntheticBox(index, blocks.size, width, height)
            }
        }
    }

    /** Boxes in view coordinates for the current fit-centre image rectangle. */
    fun viewBoxes(
        pixelBoxes: List<RectF>,
        imageRect: RectF,
        imageWidth: Int,
        imageHeight: Int,
    ): List<RectF> {
        if (imageWidth <= 0 || imageHeight <= 0 || imageRect.isEmpty) return emptyList()
        val sx = imageRect.width() / imageWidth.toFloat()
        val sy = imageRect.height() / imageHeight.toFloat()
        return pixelBoxes.map { box ->
            RectF(
                imageRect.left + box.left * sx,
                imageRect.top + box.top * sy,
                imageRect.left + box.right * sx,
                imageRect.top + box.bottom * sy,
            )
        }
    }

    /**
     * Height for the full-width result selector so the captured photo is shown
     * at its exact aspect ratio, bounded by maxHeight (wide photos stay at
     * their natural shorter height).
     */
    fun selectorHeight(imageWidth: Int, imageHeight: Int, maxWidth: Int, maxHeight: Int): Int {
        if (imageWidth <= 0 || imageHeight <= 0 || maxWidth <= 0) return maxHeight.coerceAtLeast(1)
        val natural = kotlin.math.round(maxWidth.toFloat() * imageHeight / imageWidth).toInt()
        return natural.coerceIn(1, maxHeight.coerceAtLeast(1))
    }

    /** Last (top-most) block under a view point, or null. */
    fun blockAt(boxes: List<RectF>, x: Float, y: Float): Int? {
        for (index in boxes.indices.reversed()) {
            if (boxes[index].contains(x, y)) return index
        }
        return null
    }

    /** Every block touched by a positive-area rubber-band rectangle. */
    fun blocksInRect(boxes: List<RectF>, rubber: RectF): Set<Int> {
        if (rubber.width() <= 0f || rubber.height() <= 0f) return emptySet()
        val hits = mutableSetOf<Int>()
        boxes.forEachIndexed { index, box ->
            val overlapLeft = max(box.left, rubber.left)
            val overlapRight = min(box.right, rubber.right)
            val overlapTop = max(box.top, rubber.top)
            val overlapBottom = min(box.bottom, rubber.bottom)
            if (overlapRight > overlapLeft && overlapBottom > overlapTop) hits.add(index)
        }
        return hits
    }

    /** Pixel-space quads for [blocks]: the real tilted cornerPoints when valid, else the clamped/synthetic box. */
    fun resolvedQuads(blocks: List<ImeOcrBlock>, imageWidth: Int, imageHeight: Int): List<ImeOcrQuad> {
        val boxes = resolvedBoxes(blocks, imageWidth, imageHeight)
        val width = imageWidth.toFloat().coerceAtLeast(1f)
        val height = imageHeight.toFloat().coerceAtLeast(1f)
        return blocks.mapIndexed { index, block ->
            val validQuad = block.quad?.takeIf { it.isValid() }
            val clippedQuad = validQuad?.clamped(width, height)
                ?.takeIf { it.isValid() && it.width > .5f && it.height > .5f }
            clippedQuad ?: ImeOcrQuad.fromRect(boxes[index].left, boxes[index].top, boxes[index].right, boxes[index].bottom)
        }
    }

    /** Maps pixel-space quads into the view's fit-centred image rectangle. */
    fun viewQuads(
        pixelQuads: List<ImeOcrQuad>,
        imageRect: RectF,
        imageWidth: Int,
        imageHeight: Int,
    ): List<ImeOcrQuad> {
        if (imageWidth <= 0 || imageHeight <= 0 || imageRect.isEmpty) return emptyList()
        val sx = imageRect.width() / imageWidth.toFloat()
        val sy = imageRect.height() / imageHeight.toFloat()
        fun map(point: ImeOcrPoint) = ImeOcrPoint(
            imageRect.left + point.x * sx,
            imageRect.top + point.y * sy,
        )
        return pixelQuads.map { quad ->
            ImeOcrQuad(map(quad.topLeft), map(quad.topRight), map(quad.bottomRight), map(quad.bottomLeft))
        }
    }

    fun quadBounds(quad: ImeOcrQuad): RectF = RectF(quad.left, quad.top, quad.right, quad.bottom)

    /** Even-odd point-in-polygon test, accurate for tilted OCR quads. */
    fun polygonContains(quad: ImeOcrQuad, x: Float, y: Float): Boolean {
        val pts = quad.points
        var inside = false
        var j = pts.size - 1
        for (i in pts.indices) {
            val pi = pts[i]
            val pj = pts[j]
            val crosses = ((pi.y > y) != (pj.y > y)) &&
                (x < (pj.x - pi.x) * (y - pi.y) / ((pj.y - pi.y).takeIf { abs(it) > 1e-6f } ?: 1e-6f) + pi.x)
            if (crosses) inside = !inside
            j = i
        }
        return inside
    }

    /** Top-most (last drawn) quad containing a view point. */
    fun blockAtPolygon(quads: List<ImeOcrQuad>, x: Float, y: Float): Int? {
        for (index in quads.indices.reversed()) {
            if (polygonContains(quads[index], x, y)) return index
        }
        return null
    }

    /** Every quad intersecting a positive-area rubber-band rectangle. */
    fun blocksInPolygons(quads: List<ImeOcrQuad>, rubber: RectF): Set<Int> {
        if (rubber.width() <= 0f || rubber.height() <= 0f) return emptySet()
        val hits = mutableSetOf<Int>()
        quads.forEachIndexed { index, quad ->
            if (polygonIntersectsRect(quad, rubber)) hits.add(index)
        }
        return hits
    }

    internal fun polygonIntersectsRect(quad: ImeOcrQuad, rect: RectF): Boolean {
        val points = quad.points
        // 1. Any quad corner inside the rubber band.
        for (point in points) {
            if (point.x >= rect.left && point.x <= rect.right && point.y >= rect.top && point.y <= rect.bottom) {
                return true
            }
        }
        // 2. Any rubber-band corner inside the quad.
        if (polygonContains(quad, rect.left, rect.top) ||
            polygonContains(quad, rect.right, rect.top) ||
            polygonContains(quad, rect.right, rect.bottom) ||
            polygonContains(quad, rect.left, rect.bottom)
        ) return true
        // 3. Any edge crossing between the quad and the rubber band.
        val rectPoints = listOf(
            PointF(rect.left, rect.top), PointF(rect.right, rect.top),
            PointF(rect.right, rect.bottom), PointF(rect.left, rect.bottom),
        )
        for (i in points.indices) {
            val a = points[i]
            val b = points[(i + 1) % points.size]
            for (j in rectPoints.indices) {
                val c = rectPoints[j]
                val d = rectPoints[(j + 1) % rectPoints.size]
                if (segmentsIntersect(a, b, ImeOcrPoint(c.x, c.y), ImeOcrPoint(d.x, d.y))) return true
            }
        }
        return false
    }

    private fun cross(a: ImeOcrPoint, b: ImeOcrPoint, c: ImeOcrPoint): Float =
        (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)

    private fun onSegment(a: ImeOcrPoint, b: ImeOcrPoint, p: ImeOcrPoint): Boolean =
        p.x >= min(a.x, b.x) - 1e-4f && p.x <= max(a.x, b.x) + 1e-4f &&
            p.y >= min(a.y, b.y) - 1e-4f && p.y <= max(a.y, b.y) + 1e-4f

    private fun segmentsIntersect(a: ImeOcrPoint, b: ImeOcrPoint, c: ImeOcrPoint, d: ImeOcrPoint): Boolean {
        val d1 = cross(c, d, a)
        val d2 = cross(c, d, b)
        val d3 = cross(a, b, c)
        val d4 = cross(a, b, d)
        if (((d1 > 0f && d2 < 0f) || (d1 < 0f && d2 > 0f)) &&
            ((d3 > 0f && d4 < 0f) || (d3 < 0f && d4 > 0f))) return true
        if (abs(d1) < 1e-4f && onSegment(c, d, a)) return true
        if (abs(d2) < 1e-4f && onSegment(c, d, b)) return true
        if (abs(d3) < 1e-4f && onSegment(a, b, c)) return true
        if (abs(d4) < 1e-4f && onSegment(a, b, d)) return true
        return false
    }

    private fun syntheticBox(index: Int, count: Int, width: Float, height: Float): RectF {
        val total = max(1, count)
        val margin = width * .08f
        val available = height * .84f
        val slot = available / total
        val lineHeight = min(slot * .72f, height * .12f).coerceAtLeast(1f)
        val top = height * .08f + slot * index + max(0f, (slot - lineHeight) / 2f)
        val bottom = min(height * .92f, top + lineHeight)
        return RectF(margin, top, width - margin, max(top + 1f, bottom))
    }
}

/**
 * Original captured photo with OCR bounding boxes drawn on top.
 *
 * Interaction:
 * - tap a box toggles that block (so one mis-selected line can be removed);
 * - press and drag draws a rubber-band rectangle; every block it touches is
 *   ADDED to the current selection (never clears earlier drag picks), which
 *   supports scattered multi-region selection across the photo.
 * Tilted ML Kit lines are drawn and hit-tested as real polygons.
 */
internal class ImeOcrImageSelectionView(
    context: Context,
    private val palette: ImePalette,
) : View(context) {
    var onSelectionChanged: (() -> Unit)? = null

    private var bitmap: Bitmap? = null
    private var pixelBoxes: List<RectF> = emptyList()
    private var pixelQuads: List<ImeOcrQuad> = emptyList()
    private var blockTexts: List<String> = emptyList()
    private var boxes: List<RectF> = emptyList()
    private var quads: List<ImeOcrQuad> = emptyList()
    private var imageRect = RectF()
    private var model: ImeOcrSelection? = null

    private val density = resources.displayMetrics.density
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val boxFill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val boxStroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeJoin = Paint.Join.ROUND
        strokeCap = Paint.Cap.ROUND
    }
    private val rubberFill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val rubberStroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        pathEffect = DashPathEffect(floatArrayOf(7f * density, 5f * density), 0f)
    }
    private val labelPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        color = Color.WHITE
        textAlign = Paint.Align.CENTER
        setShadowLayer(2f * density, 0f, 1f * density, 0xCC000000.toInt())
    }
    private val badgeFill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val badgeStroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
        color = Color.WHITE
    }

    private var downX = 0f
    private var downY = 0f
    private var dragging = false
    private var pressBlock: Int? = null
    private var rubber: RectF? = null

    init {
        background = GradientDrawable().apply {
            cornerRadius = 16f * density
            setColor(0xFF111111.toInt())
        }
        clipToOutline = true
        tag = "ime-ocr-image-selector"
        contentDescription = "OCR 原图选择区域"
        isFocusable = true
    }

    val selection: ImeOcrSelection? get() = model

    fun setContent(bitmap: Bitmap, blocks: List<ImeOcrBlock>, selection: ImeOcrSelection) {
        this.bitmap = bitmap
        this.model = selection
        pixelBoxes = ImeOcrSelectionGeometry.resolvedBoxes(blocks, bitmap.width, bitmap.height)
        pixelQuads = ImeOcrSelectionGeometry.resolvedQuads(blocks, bitmap.width, bitmap.height)
        blockTexts = blocks.map { it.text }
        updateGeometry()
        invalidate()
    }

    fun clear() {
        bitmap = null
        pixelBoxes = emptyList()
        pixelQuads = emptyList()
        blockTexts = emptyList()
        boxes = emptyList()
        quads = emptyList()
        imageRect = RectF()
        model = null
        dragging = false
        pressBlock = null
        rubber = null
        invalidate()
    }

    fun imageRect(): RectF = RectF(imageRect)

    fun blockRect(index: Int): RectF? =
        quads.getOrNull(index)?.let { ImeOcrSelectionGeometry.quadBounds(it) }
            ?: boxes.getOrNull(index)?.let { RectF(it) }

    fun blockAt(x: Float, y: Float): Int? = ImeOcrSelectionGeometry.blockAtPolygon(quads, x, y)

    /**
     * Applies a rubber-band rectangle in view coordinates. Hits are ADDED to
     * the current selection so repeated drags in different areas accumulate;
     * tapping an already-selected block removes it individually.
     */
    fun selectByRect(left: Float, top: Float, right: Float, bottom: Float): Boolean {
        val current = model ?: return false
        val rect = RectF(min(left, right), min(top, bottom), max(left, right), max(top, bottom))
        val hits = ImeOcrSelectionGeometry.blocksInPolygons(quads, rect)
        if (hits.isEmpty()) return false
        for (index in hits) {
            if (index in 0 until current.size) current.setSelected(index, true)
        }
        onSelectionChanged?.invoke()
        invalidate()
        return true
    }

    /** Toggles one block by index and notifies the host (tap seam). */
    fun toggleBlock(index: Int): Boolean {
        val current = model ?: return false
        if (index !in 0 until current.size) return false
        val selected = current.toggle(index)
        onSelectionChanged?.invoke()
        invalidate()
        return selected
    }

    /** Adds blocks whose centre lies inside [rect] to the selection (convenience seam). */
    fun selectCentersInRect(left: Float, top: Float, right: Float, bottom: Float): Int {
        val current = model ?: return 0
        val rect = RectF(min(left, right), min(top, bottom), max(left, right), max(top, bottom))
        var changed = 0
        for (index in quads.indices) {
            if (index >= current.size) break
            val quad = quads[index]
            val centerX = (quad.left + quad.right) / 2f
            val centerY = (quad.top + quad.bottom) / 2f
            if (rect.contains(centerX, centerY) && !current.isSelected(index)) {
                current.setSelected(index, true)
                changed++
            }
        }
        onSelectionChanged?.invoke()
        invalidate()
        return changed
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        updateGeometry()
    }

    private fun updateGeometry() {
        val source = bitmap ?: return
        imageRect = ImeOcrSelectionGeometry.fitCenter(
            source.width, source.height, 0f, 0f, width.toFloat(), height.toFloat(),
        )
        boxes = ImeOcrSelectionGeometry.viewBoxes(pixelBoxes, imageRect, source.width, source.height)
        quads = ImeOcrSelectionGeometry.viewQuads(pixelQuads, imageRect, source.width, source.height)
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val source = bitmap
        if (source != null && !imageRect.isEmpty) {
            canvas.drawBitmap(source, null, imageRect, bitmapPaint)
        }
        val current = model
        quads.forEachIndexed { index, quad ->
            val selected = current?.isSelected(index) == true
            val bounds = ImeOcrSelectionGeometry.quadBounds(quad)
            val path = quadPath(quad)
            // Translucent text boxes sit directly on each OCR block region.
            // Unselected: dark scrim + thin white border (readable on bright
            // photos); selected: saturated accent wash + stronger border
            // + check badge, Immich-style.
            boxFill.color = if (selected) alpha(palette.accent, 104) else 0x66111111
            canvas.drawPath(path, boxFill)
            boxStroke.color = if (selected) palette.accent else alpha(0xFFFFFFFF.toInt(), 225)
            boxStroke.strokeWidth = if (selected) 2.75f * density else 1.25f * density
            canvas.drawPath(path, boxStroke)
            drawBlockLabel(canvas, blockTexts.getOrNull(index).orEmpty(), quad, selected)
            if (selected) drawCheckBadge(canvas, bounds)
        }
        rubber?.let { rect ->
            rubberFill.color = alpha(palette.accent, 58)
            canvas.drawRoundRect(rect, 6f * density, 6f * density, rubberFill)
            rubberStroke.color = palette.accent
            rubberStroke.strokeWidth = 2f * density
            canvas.drawRoundRect(rect, 6f * density, 6f * density, rubberStroke)
        }
    }

    private fun quadPath(quad: ImeOcrQuad): Path =
        Path().apply {
            moveTo(quad.topLeft.x, quad.topLeft.y)
            lineTo(quad.topRight.x, quad.topRight.y)
            lineTo(quad.bottomRight.x, quad.bottomRight.y)
            lineTo(quad.bottomLeft.x, quad.bottomLeft.y)
            close()
        }

    /**
     * Draws the full block label rotated with the quad's top edge and scaled
     * down to fit the polygon's real width/height, so a short box never clips
     * the last glyph (e.g. "dl" showing only "d") and tilted lines follow
     * their actual angle instead of sitting horizontally over the photo.
     */
    private fun drawBlockLabel(canvas: Canvas, text: String, quad: ImeOcrQuad, selected: Boolean) {
        if (text.isEmpty()) return
        val topLength = hypot(
            (quad.topRight.x - quad.topLeft.x).toDouble(),
            (quad.topRight.y - quad.topLeft.y).toDouble(),
        ).toFloat()
        val bottomLength = hypot(
            (quad.bottomRight.x - quad.bottomLeft.x).toDouble(),
            (quad.bottomRight.y - quad.bottomLeft.y).toDouble(),
        ).toFloat()
        val leftHeight = hypot(
            (quad.bottomLeft.x - quad.topLeft.x).toDouble(),
            (quad.bottomLeft.y - quad.topLeft.y).toDouble(),
        ).toFloat()
        val rightHeight = hypot(
            (quad.bottomRight.x - quad.topRight.x).toDouble(),
            (quad.bottomRight.y - quad.topRight.y).toDouble(),
        ).toFloat()
        val availableWidth = ((topLength + bottomLength) / 2f - 4f * density).coerceAtLeast(0f)
        val availableHeight = (leftHeight + rightHeight) / 2f
        if (availableWidth <= 3f || availableHeight <= 7f * density) return
        labelPaint.textSize = (availableHeight * .62f).coerceIn(8f * density, 22f * density)
        val measured = labelPaint.measureText(text).coerceAtLeast(.01f)
        if (measured > availableWidth) {
            labelPaint.textSize = (labelPaint.textSize * availableWidth / measured).coerceAtLeast(4f * density)
        }
        val angle = Math.toDegrees(
            atan2(
                (quad.topRight.y - quad.topLeft.y).toDouble(),
                (quad.topRight.x - quad.topLeft.x).toDouble(),
            ),
        ).toFloat()
        val cx = (quad.topLeft.x + quad.topRight.x + quad.bottomRight.x + quad.bottomLeft.x) / 4f
        val cy = (quad.topLeft.y + quad.topRight.y + quad.bottomRight.y + quad.bottomLeft.y) / 4f
        labelPaint.color = if (selected) Color.WHITE else alpha(0xFFFFFFFF.toInt(), 240)
        val metrics = labelPaint.fontMetrics
        val baseline = -(metrics.ascent + metrics.descent) / 2f
        canvas.save()
        canvas.translate(cx, cy)
        canvas.rotate(angle)
        canvas.drawText(text, 0f, baseline, labelPaint)
        canvas.restore()
    }

    private fun drawCheckBadge(canvas: Canvas, box: RectF) {
        val radius = 7.5f * density
        if (box.width() < radius * 2.4f || box.height() < radius * 2.4f) return
        val cx = box.right - radius - 2f * density
        val cy = box.top + radius + 2f * density
        badgeFill.color = palette.accent
        canvas.drawCircle(cx, cy, radius, badgeFill)
        badgeStroke.strokeWidth = 1.6f * density
        val path = Path().apply {
            moveTo(cx - radius * .42f, cy + radius * .02f)
            lineTo(cx - radius * .10f, cy + radius * .34f)
            lineTo(cx + radius * .46f, cy - radius * .34f)
        }
        canvas.drawPath(path, badgeStroke)
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (model == null || bitmap == null) return false
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                downX = event.x
                downY = event.y
                dragging = false
                rubber = null
                pressBlock = blockAt(event.x, event.y)
                parent?.requestDisallowInterceptTouchEvent(true)
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val dx = event.x - downX
                val dy = event.y - downY
                if (!dragging && dx * dx + dy * dy > touchSlop.toFloat() * touchSlop.toFloat()) {
                    dragging = true
                    pressBlock = null
                }
                if (dragging) {
                    rubber = normalizedRect(downX, downY, event.x, event.y)
                    invalidate()
                }
                return true
            }
            MotionEvent.ACTION_UP -> {
                parent?.requestDisallowInterceptTouchEvent(false)
                if (dragging) {
                    val rect = rubber
                    dragging = false
                    rubber = null
                    if (rect != null && rect.width() > 0f && rect.height() > 0f) {
                        selectByRect(rect.left, rect.top, rect.right, rect.bottom)
                    } else {
                        invalidate()
                    }
                    pressBlock = null
                    return true
                }
                val hit = pressBlock
                pressBlock = null
                if (hit != null && hit in 0 until (model?.size ?: 0)) {
                    toggleBlock(hit)
                    performClick()
                }
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                parent?.requestDisallowInterceptTouchEvent(false)
                dragging = false
                pressBlock = null
                rubber = null
                invalidate()
                return true
            }
        }
        return super.onTouchEvent(event)
    }

    override fun performClick(): Boolean {
        super.performClick()
        return true
    }

    private fun normalizedRect(x1: Float, y1: Float, x2: Float, y2: Float): RectF =
        RectF(min(x1, x2), min(y1, y2), max(x1, x2), max(y1, y2))

    private fun alpha(color: Int, value: Int): Int = (color and 0x00FFFFFF) or ((value and 0xFF) shl 24)
}

/**
 * Single-screen Immich-style result strip shared by the floating capture
 * card: the original photo stays on screen with translucent OCR text boxes
 * overlaid at their exact coordinates, a one-line selection summary, the
 * selected-text preview, and a concise bottom row of 「润色」「直接上屏」
 * (「取消」 is shown when the host passes [onCancel]). 「重拍」 lives in the
 * summary row as a small chip so the bottom action row stays uncluttered.
 */
internal class ImeOcrResultPanel(
    context: Context,
    private val palette: ImePalette,
    private val englishUi: Boolean,
    private val onRetake: () -> Unit,
    private val onInsert: (text: String, polish: Boolean) -> Unit,
    private val onNotice: (String) -> Unit = {},
    private val onCancel: (() -> Unit)? = null,
    private val onInsertWithLayout: ((text: String, polished: Boolean, layout: ImeOcrLayout) -> Unit)? = null,
) : LinearLayout(context) {
    val selector = ImeOcrImageSelectionView(context, palette)

    private val summary = TextView(context).apply {
        tag = "ime-ocr-summary"
        textSize = 13f
        setTextColor(palette.secondaryText)
        gravity = Gravity.CENTER_VERTICAL or Gravity.START
    }
    private val retake = actionChip(ui("重拍", "Retake"), "ime-ocr-retake") { onRetake() }
    private val selectAll = actionChip(ui("全选", "Select all"), "ime-ocr-select-all") { toggleSelectAll() }
    private val preview = TextView(context).apply {
        tag = "ime-ocr-selection-preview"
        textSize = 13f
        setTextColor(palette.text)
        gravity = Gravity.CENTER_VERTICAL or Gravity.START
        maxLines = 3
        ellipsize = TextUtils.TruncateAt.END
        setPadding(dp(10), dp(4), dp(10), dp(4))
        minHeight = dp(52)
        background = GradientDrawable().apply {
            cornerRadius = dp(10).toFloat()
            setColor(palette.key)
            setStroke(dp(1).coerceAtLeast(1), palette.separator)
        }
    }
    private val polishButton = actionButton(ui("润色", "Polish"), "ime-ocr-polish", primary = false) {
        insertSelected(polished = true)
    }
    private val insertButton = actionButton(ui("直接上屏", "Insert"), "ime-ocr-insert", primary = true) {
        insertSelected(polished = false)
    }
    private val cancelButton = onCancel?.let { callback ->
        actionButton(ui("取消", "Cancel"), "ime-ocr-cancel", primary = false, alwaysEnabled = true) { callback() }
    }

    private var selection: ImeOcrSelection? = null
    private var busy = false

    init {
        orientation = VERTICAL
        tag = "ime-ocr-result-panel"
        selector.onSelectionChanged = { refresh() }
        addView(selector, LayoutParams(-1, dp(SELECTOR_HEIGHT_DP)))
        val summaryRow = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        summaryRow.addView(summary, LayoutParams(0, dp(30), 1f))
        summaryRow.addView(retake, LayoutParams(-2, dp(30)).apply { marginStart = dp(4) })
        summaryRow.addView(selectAll, LayoutParams(-2, dp(30)).apply { marginStart = dp(4) })
        addView(summaryRow, LayoutParams(-1, dp(30)))
        addView(preview, LayoutParams(-1, dp(58)).apply { topMargin = dp(2) })
        val actions = LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        // Bottom row: concise「润色」「直接上屏」「取消」. Without an onCancel
        // callback (legacy keyboard popup host) only the two insert actions
        // are shown and the popup keeps its own close control.
        actions.addView(polishButton, LayoutParams(0, dp(46), 1f).apply { marginEnd = dp(6) })
        actions.addView(insertButton, LayoutParams(0, dp(46), 1.15f).apply {
            marginEnd = if (cancelButton != null) dp(6) else 0
        })
        cancelButton?.let { actions.addView(it, LayoutParams(0, dp(46), .95f)) }
        addView(actions, LayoutParams(-1, dp(50)).apply { topMargin = dp(6) })
        refresh()
    }

    val currentSelection: ImeOcrSelection? get() = selection

    fun show(bitmap: Bitmap, blocks: List<ImeOcrBlock>) {
        val ordered = ImeOcrBlock.ordered(blocks)
        val model = ImeOcrSelection(
            ordered,
            initiallySelected = true,
            imageWidth = bitmap.width,
            imageHeight = bitmap.height,
        )
        selection = model
        applySelectorHeight(bitmap)
        selector.setContent(bitmap, ordered, model)
        refresh()
    }

    fun clear() {
        selector.clear()
        selection = null
        busy = false
        polishButton.text = ui("润色", "Polish")
        refresh()
    }

    fun setBusy(value: Boolean, polishing: Boolean = false) {
        busy = value
        polishButton.text = if (value && polishing) ui("润色中…", "Polishing…")
        else ui("润色", "Polish")
        refresh()
    }

    /**
     * Sizes the selector to the captured photo's exact aspect ratio (bounded
     * vertically) so the photo is not letterboxed inside an arbitrary fixed
     * 232dp strip, keeping overlay box coordinates visually exact.
     */
    private fun applySelectorHeight(bitmap: Bitmap) {
        val metrics = resources.displayMetrics
        val maxCardWidth = minOf((metrics.widthPixels * .92f).toInt(), dp(520)).coerceAtLeast(1)
        val maxWidth = (maxCardWidth - dp(32)).coerceAtLeast(1)
        val maxHeight = (metrics.heightPixels * .56f).toInt().coerceAtLeast(dp(180))
        val height = ImeOcrSelectionGeometry.selectorHeight(bitmap.width, bitmap.height, maxWidth, maxHeight)
        val params = selector.layoutParams as? LayoutParams
        if (params == null) {
            selector.layoutParams = LayoutParams(-1, height)
        } else if (params.height != height) {
            params.height = height
            selector.layoutParams = params
        }
    }

    fun toggleSelectAll() {
        val current = selection ?: return
        val selectEverything = current.selectedCount != current.size
        current.selectAll(selectEverything)
        selector.invalidate()
        refresh()
    }

    fun refresh() {
        val current = selection
        val count = current?.selectedCount ?: 0
        val total = current?.size ?: 0
        summary.text = when {
            current == null || total == 0 -> ui("未识别到文字，请重拍", "No text found. Retake.")
            else -> ui("已识别 $total 段 · 已选 $count 段", "$total blocks · $count selected")
        }
        val text = current?.text().orEmpty()
        preview.text = if (text.isBlank()) {
            ui("点选或按住拖拽框选要上屏的文字", "Tap or drag over text to select")
        } else {
            ImeGraphemeText.preview(text, PREVIEW_GRAPHEMES, collapseWhitespace = false)
        }
        preview.alpha = if (text.isBlank()) .55f else 1f
        val canInsert = !busy && current?.canInsert == true
        insertButton.isEnabled = canInsert
        polishButton.isEnabled = canInsert
        insertButton.alpha = if (canInsert) 1f else .45f
        polishButton.alpha = if (canInsert) 1f else .45f
        retake.isEnabled = !busy
        retake.alpha = if (busy) .45f else 1f
        selectAll.isEnabled = !busy && total > 0
        selectAll.alpha = if (!busy && total > 0) 1f else .45f
        selectAll.text = if (total > 0 && count == total) ui("全不选", "Clear") else ui("全选", "Select all")
        // Cancel must always be able to leave the card, even while a polish
        // request is in flight; the host ignores late polish results.
        cancelButton?.let {
            it.isEnabled = true
            it.alpha = 1f
        }
    }

    private fun insertSelected(polished: Boolean) {
        if (busy) return
        val current = selection ?: return
        val layout = current.layout()
        val text = layout.text
        if (text.isBlank()) {
            onNotice(ui("请先点选或拖拽框选要上屏的文字", "Tap or drag to select text first"))
            return
        }
        val withLayout = onInsertWithLayout
        if (withLayout != null) withLayout(text, polished, layout) else onInsert(text, polished)
    }

    private fun actionChip(value: String, id: String, action: () -> Unit) = TextView(context).apply {
        tag = id
        text = value
        textSize = 12f
        gravity = Gravity.CENTER
        setTextColor(palette.accent)
        isFocusable = true
        setPadding(dp(8), 0, dp(8), 0)
        background = RippleDrawable(ColorStateList.valueOf(palette.pressed), GradientDrawable().apply {
            cornerRadius = dp(10).toFloat()
            setColor(palette.key)
        }, null)
        setOnClickListener { if (!busy) action() }
    }

    private fun actionButton(
        value: String,
        id: String,
        primary: Boolean,
        alwaysEnabled: Boolean = false,
        action: () -> Unit,
    ) = TextView(context).apply {
        tag = id
        text = value
        textSize = 14f
        gravity = Gravity.CENTER
        includeFontPadding = false
        isFocusable = true
        setTextColor(if (primary) Color.WHITE else palette.text)
        background = RippleDrawable(ColorStateList.valueOf(palette.pressed), GradientDrawable().apply {
            cornerRadius = dp(12).toFloat()
            setColor(if (primary) palette.accent else palette.key)
            if (!primary) setStroke(dp(1).coerceAtLeast(1), palette.separator)
        }, null)
        setOnClickListener { if (alwaysEnabled || !busy) action() }
    }

    private fun ui(zh: String, en: String) = if (englishUi) en else zh
    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()

    internal companion object {
        const val SELECTOR_HEIGHT_DP = 232
        const val PREVIEW_GRAPHEMES = 240
    }
}
