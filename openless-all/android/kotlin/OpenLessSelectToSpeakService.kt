package com.google.android.accessibility.selecttospeak

import androidx.annotation.Keep
import com.openless.app.OpenLessAccessibilityService

/**
 * Compatibility component name used by apps that expose richer editor nodes to Select to Speak.
 *
 * The APK and UID remain OpenLess; only the accessibility service class name is compatible.
 */
@Keep
class SelectToSpeakService : OpenLessAccessibilityService()
