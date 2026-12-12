package com.openless.app.mainui.compose.accessibility

enum class AccessibilityRole {
    BUTTON,
    SWITCH,
    TEXT_FIELD,
    TAB,
    IMAGE,
}

enum class ActivationInput {
    TOUCH,
    KEYBOARD,
    SWITCH_ACCESS,
}

enum class KeyboardActivationKey {
    ENTER,
    SPACE,
    DPAD_CENTER,
}

data class TalkBackSemantics(
    val contentDescription: String,
    val stateDescription: String? = null,
    val role: AccessibilityRole = AccessibilityRole.BUTTON,
    val enabled: Boolean = true,
    val selected: Boolean = false,
)

data class ActivationPolicy(
    val touchEnabled: Boolean = true,
    val keyboardEnabled: Boolean = true,
    val switchAccessEnabled: Boolean = true,
) {
    fun allows(input: ActivationInput): Boolean = when (input) {
        ActivationInput.TOUCH -> touchEnabled
        ActivationInput.KEYBOARD -> keyboardEnabled
        ActivationInput.SWITCH_ACCESS -> switchAccessEnabled
    }
}

/**
 * Thin product-owned semantics model. A Compose adapter may map this model to
 * Modifier.semantics; feature code does not need to import any third-party UI
 * types to define its TalkBack contract.
 */
object OpenLessAccessibilitySemantics {
    fun action(
        label: String,
        role: AccessibilityRole = AccessibilityRole.BUTTON,
        enabled: Boolean = true,
        selected: Boolean = false,
        busy: Boolean = false,
        stateDescription: String? = null,
    ): TalkBackSemantics {
        require(label.isNotBlank()) { "TalkBack content description must not be blank" }
        val resolvedState = stateDescription ?: when {
            busy -> AccessibilityCopy.InProgress
            !enabled -> AccessibilityCopy.Unavailable
            selected -> AccessibilityCopy.Selected
            else -> null
        }
        return TalkBackSemantics(
            contentDescription = label,
            stateDescription = resolvedState,
            role = role,
            enabled = enabled && !busy,
            selected = selected,
        )
    }

    fun allowsActivation(
        input: ActivationInput,
        enabled: Boolean,
        busy: Boolean = false,
        policy: ActivationPolicy = ActivationPolicy(),
    ): Boolean = enabled && !busy && policy.allows(input)

    fun isKeyboardActivation(key: KeyboardActivationKey): Boolean = when (key) {
        KeyboardActivationKey.ENTER,
        KeyboardActivationKey.SPACE,
        KeyboardActivationKey.DPAD_CENTER,
        -> true
    }
}

object AccessibilityCopy {
    const val Selected: String = "Selected"
    const val InProgress: String = "In progress"
    const val Unavailable: String = "Unavailable"
}
