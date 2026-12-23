package com.openless.app

import android.app.Activity
import android.app.Dialog
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.view.Window
import androidx.activity.ComponentDialog
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.openless.app.mainui.compose.designsystem.OpenLessAccessibilityPreferences
import com.openless.app.mainui.compose.designsystem.OpenLessActivityStatus
import com.openless.app.mainui.compose.designsystem.OpenLessAppearance
import com.openless.app.mainui.compose.designsystem.OpenLessFloatingRole
import com.openless.app.mainui.compose.designsystem.OpenLessGlassSurface
import com.openless.app.mainui.compose.designsystem.OpenLessMochiAdapter
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.designsystem.OpenLessTheme
import com.openless.app.mainui.compose.designsystem.currentReducedMotion

// Neither a transient View in the native frame nor a separate window inherits the shell's locals.
private fun ComposeView.setRecoveryContent(content: @Composable () -> Unit) {
    setContent {
        val preferences = OpenLessAccessibilityPreferences(reduceMotion = currentReducedMotion())
        val appearance = OpenLessAppearance(dark = isSystemInDarkTheme(), accessibility = preferences)
        OpenLessTheme(OpenLessMochiAdapter.tokens(appearance), content)
    }
}

/** MainActivity's body already applies top, horizontal cutout and IME insets. */
internal fun ComposeView.bindStartup(message: String, retryLabel: String, onRetry: (() -> Unit)?) {
    setRecoveryContent {
        val tokens = OpenLessTheme.tokens
        Column(
            Modifier.navigationBarsPadding().verticalScroll(rememberScrollState())
                .padding(horizontal = tokens.spacing.page, vertical = tokens.spacing.section),
            verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
        ) {
            if (onRetry == null) {
                OpenLessActivityStatus(message)
            } else {
                BasicText(
                    message,
                    modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                    style = tokens.typography.body,
                )
                OpenLessSemanticButton(label = retryLabel, onClick = onRetry)
            }
        }
    }
}

/** The shared Shizuku Activity is also copied into a non-Compose target. Only this app supplies this factory. */
internal object NativePermissionDialogs : ShizukuPermissionDialogOwner {
    override fun blockedPermissionDialog(activity: Activity, onOpenManager: () -> Unit): Dialog =
        permissionExplanation(
            activity = activity,
            title = "Shizuku",
            message = activity.getString(R.string.openless_shizuku_permission_blocked),
            cancelLabel = activity.getString(android.R.string.cancel),
            confirmLabel = activity.getString(R.string.openless_shizuku_open_manager),
            onConfirm = onOpenManager,
        )
}

/** Back, outside touch and the negative action all go through Dialog.cancel, not confirmation. */
internal fun permissionExplanation(
    activity: Activity,
    title: String,
    message: String,
    cancelLabel: String,
    confirmLabel: String,
    onConfirm: () -> Unit,
): Dialog {
    val dialog = ComponentDialog(activity)
    dialog.requestWindowFeature(Window.FEATURE_NO_TITLE)
    dialog.window?.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
    dialog.setCanceledOnTouchOutside(true)
    val view = ComposeView(dialog.context).apply {
        setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
        setRecoveryContent {
            val tokens = OpenLessTheme.tokens
            OpenLessGlassSurface(
                modifier = Modifier.safeDrawingPadding().widthIn(max = tokens.baselineWidth.dp).semantics { paneTitle = title },
                role = OpenLessFloatingRole.MENU,
            ) {
                Column(
                    Modifier.verticalScroll(rememberScrollState()).padding(tokens.spacing.card),
                    verticalArrangement = Arrangement.spacedBy(tokens.spacing.card),
                ) {
                    BasicText(title, modifier = Modifier.semantics { heading() }, style = tokens.typography.titleSmall)
                    BasicText(message, style = tokens.typography.body)
                    val cancelFocus = remember { FocusRequester() }
                    val input = LocalInputModeManager.current
                    LaunchedEffect(Unit) {
                        if (input.inputMode == InputMode.Keyboard) cancelFocus.requestFocus()
                    }
                    OpenLessSemanticButton(
                        label = cancelLabel,
                        modifier = Modifier.focusRequester(cancelFocus),
                        onClick = dialog::cancel,
                    )
                    OpenLessSemanticButton(label = confirmLabel, onClick = {
                        if (dialog.isShowing && !activity.isFinishing && !activity.isDestroyed) {
                            dialog.dismiss()
                            onConfirm()
                        }
                    })
                }
            }
        }
    }
    // ComponentDialog installs its own lifecycle, saved-state and Back owners on this decor.
    dialog.setContentView(view)
    return dialog
}
