package com.openless.app

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager
import android.provider.CalendarContract
import android.provider.ContactsContract

/** Opt-in, memory-only context. Never query telephone numbers or event descriptions. */
internal object ImeContextSources {
    private val cache = mutableMapOf<String, List<String>>()
    @Synchronized fun clear(source: String) { cache.remove(source) }
    fun allowed(context: Context, source: String): Boolean {
        val permission = if (source == "contacts") Manifest.permission.READ_CONTACTS else Manifest.permission.READ_CALENDAR
        return context.getSharedPreferences("openless_ime_ui", Context.MODE_PRIVATE)
            .getBoolean("ime_context_$source", false) && context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
    }
    @Synchronized fun read(context: Context, source: String): List<String> {
        if (!allowed(context, source)) { clear(source); return emptyList() }
        val values = mutableListOf<String>()
        try {
            if (source == "contacts") {
                context.contentResolver.query(ContactsContract.Data.CONTENT_URI,
                    arrayOf(ContactsContract.Data.DATA1), "${ContactsContract.Data.MIMETYPE} IN (?,?)",
                    arrayOf(ContactsContract.CommonDataKinds.StructuredName.CONTENT_ITEM_TYPE, ContactsContract.CommonDataKinds.Note.CONTENT_ITEM_TYPE), null)?.use { c ->
                    while (values.size < 256 && c.moveToNext()) if (!c.isNull(0)) values.add(c.getString(0))
                }
            } else {
                val now = System.currentTimeMillis(); val week = 7L * 24 * 60 * 60 * 1000
                val uri = CalendarContract.Instances.CONTENT_URI.buildUpon().also {
                    ContentUris.appendId(it, now - week); ContentUris.appendId(it, now + week)
                }.build()
                context.contentResolver.query(uri, arrayOf(CalendarContract.Instances.TITLE, CalendarContract.Instances.EVENT_LOCATION), null, null, null)?.use { c ->
                    while (values.size < 256 && c.moveToNext()) for (i in 0..1) if (!c.isNull(i)) values.add(c.getString(i))
                }
            }
            if (!allowed(context, source)) { clear(source); return emptyList() }
            // Replace rather than append: deleted/changed provider rows cannot survive a refresh.
            val result = ImeContactNames.normalize(values)
            cache[source] = result
            return result
        } catch (_: Exception) { clear(source); return emptyList() }
    }
}
