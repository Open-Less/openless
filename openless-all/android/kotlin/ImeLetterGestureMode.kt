package com.openless.app

import android.content.SharedPreferences

/** Only Glide and overlay ink replace taps. SwipeCursor is retained for old preferences. */
internal enum class ImeLetterGestureMode { NormalTap, Glide, OverlayHandwriting, SwipeCursor;
    companion object {
        fun read(prefs:SharedPreferences):ImeLetterGestureMode =
            entries.firstOrNull{it.name==prefs.getString("ime_letter_gesture_mode",null)}?.let {
                if (it == SwipeCursor) NormalTap else it
            }
                ?: if(prefs.getBoolean("ime_actor_glide",false))Glide else NormalTap
    }
}
