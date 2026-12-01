package com.openless.app.mainui.screens

import java.util.Locale

/** Binary byte units shared by the modern and read-only legacy model catalogs. */
internal object NativeModelFormatting {
    fun bytes(bytes: Long): String {
        require(bytes >= 0)
        if (bytes < 1024) return "$bytes B"
        val units = arrayOf("B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB")
        var value = bytes.toDouble()
        var index = 0
        while (value >= 1024 && index < units.lastIndex) { value /= 1024; index++ }
        return String.format(Locale.getDefault(), "%.1f %s", value, units[index])
    }
}
