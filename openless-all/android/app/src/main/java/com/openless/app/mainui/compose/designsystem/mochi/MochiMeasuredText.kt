// Copyright 2026, mochi-compose contributors
// SPDX-License-Identifier: Apache-2.0
// Modified by OpenLess: internal label/hint subset of Text.kt and MochiButtonDefaults.kt.
// Use product TextStyle directly; omit Mochi theme, brush selection and crossfade.
package com.openless.app.mainui.compose.designsystem.mochi

import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.foundation.text.modifiers.TextAutoSizeLayoutScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.sp
import kotlin.math.ceil

private const val ButtonTextMinFontScale = 0.80f

@Composable
internal fun MochiMeasuredText(
    text: String,
    style: TextStyle,
    modifier: Modifier = Modifier,
    singleLine: Boolean = true,
) {
    val minFontScale = if (singleLine) ButtonTextMinFontScale else 1f
    val size = style.fontSize
    val autoSize = if (minFontScale < 1f && size.isSp && size.value > 0f) {
        val minFontSize = size * minFontScale.coerceIn(0.3f, 1f)
        remember(minFontSize, size) {
            MochiScaleAutoSize(minFontSize = minFontSize, maxFontSize = size)
        }
    } else {
        null
    }
    BasicText(
        text = text,
        modifier = modifier,
        style = style,
        maxLines = if (singleLine) 1 else Int.MAX_VALUE,
        overflow = if (singleLine) TextOverflow.Ellipsis else TextOverflow.Clip,
        softWrap = !singleLine,
        autoSize = autoSize,
    )
}

// Probe the exact requested size first. StepBased can miss ellipsis overflow in 1.8.
private data class MochiScaleAutoSize(val minFontSize: TextUnit, val maxFontSize: TextUnit) : TextAutoSize {
    override fun TextAutoSizeLayoutScope.getFontSize(constraints: Constraints, text: AnnotatedString): TextUnit {
        if (text.isEmpty() || (!constraints.hasBoundedWidth && !constraints.hasBoundedHeight)) {
            return maxFontSize
        }
        val full = performLayout(constraints, text, maxFontSize)
        if (!full.hasAutoSizeOverflow(constraints)) return maxFontSize

        val maxSp = maxFontSize.value
        val minSp = minFontSize.value.coerceAtMost(maxSp)
        if (maxSp - minSp <= 1e-4f) return maxFontSize

        val minResult = performLayout(constraints, text, minFontSize)
        if (minResult.hasAutoSizeOverflow(constraints)) {
            // Invalidate the cached clip probe so the final layout can ellipsize.
            if (minResult.layoutInput.overflow != TextOverflow.Clip &&
                minResult.layoutInput.overflow != TextOverflow.Visible
            ) {
                performLayout(constraints, text, maxFontSize)
            }
            return minFontSize
        }

        val stepsBelow = ceil((maxSp - minSp) / AutoSizeStepSp).toInt()
        var low = 1
        var high = stepsBelow - 1
        var best = minFontSize
        var lastTested = minFontSize
        while (low <= high) {
            val mid = (low + high) ushr 1
            val candidate = (maxSp - (stepsBelow - mid) * AutoSizeStepSp).coerceAtLeast(minSp).sp
            lastTested = candidate
            if (!performLayout(constraints, text, candidate).hasAutoSizeOverflow(constraints)) {
                best = candidate
                low = mid + 1
            } else {
                high = mid - 1
            }
        }
        if (lastTested != best) {
            performLayout(constraints, text, best)
        }
        return best
    }
}

private fun TextLayoutResult.hasAutoSizeOverflow(constraints: Constraints): Boolean {
    if (didOverflowWidth || didOverflowHeight) return true
    if (constraints.hasBoundedWidth && ceil(multiParagraph.width).toInt() > constraints.maxWidth) return true
    for (line in 0 until lineCount) {
        if (isLineEllipsized(line)) return true
    }
    return false
}

private const val AutoSizeStepSp = 0.5f
