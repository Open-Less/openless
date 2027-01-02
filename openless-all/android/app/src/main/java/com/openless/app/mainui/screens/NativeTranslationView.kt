package com.openless.app.mainui.screens

import android.app.Activity
import android.content.Context
import android.graphics.Color
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.PopupWindow
import android.widget.TextView
import com.openless.app.mainui.components.*
import com.openless.app.mainui.core.NativeUiGateway
import org.json.JSONArray
import org.json.JSONObject

/** P12 in docs/design/mobile-ui-wireframe.html. The list is a persisted Android shortlist;
 * the default is always the real Core translationTargetLanguage, saved with revision CAS.
 * Never invent a second translation-enabled switch or optimistically claim a Core save.
 */
internal class NativeTranslationView(private val activity: Activity, private val gateway: NativeUiGateway,
    private val caps: NativeMainCapabilities, baseTheme: MainUiTheme,
    private val chromeChanged: () -> Unit, private val openModel: () -> Unit
) : LinearLayout(activity) {
    private val dark = Color.red(baseTheme.canvas) < 64
    private val theme = baseTheme.copy(
        text = if (dark) Color.WHITE else 0xff111827.toInt(),
        secondaryText = if (dark) 0x99ebebf5.toInt() else 0x9e1f2937.toInt(),
        accent = if (dark) 0xff0a84ff.toInt() else baseTheme.accent,
        danger = if (dark) 0xffff453a.toInt() else 0xffff3b30.toInt())
    private val tertiary = if (dark) 0x4debebf5 else 0x5c1f2937
    private val separator = if (dark) 0xa6545458.toInt() else 0x241f2937
    private val scope = gateway.openScope()
    private val copy = MainUiCopy()
    private val prefs = activity.getSharedPreferences("native-translation-page", Context.MODE_PRIVATE)
    private var config: NativeTranslationConfig? = null
    private var targets = mutableListOf<String>()
    private var closed = false
    private var popup: PopupWindow? = null
    private var languageSheet: NativeTranslationLanguageSheet? = null
    private var popupAnimation: android.animation.ValueAnimator? = null
    private var query = ""
    private var model = t("尚未配置", "Not configured")
    private var message = ""
    var editing = false
        private set
    var adding = false
        private set
    var busy = false
        private set
    val hasModal get() = popup != null || languageSheet != null
    val writable get() = config?.writable == true && "update_setting_fields" in caps.commands
    // Exactly the accepted marketplace component/material, not the settings text box.
    val searchBar = NativeMarketSearchBar(activity, "", baseTheme, t("搜索目标语言…", "Search target languages…")) {
        if (!closed) { query = it.trim(); bind() }
    }
    private fun t(zh: String, en: String) = copy.text(zh, en)
    private val ink = if (Color.red(theme.canvas) < 64) Color.WHITE else 0xff111827.toInt()
    init {
        orientation = VERTICAL
        read()
        if ("list_channels" in caps.commands) gateway.invoke(scope, "list_channels", JSONObject().put("kind", "llm"), NativeScreenData::channels) { result ->
            if (!closed) {
                val channel = result.getOrNull()?.items?.firstOrNull { it.enabled }
                model = channel?.name ?: t("尚未配置", "Not configured")
                bind()
                if (channel != null && "get_native_channel_fields" in caps.commands) gateway.invoke(scope, "get_native_channel_fields",
                    JSONObject().put("kind", "llm").put("id", channel.id), { (it as JSONObject).optString("model") }) { fields ->
                    if (!closed) { fields.getOrNull()?.takeIf { it.isNotBlank() }?.let { model = it }; bind() }
                }
            }
        }
    }
    fun toggleEditing() {
        if (closed || busy || !writable || adding) return
        editing = !editing
        if (isLaidOut && nativeMotionEnabled()) android.transition.TransitionManager.beginDelayedTransition(this,
            android.transition.AutoTransition().setDuration(280))
        bind(); chromeChanged()
    }
    fun back(): Boolean {
        if (popup != null) { dismissPopup(); return true }
        if (languageSheet != null) { if (!busy) languageSheet?.dismiss(); return true }
        if (editing) { editing = false; bind(); chromeChanged(); return true }
        return false
    }
    private fun read() {
        busy = true; chromeChanged()
        val command = if ("get_native_translation_config" in caps.commands) "get_native_translation_config" else "get_settings_snapshot"
        gateway.invoke(scope, command, decode = { value ->
            if (command == "get_native_translation_config") NativeScreenData.translationConfig(value)
            else NativeTranslationConfig((value as JSONObject).getJSONObject("preferences").getString("translationTargetLanguage"), false, 0, false, emptyList())
        }) { result ->
            if (closed) return@invoke
            busy = false
            result.fold({ saved ->
                config = saved
                // Four prototype defaults only on first use, intersected with the real host catalog.
                val stored = prefs.getString("targets", null)
                val names = if (stored != null) runCatching {
                    val a = JSONArray(stored); (0 until a.length()).map { a.getString(it) }
                }.getOrDefault(emptyList()) else listOf("English", "日本語", "한국어", "Français")
                targets = names.filter { name -> saved.catalog.any { it.name == name } }.distinct().toMutableList()
                if (saved.target.isNotEmpty() && saved.target !in targets) targets.add(0, saved.target)
                persist(); bind()
            }, { message = t("读取失败，点按重试", "Could not load; tap to retry"); bind() })
            chromeChanged()
        }
    }
    private fun persist() { prefs.edit().putString("targets", JSONArray(targets).toString()).apply() }
    private fun group(title: String): LinearLayout {
        val section = MainUiViews.column(activity)
        if (title.isNotEmpty()) section.addView(MainUiViews.text(activity, title, 13f, theme.secondaryText, true).apply {
            setPadding(activity.dp(16), 0, 0, activity.dp(8)); letterSpacing = -0.01f
        })
        val card = MainUiViews.column(activity).apply {
            background = rounded(if (Color.red(theme.canvas) < 64) 0xff1c1c1e.toInt() else 0xe6ffffff.toInt(), activity.dp(24f), if (Color.red(theme.canvas) < 64) 0x14ffffff else 0x0f0f172a)
            clipToOutline = true
            elevation = 0f
        }
        section.addView(card, LayoutParams(-1, -2))
        addView(section, LayoutParams(-1, -2).apply { bottomMargin = activity.dp(14) })
        return card
    }
    private fun row(card: LinearLayout, label: String, value: String = "", accent: Boolean = false, click: ((View) -> Unit)? = null): LinearLayout {
        if (card.childCount > 0) card.addView(View(activity).apply { setBackgroundColor(separator); alpha = 0.55f },
            LayoutParams(-1, activity.dp(0.5f).toInt().coerceAtLeast(1)).apply { marginStart = activity.dp(16) })
        return LinearLayout(activity).apply {
            orientation = HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = activity.dp(52)
            setPadding(activity.dp(16), activity.dp(12), activity.dp(16), activity.dp(12))
            tag = label
            addView(MainUiViews.text(activity, label, 17f, if (accent) theme.accent else ink, accent).apply { includeFontPadding = false }, LayoutParams(0, -2, 1f))
            if (value.isNotEmpty()) addView(MainUiViews.text(activity, value, 17f, if (label == t("默认输出语言", "Default output language")) theme.accent else theme.secondaryText).apply { includeFontPadding = false })
            if (click != null) {
                background = ripple(Color.TRANSPARENT, activity.dp(16f), null, theme.text)
                clipToOutline = true; stateListAnimator = null; elevation = 0f; translationZ = 0f
                contentDescription = listOf(label, value).filter { it.isNotEmpty() }.joinToString(", ")
                isFocusable = true
                setOnClickListener { if (!closed && !busy) click(this) }
            }
            card.addView(this, LayoutParams(-1, -2))
        }
    }
    private fun bind() {
        if (closed) return
        removeAllViews()
        val saved = config
        if (message.isNotEmpty()) {
            val card = group("")
            row(card, message, click = { read() })
        }
        if (saved == null) return
        languageSheet?.bind(targets, busy, message)
        if (query.isEmpty() || matches(t("输出语言 默认 翻译", "Output language default translation"))) {
            val output = group(t("输出语言", "Output language"))
            val out = row(output, t("默认输出语言", "Default output language"), saved.target.ifEmpty { t("请先添加目标语言", "Add a target language first") },
                click = if (writable) ({ anchor -> outputMenu(anchor) }) else null)
            // CSS chevD, not the standard settings row's leading icon/right chevron.
            out.addView(glyph(SettingsGlyph.CHEVRON, "", theme.accent).apply { rotation = 90f }, LayoutParams(activity.dp(14), activity.dp(14)).apply { marginStart = activity.dp(6) })
        }
        val languages = group(t("目标语言", "Target languages"))
        val filtered = targets.filter(::matches)
        filtered.forEach { name -> languageRow(languages, name) }
        if (filtered.isEmpty()) {
            row(languages, if (query.isEmpty()) t("暂未添加目标语言", "No target languages yet") else t("未找到相关语言", "No matching languages"))
        }
        if (query.isEmpty() && writable) row(languages, t("+ 添加语言", "+ Add language"), accent = true, click = {
            openLanguageSheet()
        }).apply {
            // This is the last row INSIDE the 24dp card, not a raised Android Button.
            // Both the ripple mask and the row outline share the card's bottom corners.
            val r = activity.dp(24f)
            fun shape() = rounded(Color.WHITE, 0f).apply { cornerRadii = floatArrayOf(0f, 0f, 0f, 0f, r, r, r, r) }
            background = android.graphics.drawable.RippleDrawable(
                android.content.res.ColorStateList.valueOf((theme.text and 0xffffff) or 0x14000000),
                shape().apply { setColor(Color.TRANSPARENT) }, shape())
        }
        if (!writable) row(languages, t("当前版本仅可查看目标语言。", "This version provides read-only target language settings."))
        if (query.isEmpty() || matches(t("翻译模型", "Translation model")) || matches(model)) {
            val models = group(t("模型", "Model"))
            val item = row(models, t("翻译模型", "Translation model"), model,
                click = if ("list_channels" in caps.commands) ({ openModel() }) else null)
            if ("list_channels" in caps.commands) item.addView(glyph(SettingsGlyph.CHEVRON, "", theme.secondaryText), LayoutParams(activity.dp(14), activity.dp(14)).apply { marginStart = activity.dp(6) })
        }
    }
    private fun openLanguageSheet() {
        val saved = config ?: return
        if (closed || busy || !writable || languageSheet != null) return
        dismissPopup(); searchBar.dismissKeyboard()
        val next = NativeTranslationLanguageSheet(activity, theme, saved.catalog, ::toggleSheetLanguage)
        languageSheet = next; adding = true
        next.setOnDismissListener {
            if (languageSheet === next) { languageSheet = null; adding = false; if (!closed) chromeChanged() }
        }
        next.bind(targets, busy, ""); next.show(); chromeChanged()
    }
    private fun toggleSheetLanguage(name: String) {
        val saved = config ?: return
        if (closed || busy || !writable || languageSheet == null || saved.catalog.none { it.name == name }) return
        val selected = name in targets
        if (selected && targets.size <= 1) {
            languageSheet?.bind(targets, false, t("至少保留一项目标语言", "Keep at least one target language")); return
        }
        val after = targets.toMutableList().apply { if (selected) remove(name) else add(name) }
        fun confirmed() { targets = after; persist(); bind() }
        // Only a default change needs a Core write. Keep the sheet mounted for
        // multi-select; apply checked state only after any required CAS succeeds.
        if (saved.target.isEmpty() || selected && saved.target == name) save(after.firstOrNull().orEmpty(), ::confirmed)
        else confirmed()
    }
    private fun matches(name: String): Boolean = query.isEmpty() || name.contains(query, true) ||
        config?.catalog?.any { it.name == name && it.code.contains(query, true) } == true
    private fun glyph(icon: SettingsGlyph, description: String, color: Int): android.widget.ImageView = android.widget.ImageView(activity).apply {
        setImageDrawable(SettingsGlyphDrawable(icon, color)); contentDescription = description
        importantForAccessibility = if (description.isEmpty()) IMPORTANT_FOR_ACCESSIBILITY_NO else IMPORTANT_FOR_ACCESSIBILITY_YES
    }
    private fun languageRow(card: LinearLayout, name: String) {
        val item = row(card, name)
        if (editing && writable) {
            val minus = MainUiViews.text(activity, "−", 22f, Color.WHITE, true).apply {
                gravity = Gravity.CENTER; includeFontPadding = false
                background = rounded(theme.danger, activity.dp(11f))
                contentDescription = t("移除$name", "Remove $name")
                isFocusable = true; setOnClickListener { remove(name) }
            }
            // A 44dp hit slot around the prototype's 22dp red minus disk.
            val slot = FrameLayout(activity).apply { addView(minus, FrameLayout.LayoutParams(activity.dp(22), activity.dp(22), Gravity.CENTER_VERTICAL)); setOnClickListener { remove(name) } }
            item.addView(slot, 0, LayoutParams(activity.dp(34), activity.dp(28)))
            val handle = glyph(SettingsGlyph.DRAG, t("拖动排序$name", "Reorder $name"), tertiary)
            item.addView(handle, LayoutParams(activity.dp(28), activity.dp(28)))
            handle.setOnTouchListener { view, event ->
                if (event.actionMasked == MotionEvent.ACTION_DOWN && !busy) {
                    view.startDragAndDrop(android.content.ClipData.newPlainText("translation-language", name), View.DragShadowBuilder(item), name, 0)
                    true
                } else false
            }
            item.setOnDragListener { _, event ->
                val source = event.localState as? String
                when (event.action) {
                    android.view.DragEvent.ACTION_DRAG_STARTED -> source in targets
                    android.view.DragEvent.ACTION_DROP -> { if (source != null && source != name && !busy) move(source, name); true }
                    else -> true
                }
            }
        } else if (writable) {
            // Notes-style 64dp reveal: darkened foreground + an icon-only 40dp
            // destructive circle, not a red text button or a secondary settings menu.
            val index = card.indexOfChild(item)
            card.removeView(item)
            val wrap = FrameLayout(activity).apply { clipChildren = true }
            val delete = ImageButton(activity).apply {
                setImageDrawable(SettingsGlyphDrawable(SettingsGlyph.TRASH, Color.WHITE))
                background = rounded(theme.danger, activity.dp(20f))
                setPadding(activity.dp(11), activity.dp(11), activity.dp(11), activity.dp(11))
                contentDescription = t("删除$name", "Delete $name")
                visibility = INVISIBLE; setOnClickListener { if (!busy) remove(name) }
            }
            wrap.addView(delete, FrameLayout.LayoutParams(activity.dp(40), activity.dp(40), Gravity.END or Gravity.CENTER_VERTICAL).apply { marginEnd = activity.dp(12) })
            wrap.addView(item, FrameLayout.LayoutParams(-1, -2))
            card.addView(wrap, index, LayoutParams(-1, -2))
            val normal = if (Color.red(theme.canvas) < 64) 0xff1c1c1e.toInt() else 0xfff8f9fb.toInt()
            val pressed = if (Color.red(theme.canvas) < 64) 0xff2c2c2e.toInt() else 0xffe7e7e9.toInt()
            item.setBackgroundColor(normal)
            var x = 0f; var y = 0f; var swiping = false; var revealed = false; var startOffset = 0f
            fun reveal(open: Boolean, longPress: Boolean = false) {
                revealed = open
                item.animate().withEndAction(null).cancel()
                if (open) delete.visibility = VISIBLE
                delete.isEnabled = open && !busy
                item.animate().translationX(if (open && !longPress) -activity.dp(64f) else 0f).setDuration(280)
                    .withEndAction { if (!revealed) delete.visibility = INVISIBLE }.start()
                item.setBackgroundColor(if (open) pressed else normal)
                if (longPress) delete.bringToFront() else item.bringToFront()
            }
            item.setOnLongClickListener { reveal(true, longPress = true); true }
            item.setOnClickListener { if (revealed || item.translationX != 0f || delete.visibility == VISIBLE) reveal(false) }
            item.setOnTouchListener { view, e ->
                when (e.actionMasked) {
                    MotionEvent.ACTION_DOWN -> {
                        view.animate().withEndAction(null).cancel()
                        x = e.rawX; y = e.rawY; startOffset = view.translationX; swiping = false; false
                    }
                    MotionEvent.ACTION_MOVE -> {
                        if (kotlin.math.abs(e.rawX - x) > activity.dp(12) && kotlin.math.abs(e.rawX - x) > kotlin.math.abs(e.rawY - y)) {
                            if (!swiping) {
                                view.animate().withEndAction(null).cancel()
                                startOffset = view.translationX
                            }
                            swiping = true; view.cancelLongPress(); view.parent.requestDisallowInterceptTouchEvent(true)
                            delete.visibility = VISIBLE; item.bringToFront(); item.setBackgroundColor(pressed)
                            view.translationX = (startOffset + e.rawX - x).coerceIn(-activity.dp(64f), 0f)
                        }; swiping
                    }
                    MotionEvent.ACTION_UP -> {
                        if (swiping) { reveal(startOffset + e.rawX - x < -activity.dp(32)); swiping = false; true }
                        else false
                    }
                    MotionEvent.ACTION_CANCEL -> { reveal(revealed); swiping = false; true }
                    else -> false
                }
            }
        }
    }
    internal fun move(name: String, before: String) {
        if (!editing || busy || !writable || name !in targets || before !in targets) return
        targets.remove(name); targets.add(targets.indexOf(before), name); persist(); bind()
    }
    private fun remove(name: String) {
        if (busy || !writable) return
        val after = targets.filter { it != name }
        if (config?.target == name) save(after.firstOrNull().orEmpty()) { targets = after.toMutableList(); persist(); bind() }
        else { targets = after.toMutableList(); persist(); bind() }
    }
    private fun outputMenu(anchor: View) {
        if (targets.isEmpty()) { openLanguageSheet(); return }
        val card = MainUiViews.column(activity, 6).apply {
            background = if (dark) rounded(0xff2c2c2e.toInt(), activity.dp(22f), 0x24ffffff) else dockGlass(activity, theme, activity.dp(22f))
            clipToOutline = true; tag = "translation-output-menu"
        }
        targets.forEach { name ->
            val item = MainUiViews.text(activity, name, 15f, if (config?.target == name) theme.accent else ink, true).apply {
                gravity = Gravity.CENTER_VERTICAL; setPadding(activity.dp(12), 0, activity.dp(12), 0)
                background = ripple(Color.TRANSPARENT, activity.dp(14f), null, theme.text)
                contentDescription = t("选择$name", "Choose $name")
                setOnClickListener { dismissPopup(); save(name) {} }
            }
            if (config?.target == name) {
                val check = SettingsGlyphDrawable(SettingsGlyph.CHECK, theme.accent).apply { setBounds(0, 0, activity.dp(15), activity.dp(15)) }
                item.setCompoundDrawablesRelative(null, null, check, null)
            }
            card.addView(item, LayoutParams(-1, activity.dp(40)).apply { if (card.childCount > 0) topMargin = activity.dp(2) })
        }
        showPopup(anchor, card, activity.dp(192))
    }
    private fun showPopup(anchor: View, card: View, width: Int) {
        dismissPopup()
        val next = PopupWindow(card, width, -2, true).apply {
            setBackgroundDrawable(android.graphics.drawable.ColorDrawable(Color.TRANSPARENT)); isOutsideTouchable = true; elevation = if (dark) 0f else activity.dp(8f)
        }
        popup = next; next.setOnDismissListener { if (popup === next) { popupAnimation?.cancel(); popupAnimation = null; popup = null; chromeChanged() } }
        next.showAsDropDown(anchor, (anchor.width - width - activity.dp(6)).coerceAtLeast(0), -anchor.height + activity.dp(4))
        if (nativeMotionEnabled()) {
            card.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED))
            val height = card.measuredHeight
            popupAnimation = android.animation.ValueAnimator.ofFloat(0f, 1f).apply {
                duration = 340
                interpolator = android.view.animation.PathInterpolator(0.2f, 0.9f, 0.2f, 1f)
                addUpdateListener {
                    val p = it.animatedValue as Float
                    card.clipBounds = android.graphics.Rect(((width - activity.dp(96)) * (1f - p)).toInt(), 0, width,
                        (activity.dp(36) + (height - activity.dp(36)) * p).toInt())
                    card.alpha = (p * 2.4f).coerceAtMost(1f)
                }
                start()
            }
        }
        chromeChanged()
    }
    private fun dismissPopup() { popup?.dismiss(); popup = null }
    private fun save(target: String, confirmed: () -> Unit) {
        val before = config ?: return
        if (closed || busy || !writable) return
        if (before.target == target) { confirmed(); return }
        busy = true; message = ""; languageSheet?.bind(targets, true, ""); chromeChanged()
        gateway.invoke(scope, "update_setting_fields", NativeScreenData.translationPatch(before, target), decode = { value ->
            check(NativeScreenData.translationSaved(value, before, target))
            (value as JSONObject).getLong("revision")
        }) { result ->
            if (closed) return@invoke
            busy = false
            result.fold({ revision ->
                config = before.copy(target = target, revision = revision)
                confirmed(); bind(); chromeChanged()
            }, {
                // Never replay a dispatched write, including stale-revision and uncertain failures.
                message = t("保存未确认，已重新读取，请核对后重试", "Save not confirmed. Reloaded; check before retrying")
                read()
            })
        }
    }
    fun close() {
        closed = true; dismissPopup(); languageSheet?.setOnDismissListener(null); languageSheet?.dispose(); languageSheet = null; adding = false
        searchBar.dismissKeyboard(); scope.close(); android.transition.TransitionManager.endTransitions(this)
    }
}
