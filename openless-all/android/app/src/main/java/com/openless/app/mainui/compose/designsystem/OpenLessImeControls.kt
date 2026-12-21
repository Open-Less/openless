package com.openless.app.mainui.compose.designsystem

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.withTimeoutOrNull
import com.openless.app.ImeControlContent
import com.openless.app.ImeKeyAction
import com.openless.app.mainui.compose.designsystem.mochi.ActionPalette
import com.openless.app.mainui.compose.designsystem.mochi.KeyboardGlyph
import com.openless.app.mainui.compose.designsystem.mochi.KeyboardSymbol
import com.openless.app.mainui.compose.designsystem.mochi.MochiIconAction
import com.openless.app.mainui.compose.designsystem.mochi.MochiMeasuredText
import com.openless.app.mainui.compose.designsystem.mochi.MochiTextAction

/** Each region has its own Android parent; no screen-sized overlay or editor focus request. */
@Composable
internal fun OpenLessImeControls(model: ImeControlContent, active: () -> Boolean) {
    when (model) {
        is ImeControlContent.Keys -> KeyFaces(model, active)
        is ImeControlContent.Candidates -> CandidateRow(model, active)
        is ImeControlContent.Expanded -> ExpandedChoices(model, active)
        is ImeControlContent.VoiceCancel -> ImeButton(
            "ime-typing-voice-cancel", model.label, active, model::cancel, Modifier.fillMaxSize(),
            enabled = model.enabled, kind = Kind.VoiceCancel,
        )
        is ImeControlContent.Preedit -> key(model.text) {
            Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
                val scroll = rememberScrollState()
                LaunchedEffect(model.text) { scroll.scrollTo(Int.MAX_VALUE) }
                ImeButton("ime-cand-preedit", model.text, active, model.commit,
                    Modifier.weight(1f).fillMaxHeight().horizontalScroll(scroll), enabled = model.enabled)
                ImeButton("ime-preedit-clear", "×", active, model.clear,
                    Modifier.width(44.dp).fillMaxHeight(), description = model.clearLabel,
                    enabled = model.enabled, glyph = KeyboardGlyph.CLEAR)
            }
        }
        is ImeControlContent.Modes -> Row(Modifier.fillMaxSize()) {
            model.labels.forEachIndexed { index, label ->
                ImeButton("ime-mode-$index", label, active, { model.select(index) },
                    Modifier.weight(1f).fillMaxHeight(), selected = index == model.selected,
                    kind = Kind.Mode)
            }
        }
        is ImeControlContent.Brand -> ImeButton(
            "ime-settings", "OpenLess", active, model.settings, Modifier.fillMaxSize(),
            description = "OpenLess 设置 / OpenLess settings", hold = model.keyboardSettings,
            holdLabel = "键盘设置 / Keyboard settings", kind = Kind.Brand, brand = model,
        )
    }
}

// KeyGrid chooses the exact rectangles, including the inset row and constrained
// window height. Use physical placement, not RTL mirroring of QWERTY hit boxes.
@Composable
private fun KeyFaces(model: ImeControlContent.Keys, active: () -> Boolean) {
    val colors = OpenLessTheme.tokens.colors
    Layout(modifier = Modifier.fillMaxSize().background(if (colors.isDark) colors.surface else Color(0xFFDFE2E8)),
        content = {
            model.faces.forEach { face ->
                val spec = face.spec
                key(spec.id) {
                    val glyph = when (spec.action) {
                        ImeKeyAction.Shift -> if (spec.label == "⇪") KeyboardGlyph.CAPS else KeyboardGlyph.SHIFT
                        ImeKeyAction.Backspace -> KeyboardGlyph.BACKSPACE
                        else -> null
                    }
                    val kind = when {
                        spec.action == ImeKeyAction.Enter -> Kind.Return
                        spec.action == ImeKeyAction.Space -> Kind.Space
                        glyph != null -> Kind.Icon
                        spec.auxiliary -> Kind.Auxiliary
                        else -> Kind.Letter
                    }
                    ImeButton("ime-key-${spec.id}", face.label, active, { model.activate(spec) },
                        Modifier.fillMaxSize(), description = face.description, kind = kind,
                        selected = face.selected, pressed = face.pressed, enabled = model.enabled,
                        glyph = glyph, hint = face.hint)
                }
            }
        },
    ) { children, constraints ->
        val placed = children.mapIndexed { index, child ->
            val face = model.faces[index]
            child.measure(Constraints.fixed(face.width, face.height))
        }
        layout(constraints.maxWidth, constraints.maxHeight) {
            placed.forEachIndexed { index, child ->
                val face = model.faces[index]
                child.place(face.left, face.top)
            }
        }
    }
}

@Composable
private fun CandidateRow(model: ImeControlContent.Candidates, active: () -> Boolean) {
    Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
        key(model.cells.isEmpty()) {
            LazyRow(Modifier.weight(1f).fillMaxHeight(), verticalAlignment = Alignment.CenterVertically) {
                model.preedit?.takeIf { it.isNotEmpty() }?.let { text -> item { StripLabel(text) } }
                if (model.cells.isEmpty() && model.preedit.isNullOrEmpty()) {
                    val chip = model.chip
                    if (chip == null) item { StripLabel(model.hint) }
                    else item {
                        key(chip) {
                            ImeButton("ime-cand-quick-chip", chip, active, model.paste,
                                Modifier.widthIn(max = 220.dp).fillMaxHeight(), enabled = model.enabled)
                            ImeButton("ime-cand-dismiss", "×", active, model.dismiss,
                                Modifier.width(44.dp).fillMaxHeight(), enabled = model.enabled,
                                description = model.dismissLabel, glyph = KeyboardGlyph.CLEAR)
                        }
                    }
                }
                items(model.cells.size, key = { model.cells[it].index }) { i ->
                    Choice(model.cells[i], model.enabled, active, expanded = false)
                }
            }
        }
        ImeButton("ime-cand-expand", if (model.expanded) "⌃" else "⌄", active, model.toggle,
            Modifier.width(44.dp).fillMaxHeight(), enabled = model.enabled && model.cells.isNotEmpty(),
            description = model.toggleLabel,
            glyph = if (model.expanded) KeyboardGlyph.COLLAPSE else KeyboardGlyph.EXPAND)
    }
}

@Composable
private fun ExpandedChoices(model: ImeControlContent.Expanded, active: () -> Boolean) {
    Column(Modifier.fillMaxSize()) {
        if (model.showFilter) Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            model.labels.forEachIndexed { index, label ->
                ImeButton("ime-filter-$index", label, active, { model.filter(index == 1) },
                    Modifier.height(40.dp), enabled = model.enabled, selected = model.single == (index == 1),
                    kind = Kind.Mode)
            }
        }
        LazyVerticalGrid(columns = GridCells.Fixed(4), modifier = Modifier.weight(1f)) {
            items(model.cells.size, key = { model.cells[it].index }, span = { i ->
                val text = model.cells[i].label
                GridItemSpan(when (text.codePointCount(0, text.length)) {
                    in 0..3 -> 1
                    in 4..7 -> 2
                    else -> 4
                })
            }) { i -> Choice(model.cells[i], model.enabled, active, expanded = true) }
        }
    }
}

@Composable
private fun StripLabel(text: String) {
    MochiMeasuredText(text, TextStyle(color = OpenLessTheme.tokens.colors.contentSecondary, fontSize = 14.sp),
        Modifier.padding(horizontal = 8.dp))
}

@Composable
private fun Choice(cell: ImeControlContent.Cell, enabled: Boolean, active: () -> Boolean, expanded: Boolean) {
    // Index alone is insufficient: a replacement must cancel a pending hold,
    // while a refresh with the same label/capability must retain its position.
    key(cell.index, cell.label, cell.forget != null) {
        val tag = if (expanded) "ime-cand-expanded-${cell.index}" else "ime-cand-${cell.index}"
        ImeButton(tag, cell.label, active, cell.select,
            if (expanded) Modifier.height(46.dp) else Modifier.fillMaxHeight().widthIn(min = 44.dp),
            enabled = enabled, hold = cell.forget, kind = if (cell.index == 0 && !expanded) Kind.First else Kind.Choice)
    }
}

private enum class Kind(val fontSize: TextUnit, val fontWeight: FontWeight, val cap: Boolean = false) {
    Letter(16.5.sp, FontWeight.Normal, cap = true),
    Space(12.sp, FontWeight.Normal, cap = true),
    Auxiliary(12.5.sp, FontWeight.Medium, cap = true),
    Return(12.5.sp, FontWeight.Medium, cap = true),
    Icon(12.5.sp, FontWeight.Normal, cap = true), // Text fallback while the key glyph loads.
    Mode(12.5.sp, FontWeight.Normal),
    Choice(17.sp, FontWeight.Normal),
    First(17.sp, FontWeight.Bold),
    Brand(16.sp, FontWeight.Bold),
    VoiceCancel(15.sp, FontWeight.Normal),
}

@Composable
private fun ImeButton(
    tag: String,
    label: String,
    active: () -> Boolean,
    click: () -> Unit,
    modifier: Modifier,
    description: String = label,
    kind: Kind = Kind.Choice,
    enabled: Boolean = true,
    selected: Boolean = false,
    pressed: Boolean = false,
    glyph: KeyboardGlyph? = null,
    hint: String? = null,
    hold: (() -> Unit)? = null,
    holdLabel: String = "忘记候选 / Forget suggestion",
    brand: ImeControlContent.Brand? = null,
) {
    val tokens = OpenLessTheme.tokens
    val colors = tokens.colors
    val fill = when {
        pressed || kind == Kind.VoiceCancel -> colors.surfaceMuted
        kind == Kind.Return -> Color(0xFF007AFF)
        selected || kind == Kind.First -> colors.accentContainer
        kind.cap -> if (colors.isDark) Color(0xFF3D3D3D) else Color.White
        else -> Color.Transparent
    }
    val ink = when {
        !enabled -> colors.disabledContent
        kind == Kind.VoiceCancel -> colors.error
        pressed -> colors.contentPrimary
        kind == Kind.Return -> Color.White
        selected || kind == Kind.First -> colors.onAccentContainer
        else -> colors.contentPrimary
    }
    val palette = ActionPalette(fill, ink, colors.disabledContainer, colors.disabledContent,
        colors.contentPrimary.copy(alpha = 0.14f), colors.isFlat || tokens.motion.reduced)
    val radius = when (kind) {
        Kind.Mode -> 15.dp
        Kind.VoiceCancel -> 18.dp
        else -> 9.dp
    }
    val fire: () -> Unit = { if (enabled && active()) click() }
    val target = modifier.testTag(tag)
        .actionTarget(OpenLessComponentState(enabled = enabled, selected = selected), description,
            RoundedCornerShape(radius), fire)
        .then(if (enabled && hold != null) Modifier.observeHold(holdLabel, active, hold) else Modifier)
    if (glyph != null) {
        MochiIconAction(target, palette, enabled, 44.dp, fire, keyboardRadius = radius) {
            KeyboardSymbol(glyph, ink) { ImeLabel(label, ink, kind) }
        }
    } else {
        MochiTextAction(target, palette, enabled, 0.dp, radius, fire, keyboard = true) {
            val logo = brand?.bitmap
            if (logo != null) {
                Image(logo.asImageBitmap(), contentDescription = null, modifier = Modifier.height(19.dp),
                    colorFilter = ColorFilter.tint(ink))
            } else if (hint != null) {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    ImeLabel(label, ink, kind, Modifier.padding(top = 4.dp))
                    MochiMeasuredText(hint, TextStyle(color = colors.contentSecondary, fontSize = 9.sp),
                        Modifier.align(Alignment.TopEnd).padding(end = 3.dp).clearAndSetSemantics { })
                }
            } else ImeLabel(label, ink, kind)
        }
    }
}

@Composable
private fun ImeLabel(label: String, ink: Color, kind: Kind, modifier: Modifier = Modifier) {
    val inset = if (kind == Kind.First || kind == Kind.Choice) 10.dp else 1.dp
    MochiMeasuredText(label, TextStyle(color = ink, fontSize = kind.fontSize,
        fontWeight = kind.fontWeight),
        modifier.padding(horizontal = inset).clearAndSetSemantics { })
}

/** Observe without taking down/scroll from ButtonCore. Only a completed hold
 * consumes up in Initial, before the adapter's release gate and ButtonCore. */
@Composable
private fun Modifier.observeHold(label: String, active: () -> Boolean, hold: () -> Unit): Modifier {
    val current by rememberUpdatedState(hold)
    return semantics {
        onLongClick(label) { if (active()) { current(); true } else false }
    }.pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val ended = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                while (true) {
                    val change = awaitPointerEvent(PointerEventPass.Initial).changes.singleOrNull() ?: break
                    if (change.id != down.id || !change.pressed || change.isConsumed ||
                        (change.position - down.position).getDistance() > viewConfiguration.touchSlop) break
                    if (awaitPointerEvent(PointerEventPass.Final).changes.any { it.isConsumed }) break
                }
                true
            }
            if (ended == null && active()) {
                current()
                while (true) {
                    val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                    change.consume()
                    if (!change.pressed) break
                }
            }
        }
    }
}
